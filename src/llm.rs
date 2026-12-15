//! Discover local model servers and the files they actually use for logging.

use crate::agents::absolute_env;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::env;
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::Read;
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const SERVERS: &[(&str, &[&str])] = &[
    ("llama-server", &["llama-server", "llama.cpp", "llamafile"]),
    ("Ollama", &["ollama"]),
    ("LM Studio", &["lmstudio", "lm-studio", "llmster", "lms"]),
    ("vLLM", &["vllm", "vllm-openai"]),
    ("SGLang", &["sglang"]),
    ("LocalAI", &["local-ai", "localai"]),
    ("Open WebUI", &["open-webui"]),
    ("llama-swap", &["llama-swap"]),
    ("LiteLLM", &["litellm"]),
    (
        "Text Generation Inference",
        &["text-generation-launcher", "text-generation-inference"],
    ),
    ("KoboldCpp", &["koboldcpp"]),
];

fn server_name(command: &str) -> Option<&'static str> {
    let name = command.strip_suffix(".service").unwrap_or(command);
    let name = name.split_once('@').map_or(name, |(base, _)| base);
    SERVERS
        .iter()
        .find_map(|(label, commands)| commands.contains(&name).then_some(*label))
}

fn log_filename(name: &str) -> bool {
    [".log", ".out", ".err", ".jsonl"].iter().any(|suffix| {
        name.ends_with(suffix)
            || name
                .split_once(&format!("{suffix}."))
                .is_some_and(|(_, rotation)| {
                    rotation.starts_with(|c: char| c.is_ascii_digit())
                        || matches!(rotation, "gz" | "xz" | "zst" | "bz2")
                })
    })
}

fn managed_location(path: &Path) -> bool {
    [
        "/var/log/journal",
        "/run/log/journal",
        "/var/lib/docker",
        "/var/lib/containers/storage",
    ]
    .iter()
    .any(|prefix| path.starts_with(prefix))
        || absolute_env("HOME").is_some_and(|home| {
            path.starts_with(home.join(".local/share/docker"))
                || path.starts_with(home.join(".local/share/containers/storage"))
        })
        || absolute_env("XDG_DATA_HOME").is_some_and(|data| {
            path.starts_with(data.join("docker"))
                || path.starts_with(data.join("containers/storage"))
        })
}

fn manual_filename(path: &Path) -> bool {
    path.file_name()
        .and_then(OsStr::to_str)
        .is_some_and(|name| {
            log_filename(name)
                || name.ends_with(".txt")
                || name.ends_with(".json")
                || name == "history"
        })
}

pub(crate) fn allows_file(root: &Path, path: &Path, metadata: &fs::Metadata) -> bool {
    path.parent() == Some(root)
        && metadata.is_file()
        && metadata.nlink() == 1
        && metadata.uid() == unsafe { libc::geteuid() }
        && !managed_location(path)
}

#[derive(Default)]
struct Inventory {
    installed: BTreeSet<&'static str>,
    files: BTreeMap<PathBuf, &'static str>,
    notes: BTreeSet<(&'static str, String, &'static str)>,
}

impl Inventory {
    fn file(&mut self, server: &'static str, path: PathBuf) {
        if path.to_str().is_none() || !path.is_file() {
            return;
        }
        self.installed.insert(server);
        if !path.canonicalize().is_ok_and(|canonical| canonical == path) {
            self.note(server, path.display().to_string(), "server_log_symlink");
        } else if managed_location(&path) {
            self.note(server, path.display().to_string(), "server_log_managed");
        } else {
            self.files.entry(path).or_insert(server);
        }
    }

    fn note(&mut self, server: &'static str, location: String, reason: &'static str) {
        self.installed.insert(server);
        self.notes.insert((server, location, reason));
    }

    fn directory(
        &mut self,
        server: &'static str,
        directory: &Path,
        matches: impl Fn(&str) -> bool,
    ) {
        let Ok(entries) = fs::read_dir(directory) else {
            return;
        };
        for entry in entries.flatten() {
            if entry.file_name().to_str().is_some_and(&matches) {
                self.file(server, entry.path());
            }
        }
    }

    fn datastore(&mut self, server: &'static str, dir: &Path) {
        let db = dir.join(if server == "Open WebUI" {
            "webui.db"
        } else {
            "database.db"
        });
        if db.is_file() {
            self.note(server, db.display().to_string(), "server_chat_database");
        } else if server == "LocalAI" && dir.join("chats").is_dir() {
            self.note(
                server,
                dir.join("chats").display().to_string(),
                "server_chat_store",
            );
        }
    }

    fn items(mut self) -> Vec<Value> {
        let mut grouped = BTreeMap::<(&str, PathBuf), Vec<PathBuf>>::new();
        let mut with_locations = HashSet::new();
        for (path, server) in self.files {
            let Some(parent) = path.parent() else {
                continue;
            };
            with_locations.insert(server);
            grouped
                .entry((server, parent.into()))
                .or_default()
                .push(path);
        }
        let mut items: Vec<_> = grouped
            .into_iter()
            .map(|((server, root), files)| json!({"name":server,"path":root,"files":files}))
            .collect();
        with_locations.extend(self.notes.iter().map(|(server, _, _)| *server));
        self.notes.extend(
            self.installed
                .into_iter()
                .filter(|name| !with_locations.contains(name))
                .map(|name| (name, String::new(), "server_no_logs")),
        );
        items.extend(
            self.notes
                .into_iter()
                .map(|(server, path, reason)| json!({"name":server,"path":path,"note":reason})),
        );
        items
    }
}

fn local_files(inventory: &mut Inventory) {
    let home = absolute_env("HOME");
    let state =
        absolute_env("XDG_STATE_HOME").or_else(|| Some(home.as_ref()?.join(".local/state")));
    let bin_dirs = env::var_os("PATH")
        .map(|path| env::split_paths(&path).collect::<Vec<_>>())
        .unwrap_or_default();
    for &(server, commands) in SERVERS {
        for command in commands {
            for bin in bin_dirs.iter().map(|dir| dir.join(command)).filter(|path| {
                fs::metadata(path).is_ok_and(|meta| meta.is_file() && meta.mode() & 0o111 != 0)
            }) {
                inventory.installed.insert(server);
                if server == "Open WebUI" {
                    if let Some(lib) = bin
                        .parent()
                        .and_then(Path::parent)
                        .map(|root| root.join("lib"))
                    {
                        if let Ok(entries) = fs::read_dir(lib) {
                            for entry in entries.flatten().filter(|entry| {
                                entry.file_name().to_string_lossy().starts_with("python")
                            }) {
                                inventory.datastore(
                                    server,
                                    &entry.path().join("site-packages/open_webui/data"),
                                );
                            }
                        }
                    }
                }
            }
            let system_logs = Path::new("/var/log");
            inventory.directory(server, system_logs, |name| {
                name.strip_prefix(command)
                    .is_some_and(|suffix| suffix == ".log" || suffix.starts_with(".log."))
                    && log_filename(name)
            });
            inventory.directory(server, &system_logs.join(command), log_filename);
            if let Some(state) = &state {
                let dir = state.join(command);
                inventory.directory(server, &dir, log_filename);
                inventory.directory(server, &dir.join("logs"), log_filename);
            }
        }
    }
    if let Some(home) = home {
        if home.join(".ollama/models").is_dir() {
            inventory.installed.insert("Ollama");
        }
        let ollama = home.join(".ollama");
        inventory.directory("Ollama", &ollama, |name| {
            matches!(name, "history" | "history.tmp") || log_filename(name)
        });
        inventory.directory("Ollama", &ollama.join("logs"), log_filename);
        for studio in [
            Some(home.join(".lmstudio")),
            crate::agents::cache_home().map(|cache| cache.join("lm-studio")),
        ]
        .into_iter()
        .flatten()
        {
            if studio.is_dir() {
                inventory.installed.insert("LM Studio");
            }
            for logs in ["logs", "server-logs"] {
                inventory.directory("LM Studio", &studio.join(logs), log_filename);
            }
            inventory.directory("LM Studio", &studio.join("conversations"), |name| {
                name.ends_with(".json")
            });
        }
        for path in [".open-webui", ".local/share/open-webui", ".open-webui/data"] {
            inventory.datastore("Open WebUI", &home.join(path));
        }
        inventory.datastore("LocalAI", &home.join(".local/share/localai"));
    }
    if let Some(path) = absolute_env("LLAMA_ARG_LOG_FILE") {
        if manual_filename(&path) {
            inventory.file("llama-server", path);
        }
    }
}

fn proc_dirs() -> impl Iterator<Item = PathBuf> {
    fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            entry.file_name().to_str()?.parse::<u32>().ok()?;
            Some(entry.path())
        })
}

fn proc_words(path: &Path) -> Vec<u8> {
    let mut bytes = Vec::new();
    if let Ok(file) = File::open(path) {
        let _ = file.take(128 * 1024).read_to_end(&mut bytes);
    }
    bytes
}

fn command_name(command: &str) -> Option<&'static str> {
    let base = Path::new(command).file_name()?.to_str()?;
    let base = base.strip_suffix(".AppImage").unwrap_or(base);
    server_name(base).or_else(|| base.starts_with("LM-Studio-").then_some("LM Studio"))
}

fn process_server(args: &[&str]) -> Option<&'static str> {
    let program = args.first()?;
    command_name(program).or_else(|| {
        let interpreter = Path::new(program).file_name()?.to_str()?;
        if !interpreter.starts_with("python") {
            return None;
        }
        match args.get(1..)? {
            ["-m", module, ..] => match *module {
                "vllm.entrypoints.openai.api_server" => Some("vLLM"),
                "sglang.launch_server" => Some("SGLang"),
                _ => None,
            },
            [script, ..] => command_name(script),
            _ => None,
        }
    })
}

fn option<'a>(args: &[&'a str], key: &str) -> Option<&'a str> {
    args.iter()
        .enumerate()
        .find_map(|(index, arg)| {
            if *arg == key {
                args.get(index + 1).copied()
            } else {
                arg.split_once('=')
                    .filter(|(name, _)| *name == key)
                    .map(|(_, value)| value)
            }
        })
        .filter(|value| !value.is_empty())
}

fn process_files(inventory: &mut Inventory) {
    for proc in proc_dirs() {
        let words = proc_words(&proc.join("cmdline"));
        let args: Vec<_> = words
            .split(|byte| *byte == 0)
            .map(|word| std::str::from_utf8(word).unwrap_or(""))
            .collect();
        let Some(server) = process_server(&args) else {
            continue;
        };
        inventory.installed.insert(server);
        for fd in ["fd/1", "fd/2"] {
            if let Ok(path) = fs::read_link(proc.join(fd)) {
                if path.is_absolute()
                    && path
                        .file_name()
                        .and_then(OsStr::to_str)
                        .is_some_and(log_filename)
                {
                    inventory.file(server, path);
                }
            }
        }
        let cwd = fs::read_link(proc.join("cwd")).ok();
        let resolve = |path: &str| {
            let path = Path::new(path);
            if path.is_absolute() {
                Some(path.to_path_buf())
            } else {
                Some(cwd.as_ref()?.join(path))
            }
        };
        let variables = proc_words(&proc.join("environ"));
        let variable = |name: &str| {
            variables
                .split(|byte| *byte == 0)
                .filter_map(|entry| std::str::from_utf8(entry).ok())
                .find_map(|entry| {
                    entry
                        .split_once('=')
                        .filter(|(key, _)| *key == name)
                        .map(|(_, value)| value)
                })
                .filter(|value| !value.is_empty())
        };
        let log_path = option(&args, "--log-file").or_else(|| {
            (server == "llama-server")
                .then(|| variable("LLAMA_ARG_LOG_FILE"))
                .flatten()
        });
        if let Some(path) = log_path
            .and_then(resolve)
            .filter(|path| manual_filename(path))
        {
            inventory.file(server, path);
        }
        if server == "Open WebUI" {
            if let Some(path) = variable("DATA_DIR").and_then(resolve) {
                inventory.datastore(server, &path);
            }
        } else if server == "LocalAI" {
            let data = option(&args, "--data-path").or_else(|| variable("LOCALAI_DATA_PATH"));
            if let Some(path) = data
                .and_then(resolve)
                .or_else(|| cwd.map(|cwd| cwd.join("data")))
            {
                inventory.datastore(server, &path);
            }
        }
    }
}

fn command_output(program: &str, args: &[&str]) -> String {
    Command::new("timeout")
        .args(["2s", program])
        .args(args)
        .env_remove("DOCKER_HOST")
        .env_remove("DOCKER_CONTEXT")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map(|output| String::from_utf8_lossy(&output.stdout).into_owned())
        .unwrap_or_default()
}

fn service_files(inventory: &mut Inventory) {
    let units: Vec<_> = SERVERS
        .iter()
        .flat_map(|(_, commands)| commands.iter())
        .map(|name| format!("{name}.service"))
        .collect();
    for scope in ["--system", "--user"] {
        let variants = command_output(
            "systemctl",
            &[
                scope,
                "list-unit-files",
                "--type=service",
                "--no-legend",
                "--no-pager",
                "llama-*.service",
            ],
        );
        let mut show = vec![
            scope,
            "show",
            "--no-pager",
            "--property=Id,LoadState,StandardOutput,StandardError,FragmentPath,DropInPaths",
        ];
        show.extend(units.iter().map(String::as_str));
        show.extend(
            variants
                .lines()
                .filter_map(|line| line.split_whitespace().next())
                .filter(|unit| {
                    unit.starts_with("llama-")
                        && unit.ends_with(".service")
                        && !units.iter().any(|known| known == unit)
                }),
        );
        let output = command_output("systemctl", &show);
        for block in output.split("\n\n") {
            let values: BTreeMap<_, _> = block
                .lines()
                .filter_map(|line| line.split_once('='))
                .collect();
            if values.get("LoadState") != Some(&"loaded") {
                continue;
            }
            let Some(unit) = values.get("Id") else {
                continue;
            };
            let Some(server) = server_name(unit).or_else(|| {
                (unit.starts_with("llama-") && unit.ends_with(".service")).then_some("llama-server")
            }) else {
                continue;
            };
            inventory.installed.insert(server);
            let mut redirected = BTreeMap::new();
            let unit_files = values.get("FragmentPath").into_iter().copied().chain(
                values
                    .get("DropInPaths")
                    .into_iter()
                    .flat_map(|paths| paths.split_ascii_whitespace()),
            );
            for path in unit_files.filter(|path| Path::new(path).is_absolute()) {
                read_unit_redirects(Path::new(path), &mut redirected);
            }
            for path in redirected.into_values() {
                inventory.file(server, path);
            }
            if ["StandardOutput", "StandardError"].iter().any(|key| {
                values
                    .get(key)
                    .is_some_and(|target| target.starts_with("journal"))
            }) {
                let scope = if scope == "--user" { " --user" } else { "" };
                inventory.note(
                    server,
                    format!("journalctl{scope} -u {unit}"),
                    "server_log_journal",
                );
            }
        }
    }
}

fn read_unit_redirects(path: &Path, redirects: &mut BTreeMap<&'static str, PathBuf>) {
    let file = proc_words(path);
    let mut service = false;
    for line in String::from_utf8_lossy(&file).lines().map(str::trim) {
        if line.starts_with('[') {
            service = line == "[Service]";
        }
        if !service {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = match key.trim() {
            "StandardOutput" => "stdout",
            "StandardError" => "stderr",
            _ => continue,
        };
        redirects.remove(key);
        let Some((mode, target)) = value.trim().split_once(':') else {
            continue;
        };
        let target = target.trim();
        let path = Path::new(target);
        if matches!(mode, "file" | "append" | "truncate")
            && path.is_absolute()
            && !target.contains(['%', '\\'])
            && manual_filename(path)
        {
            redirects.insert(key, path.into());
        }
    }
}

fn container_notes(inventory: &mut Inventory) {
    let runtime = absolute_env("XDG_RUNTIME_DIR");
    let sockets = [
        ("docker", Some(PathBuf::from("/var/run/docker.sock"))),
        (
            "docker",
            runtime.as_ref().map(|path| path.join("docker.sock")),
        ),
        (
            "podman",
            runtime.as_ref().map(|path| path.join("podman/podman.sock")),
        ),
    ];
    for (command, socket) in sockets {
        let Some(socket) =
            socket.filter(|path| fs::metadata(path).is_ok_and(|meta| meta.file_type().is_socket()))
        else {
            continue;
        };
        let url = format!("unix://{}", socket.display());
        let mut args = if command == "docker" {
            vec!["--host", &url]
        } else {
            vec!["--remote", "--url", &url]
        };
        args.extend(["ps", "-a", "--format", "{{.Image}}\t{{.Names}}"]);
        for line in command_output(command, &args).lines() {
            let Some((image, name)) = line.split_once('\t') else {
                continue;
            };
            let Some(image) = image
                .rsplit('/')
                .next()
                .and_then(|value| value.split([':', '@']).next())
            else {
                continue;
            };
            if let Some(server) = server_name(image) {
                inventory.note(
                    server,
                    format!("{command} logs {name}"),
                    "server_log_container",
                );
            }
        }
    }
}

pub(crate) fn locations(input: &Value) -> Result<Vec<Value>, String> {
    let mut inventory = Inventory::default();
    local_files(&mut inventory);
    if !crate::work::cancelled() {
        process_files(&mut inventory);
        service_files(&mut inventory);
        container_notes(&mut inventory);
    }
    if let Some(files) = input.get("log_files") {
        for file in files.as_array().ok_or("invalid_parameter")? {
            let path = PathBuf::from(file.as_str().ok_or("invalid_parameter")?);
            if !path.is_absolute() {
                return Err("invalid_parameter".into());
            }
            if !manual_filename(&path) {
                inventory.note(
                    "Selected log",
                    path.display().to_string(),
                    "server_log_invalid",
                );
            } else if !path.is_file() {
                inventory.note(
                    "Selected log",
                    path.display().to_string(),
                    "server_log_unavailable",
                );
            } else {
                inventory.file("Selected log", path);
            }
        }
    }
    Ok(inventory.items())
}

pub(crate) fn open_logs(wanted: &HashSet<(u64, u64)>) -> HashSet<(u64, u64)> {
    proc_dirs()
        .filter_map(|process| fs::read_dir(process.join("fd")).ok())
        .flatten()
        .flatten()
        .filter_map(|fd| {
            let path = fd.path();
            let metadata = path.metadata().ok()?;
            let identity = (metadata.dev(), metadata.ino());
            if !wanted.contains(&identity) {
                return None;
            }
            let info =
                fs::read_to_string(path.parent()?.parent()?.join("fdinfo").join(fd.file_name()))
                    .ok()?;
            let flags = info.lines().find_map(|line| line.strip_prefix("flags:"))?;
            let flags = i32::from_str_radix(flags.trim(), 8).ok()?;
            (flags & libc::O_ACCMODE != libc::O_RDONLY).then_some(identity)
        })
        .collect()
}
