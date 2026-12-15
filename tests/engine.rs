use serde_json::{json, Value};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static NEXT: AtomicUsize = AtomicUsize::new(0);

struct Sandbox(PathBuf);

impl Sandbox {
    fn new() -> Self {
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "cleanit-test-{}-{timestamp}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        for name in [
            "runtime", "home", "data", "cache", "state", "config", "files",
        ] {
            fs::create_dir(root.join(name)).unwrap();
        }
        Self(root)
    }

    fn call(&self, operation: &str, payload: Value) -> Value {
        let path = std::env::var_os("PATH").unwrap_or_default();
        let path = std::env::join_paths(
            std::iter::once(self.0.join("bin")).chain(std::env::split_paths(&path)),
        )
        .unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_cleanit"))
            .args(["api", operation, &payload.to_string()])
            .env_remove("CODEX_HOME")
            .env_remove("CODEX_SQLITE_HOME")
            .env_remove("CLAUDE_CONFIG_DIR")
            .env_remove("OPENCODE_DB")
            .env_remove("PI_CODING_AGENT_DIR")
            .env_remove("PI_CODING_AGENT_SESSION_DIR")
            .env_remove("GEMINI_CLI_HOME")
            .env_remove("LLAMA_ARG_LOG_FILE")
            .env("HOME", self.0.join("home"))
            .env("PATH", path)
            .env("XDG_RUNTIME_DIR", self.0.join("runtime"))
            .env("XDG_DATA_HOME", self.0.join("data"))
            .env("XDG_CACHE_HOME", self.0.join("cache"))
            .env("XDG_STATE_HOME", self.0.join("state"))
            .env("XDG_CONFIG_HOME", self.0.join("config"))
            .output()
            .unwrap();
        let stdout = String::from_utf8(output.stdout).unwrap();
        let response: Value = serde_json::from_str(stdout.lines().last().unwrap()).unwrap();
        assert_eq!(response["ok"], output.status.success());
        assert_eq!(response["version"], 1);
        assert_eq!(response["operation"], operation);
        response
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn llm_history_detects_ollama_and_a_running_llama_server_and_skips_its_open_log() {
    let sandbox = Sandbox::new();
    let ollama = sandbox.0.join("home/.ollama");
    fs::create_dir_all(ollama.join("models")).unwrap();
    fs::write(ollama.join("history"), "generated prompt history").unwrap();
    let model = ollama.join("models/weights.gguf");
    fs::write(&model, "fixture").unwrap();
    let database = sandbox.0.join("home/.open-webui/webui.db");
    fs::create_dir_all(database.parent().unwrap()).unwrap();
    fs::write(&database, "stand-in for the chat database").unwrap();
    let running_log = sandbox.0.join("files/requests.log");
    let manual_log = sandbox.0.join("files/another-server.jsonl");
    fs::write(&manual_log, "{}").unwrap();
    let service_log = sandbox.0.join("files/daemon.log");
    fs::write(&service_log, "fixture").unwrap();
    fs::write(
        sandbox.0.join("config/llama-server.service"),
        format!(
            "[Service]\nStandardOutput=append:{}\n",
            service_log.display()
        ),
    )
    .unwrap();
    let bin = sandbox.0.join("bin");
    fs::create_dir(&bin).unwrap();
    let systemctl = bin.join("systemctl");
    fs::write(&systemctl, r#"#!/bin/sh
[ "$1" = "--system" ] || exit 0
if [ "$2" = "list-unit-files" ]; then
  printf '%s\n' 'llama-embed.service enabled enabled'
  exit 0
fi
printf '%s\n' Id=ollama.service LoadState=loaded StandardOutput=journal "" \
  Id=llama-server.service LoadState=loaded StandardOutput=append "FragmentPath=$XDG_CONFIG_HOME/llama-server.service" ""
for unit in "$@"; do
  if [ "$unit" = llama-embed.service ]; then
    printf '%s\n' Id=llama-embed.service LoadState=loaded StandardOutput=journal
  fi
done
"#).unwrap();
    fs::set_permissions(systemctl, fs::Permissions::from_mode(0o700)).unwrap();
    std::os::unix::fs::symlink("/usr/bin/true", bin.join("vllm")).unwrap();
    let log = fs::File::create(&running_log).unwrap();
    let mut server = Command::new("cat")
        .arg0("llama-server")
        .stdin(Stdio::piped())
        .stdout(Stdio::from(log))
        .spawn()
        .unwrap();
    let scan = sandbox.call(
        "clean.groups.scan",
        json!({"category":"llm-history","log_files":[manual_log,model]}),
    );
    let groups = scan["data"]["groups"].as_array().unwrap();
    let directory = running_log.parent().unwrap();
    let logs = [
        ("Ollama", ollama.as_path(), "history"),
        ("llama-server", directory, "requests.log"),
        ("Selected log", directory, "another-server.jsonl"),
    ];
    let selected_groups: Vec<_> = logs
        .iter()
        .map(|(name, path, file)| {
            let group = groups
                .iter()
                .find(|group| {
                    group["name"] == *name
                        && group["path"] == json!(path)
                        && group["scan"].is_object()
                })
                .unwrap_or_else(|| panic!("Missing entry {file}: {scan}"));
            let ids: Vec<_> = group["scan"]["entries"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|entry| entry["relative_path"] == *file)
                .map(|entry| &entry["id"])
                .collect();
            assert_eq!(ids.len(), 1, "{group}");
            json!({"manifest_id":group["scan"]["manifest_id"],"selected_ids":ids})
        })
        .collect();
    assert!(groups
        .iter()
        .any(|group| group["note"] == "server_chat_database"
            && group["path"] == json!(database)
            && group["scan"].is_null()));
    assert!(groups
        .iter()
        .any(|group| group["note"] == "server_log_invalid"
            && group["path"] == json!(model)
            && group["scan"].is_null()));
    assert!(groups.iter().any(|group| group["name"] == "Ollama"
        && group["note"] == "server_log_journal"
        && group["scan"].is_null()));
    assert!(groups.iter().any(|group| group["name"] == "llama-server"
        && group["path"] == "journalctl -u llama-embed.service"
        && group["note"] == "server_log_journal"));
    assert!(groups
        .iter()
        .any(|group| group["name"] == "vLLM" && group["note"] == "server_no_logs"));
    assert!(groups.iter().any(|group| group["name"] == "llama-server"
        && group["scan"]["entries"].as_array().is_some_and(|entries| {
            entries
                .iter()
                .any(|entry| entry["path"] == json!(service_log))
        })));
    let denied = sandbox.call(
        "clean.scan",
        json!({"category":"llm-history","root":directory}),
    );
    assert_eq!(denied["error"]["detail"], "root_not_allowed");
    let preview = sandbox.call("clean.groups.preview", json!({"groups":selected_groups}));
    assert_eq!(preview["data"]["totals"]["items"], 3, "{preview}");
    let previews = &preview["data"]["previews"];
    let applied = sandbox.call(
        "clean.groups.apply",
        json!({"previews":previews,"confirmed":true}),
    );
    drop(server.stdin.take());
    server.wait().unwrap();
    assert_eq!(applied["data"]["totals"]["trashed"], 2, "{applied}");
    assert_eq!(
        applied["data"]["groups"][1]["receipt"]["results"][0]["reason"], "server_log_open",
        "{applied}"
    );
    assert!(running_log.is_file());
    let retried = sandbox.call(
        "clean.groups.apply",
        json!({"previews":previews,"confirmed":true}),
    );
    assert_eq!(retried["data"]["totals"]["trashed"], 1, "{retried}");
    for path in [ollama.join("history"), running_log, manual_log] {
        assert!(!path.exists(), "{}", path.display());
    }
    assert!(model.is_file());
    assert!(database.is_file());
    assert!(service_log.is_file());
}

#[test]
fn agent_temporaries_discover_each_application_and_keep_the_age_rule() {
    let sandbox = Sandbox::new();
    let locations = [
        ("OpenCode", "cache/opencode"),
        ("Codex", "home/.codex/tmp"),
        ("Claude Code", "home/.claude/cache"),
    ];
    for (_, relative) in locations {
        let root = sandbox.0.join(relative);
        fs::create_dir_all(&root).unwrap();
        let old = fs::File::create(root.join("old.log")).unwrap();
        old.set_times(fs::FileTimes::new().set_modified(UNIX_EPOCH))
            .unwrap();
        fs::write(root.join("recent.log"), "recent").unwrap();
    }
    let response = sandbox.call("clean.locations", json!({"category": "temporary"}));
    let items = response["data"]["items"].as_array().unwrap();
    for (name, relative) in locations {
        let root = sandbox.0.join(relative);
        assert!(items
            .iter()
            .any(|item| item["name"] == name && item["path"] == json!(root)));
        let scan = sandbox.call("clean.scan", json!({"category":"temporary","root":root}));
        assert_eq!(scan["data"]["totals"]["files"], 1, "{scan}");
        assert_eq!(scan["data"]["entries"][0]["relative_path"], "old.log");
    }
}

#[test]
fn agent_history_moves_saved_context_and_keeps_agent_configuration() {
    let sandbox = Sandbox::new();
    let history = [
        "data/opencode/storage/message/ses_test/message.json",
        "home/.codex/archived_sessions/old.jsonl",
        "home/.codex/history.jsonl",
        "home/.claude/projects/project/memory/MEMORY.md",
        "home/.claude/projects/project/session/subagents/agent.jsonl",
        "home/.pi/agent/sessions/project/session.jsonl",
        "home/.gemini/tmp/project/chats/session.json",
    ];
    let config = [
        "data/opencode/auth.json",
        "data/opencode/storage/project/project.json",
        "home/.codex/config.toml",
        "home/.claude/CLAUDE.md",
        "home/.pi/agent/settings.json",
        "home/.gemini/tmp/project/settings.json",
    ];
    for relative in history.into_iter().chain(config) {
        let path = sandbox.0.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "fixture").unwrap();
    }
    std::os::unix::fs::symlink(
        sandbox.0.join(config[3]),
        sandbox.0.join("home/.claude/projects/project/linked.jsonl"),
    )
    .unwrap();
    let scan = sandbox.call("clean.groups.scan", json!({"category":"agent-history"}));
    let groups = scan["data"]["groups"].as_array().unwrap();
    assert_eq!(groups.len(), 5, "{scan}");
    let selections = groups
        .iter()
        .map(|group| json!({"manifest_id":group["scan"]["manifest_id"], "all":true}))
        .collect::<Vec<_>>();
    let plan = sandbox.call("clean.groups.preview", json!({"groups":selections}));
    assert_eq!(plan["data"]["totals"]["items"], history.len(), "{plan}");
    let previews = &plan["data"]["previews"];
    let denied = sandbox.call("clean.groups.apply", json!({"previews":previews}));
    assert_eq!(denied["error"]["detail"], "confirmation_required");
    let result = sandbox.call(
        "clean.groups.apply",
        json!({"previews":previews,"confirmed":true}),
    );
    assert_eq!(
        result["data"]["totals"]["trashed"],
        history.len(),
        "{result}"
    );
    for relative in history {
        assert!(!sandbox.0.join(relative).exists(), "{relative}");
    }
    for relative in config {
        assert!(sandbox.0.join(relative).is_file(), "{relative}");
    }
}

#[test]
fn codex_history_database_preserves_other_tables_and_rejects_stale_previews() {
    if !Command::new("sqlite3")
        .arg("--version")
        .output()
        .is_ok_and(|out| out.status.success())
    {
        return;
    }
    let sandbox = Sandbox::new();
    let database = sandbox.0.join("home/.codex/state_5.sqlite");
    fs::create_dir_all(database.parent().unwrap()).unwrap();
    let sql = |query: &str| {
        let output = Command::new("sqlite3")
            .env("HOME", sandbox.0.join("home"))
            .arg(&database)
            .arg(query)
            .output()
            .unwrap();
        assert!(output.status.success(), "{:?}", output);
        String::from_utf8(output.stdout).unwrap()
    };
    sql("PRAGMA journal_mode=WAL; CREATE TABLE threads(id); CREATE TABLE projects(id); INSERT INTO threads VALUES (1); INSERT INTO projects VALUES (1);");
    let preview = || {
        let scan = sandbox.call("clean.groups.scan", json!({"category":"agent-history"}));
        let manifest = &scan["data"]["groups"][0]["scan"]["manifest_id"];
        assert_eq!(
            scan["data"]["groups"][0]["scan"]["entries"][0]["kind"], "agent-database",
            "{scan}"
        );
        let plan = sandbox.call(
            "clean.groups.preview",
            json!({"groups":[{"manifest_id":manifest,"all":true}]}),
        );
        assert_eq!(plan["data"]["totals"]["permanent_count"], 1, "{plan}");
        plan["data"]["previews"].clone()
    };
    let stale_plan = preview();
    let mut trash_preview = stale_plan.clone();
    trash_preview[0]["destination"] = json!("trash");
    let mismatched = sandbox.call(
        "clean.groups.apply",
        json!({"previews":trash_preview,"confirmed":true}),
    );
    assert_eq!(
        mismatched["data"]["groups"][0]["error"], "confirmation_mismatch",
        "{mismatched}"
    );
    sql("INSERT INTO threads VALUES (2);");
    let stale = sandbox.call(
        "clean.groups.apply",
        json!({"previews":stale_plan,"confirmed":true}),
    );
    assert_eq!(
        stale["data"]["groups"][0]["receipt"]["results"][0]["reason"], "changed",
        "{stale}"
    );
    assert_eq!(sql("SELECT count(*) FROM threads;"), "2\n");
    let applied = sandbox.call(
        "clean.groups.apply",
        json!({"previews":preview(),"confirmed":true}),
    );
    assert_eq!(applied["data"]["totals"]["cleared"], 1, "{applied}");
    assert_eq!(
        sql("SELECT count(*) FROM threads; SELECT count(*) FROM projects;"),
        "0\n1\n"
    );
}

#[test]
fn personal_files_require_confirmation_for_trash_and_permanent_emptying() {
    let sandbox = Sandbox::new();
    let root = sandbox.0.join("files");
    let small = root.join("small.txt");
    let large = root.join("larger #1.txt");
    fs::write(&small, [0u8; 9]).unwrap();
    fs::write(&large, [0u8; 10]).unwrap();
    std::os::unix::fs::symlink(&small, root.join("symlink")).unwrap();

    let scan = sandbox.call(
        "clean.scan",
        json!({
            "root": root, "category": "personal", "page_size": 1
        }),
    );
    assert_eq!(scan["data"]["totals"]["files"], 2, "{scan}");
    let manifest = &scan["data"]["manifest_id"];
    let entry = &scan["data"]["entries"][0];
    assert_eq!(entry["logical_bytes"], "10");
    assert_eq!(scan["data"]["next_cursor"], 1);
    let page = sandbox.call(
        "clean.page",
        json!({ "manifest_id": manifest, "cursor": 1 }),
    );
    assert_eq!(page["data"]["entries"][0]["logical_bytes"], "9");

    let selection = json!([entry["id"]]);
    let preview = sandbox.call(
        "clean.preview",
        json!({
            "manifest_id": manifest, "selected_ids": selection
        }),
    );
    let mut apply = json!({
        "manifest_id": manifest,
        "revision": preview["data"]["revision"],
        "selected_ids": selection,
        "confirmation_token": preview["data"]["confirmation_token"],
        "destination": "trash",
        "confirmed": false
    });
    assert_eq!(sandbox.call("clean.apply", apply.clone())["ok"], false);
    assert!(large.exists());
    apply["confirmed"] = json!(true);
    let receipt = sandbox.call("clean.apply", apply);
    assert_eq!(receipt["data"]["trashed"], 1, "{receipt}");
    assert!(!large.exists());
    assert!(small.exists());

    let trash = sandbox.call("trash.list", json!({}));
    let items = trash["data"]["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    let ids = json!([items[0]["id"]]);
    assert_eq!(
        sandbox.call("trash.empty", json!({ "ids": ids }))["ok"],
        false
    );
    assert_eq!(
        sandbox.call(
            "trash.empty",
            json!({
                "ids": ids, "confirmed": true
            })
        )["data"]["removed"],
        1
    );
    assert_eq!(
        sandbox.call("trash.list", json!({}))["data"]["items"],
        json!([])
    );
}

#[test]
fn analysis_cannot_be_turned_into_cleaning() {
    let sandbox = Sandbox::new();
    let root = sandbox.0.join("files");
    fs::write(root.join("file"), b"keep").unwrap();
    let scan = sandbox.call(
        "clean.scan",
        json!({ "root": root, "category": "analysis" }),
    );
    assert_eq!(scan["ok"], true, "{scan}");
    let preview = sandbox.call(
        "clean.preview",
        json!({
            "manifest_id": scan["data"]["manifest_id"],
            "selected_ids": [scan["data"]["entries"][0]["id"]]
        }),
    );
    assert_eq!(preview["ok"], false, "{preview}");
}

#[test]
fn user_schedule_starts_inactive_and_requires_existing_simulation_to_activate() {
    let sandbox = Sandbox::new();
    let created = sandbox.call(
        "schedule.create",
        json!({
            "kind": "scan", "name": "Test", "scope": sandbox.0.join("files"), "frequency": "weekly",
            "weekday": "Mon", "time": "08:00", "timezone": "local"
        }),
    );
    let config = &created["data"];
    assert_eq!(config["state"], "inactive", "{created}");
    let rejected = sandbox.call(
        "schedule.activate",
        json!({ "id": config["id"], "revision": config["revision"] }),
    );
    assert_eq!(rejected["ok"], false);
    assert!(!sandbox.0.join("config/systemd").exists());
    let simulation = sandbox.call("schedule.simulate", json!({ "id": config["id"] }));
    assert_eq!(simulation["ok"], true, "{simulation}");
    assert_eq!(simulation["data"]["revision"], config["revision"]);
    assert!(!sandbox.0.join("config/systemd").exists());
}

#[test]
fn folder_analysis_preserves_invalid_utf8_paths_and_filters_without_rescanning() {
    use std::ffi::OsString;
    use std::os::unix::ffi::{OsStrExt, OsStringExt};

    let sandbox = Sandbox::new();
    let directory = sandbox
        .0
        .join("files")
        .join(OsString::from_vec(b"raw-\xff".to_vec()));
    fs::create_dir(&directory).unwrap();
    fs::write(directory.join("small.txt"), [0; 1]).unwrap();
    fs::write(directory.join("large.txt"), [0; 10]).unwrap();
    fs::write(directory.join("large.log"), [0; 15]).unwrap();
    let encoded: String = directory
        .as_os_str()
        .as_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let folder = sandbox.call("folder-info", json!({ "path_bytes_hex": encoded }));
    assert_eq!(folder["data"]["folder"]["path_bytes_hex"], encoded);
    let scan = sandbox.call(
        "clean.scan",
        json!({
            "root_bytes_hex": encoded, "category": "analysis"
        }),
    );
    assert_eq!(scan["data"]["totals"]["files"], 3, "{scan}");
    let page = sandbox.call(
        "clean.page",
        json!({
            "manifest_id": scan["data"]["manifest_id"], "min_bytes": 10, "type": "txt",
            "query": "large", "order": "name"
        }),
    );
    assert_eq!(page["data"]["total"], 1);
    assert_eq!(page["data"]["entries"][0]["relative_path"], "large.txt");
}

#[test]
fn changed_file_is_skipped_and_retry_contains_only_the_previous_omission() {
    let sandbox = Sandbox::new();
    let root = sandbox.0.join("files");
    let changed = root.join("changed.txt");
    fs::write(&changed, b"old").unwrap();
    fs::write(root.join("unselected.txt"), b"keep").unwrap();
    let scan = sandbox.call(
        "clean.scan",
        json!({ "root": root, "category": "personal" }),
    );
    let data = &scan["data"];
    let manifest_id = &data["manifest_id"];
    let id = &data["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["relative_path"] == "changed.txt")
        .unwrap()["id"];
    let selected_ids = json!([id]);
    let preview = sandbox.call(
        "clean.preview",
        json!({
            "manifest_id": manifest_id, "selected_ids": selected_ids
        }),
    );
    fs::write(&changed, b"new").unwrap();
    let receipt = sandbox.call("clean.apply", json!({
        "manifest_id": manifest_id, "selected_ids": selected_ids,
        "revision": preview["data"]["revision"], "confirmation_token": preview["data"]["confirmation_token"],
        "destination": "trash", "confirmed": true
    }));
    assert_eq!(receipt["data"]["omitted"], 1, "{receipt}");
    assert_eq!(fs::read(&changed).unwrap(), b"new");
    let retry = sandbox.call("clean.retry", json!({ "manifest_id": manifest_id }));
    assert_eq!(retry["data"]["retry_ids"], selected_ids);
}

#[test]
fn grouped_cleanup_honors_whole_group_selection_and_individual_exclusions() {
    let sandbox = Sandbox::new();
    let fontconfig = sandbox.0.join("cache/fontconfig");
    let thumbnails = sandbox.0.join("cache/thumbnails");
    fs::create_dir(&fontconfig).unwrap();
    fs::create_dir(&thumbnails).unwrap();
    let remove = fontconfig.join("old.cache");
    let keep = fontconfig.join("keep.cache");
    let other_group = thumbnails.join("other.png");
    fs::write(&remove, b"old").unwrap();
    fs::write(&keep, b"keep").unwrap();
    fs::write(&other_group, b"image").unwrap();

    let scan = sandbox.call("clean.groups.scan", json!({ "category":"cache" }));
    let groups = scan["data"]["groups"].as_array().unwrap();
    assert_eq!(groups.len(), 2);
    let group = groups
        .iter()
        .find(|group| group["name"] == "Fontconfig")
        .unwrap();
    let manifest_id = &group["scan"]["manifest_id"];
    let selection = group["scan"]["entries"].as_array().unwrap();
    let excluded = selection
        .iter()
        .find(|entry| entry["relative_path"] == "keep.cache")
        .unwrap();

    let preview = sandbox.call(
        "clean.groups.preview",
        json!({
            "groups": [{"manifest_id":manifest_id,"all":true,"excluded_ids":[excluded["id"]]}]
        }),
    );
    assert_eq!(preview["data"]["totals"]["items"], 1, "{preview}");
    let previews = &preview["data"]["previews"];
    assert_eq!(
        sandbox.call("clean.groups.apply", json!({"previews":previews}))["ok"],
        false
    );
    let receipt = sandbox.call(
        "clean.groups.apply",
        json!({"previews":previews,"confirmed":true}),
    );
    assert_eq!(receipt["data"]["totals"]["trashed"], 1, "{receipt}");
    assert!(!remove.exists());
    assert!(keep.exists());
    assert!(other_group.exists());
}

#[test]
fn personal_cleanup_keeps_all_folder_results_in_a_single_review() {
    let sandbox = Sandbox::new();
    let root = sandbox.0.join("files");
    let mut folders = Vec::new();
    for index in 0..34 {
        let folder = root.join(format!("folder-{index}"));
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("sample.txt"), b"sample").unwrap();
        folders.push(folder);
    }
    let nested = folders[0].join("nested");
    fs::create_dir(&nested).unwrap();
    fs::write(nested.join("keep.txt"), b"keep").unwrap();

    let mut roots = folders.clone();
    roots.extend([folders[0].clone(), nested.clone()]);
    let scan = sandbox.call(
        "clean.groups.scan",
        json!({"category":"personal", "roots":roots}),
    );
    let groups = scan["data"]["groups"].as_array().unwrap();
    assert_eq!(groups.len(), folders.len());
    assert_eq!(groups[0]["scan"]["totals"]["files"], 2);

    let selection: Vec<_> = [0, 33]
        .iter()
        .map(|&index| {
            let data = &groups[index]["scan"];
            let entry = data["entries"]
                .as_array()
                .unwrap()
                .iter()
                .find(|entry| entry["relative_path"] == "sample.txt")
                .unwrap();
            json!({"manifest_id": data["manifest_id"], "selected_ids": [entry["id"]]})
        })
        .collect();
    let preview = sandbox.call("clean.groups.preview", json!({"groups": selection}));
    assert_eq!(preview["data"]["totals"]["items"], 2, "{preview}");
    let receipt = sandbox.call(
        "clean.groups.apply",
        json!({
            "previews": preview["data"]["previews"], "confirmed": true
        }),
    );
    assert_eq!(receipt["data"]["totals"]["trashed"], 2, "{receipt}");
    assert!(!folders[0].join("sample.txt").exists());
    assert!(!folders[33].join("sample.txt").exists());
    assert!(folders[1].join("sample.txt").is_file());
    assert!(nested.join("keep.txt").is_file());
}

#[test]
fn automatic_cleanup_can_simulate_an_explicit_personal_folder() {
    let sandbox = Sandbox::new();
    let folder = sandbox.0.join("home/Documents");
    fs::create_dir_all(folder.join("keep")).unwrap();
    let old = SystemTime::now() - std::time::Duration::from_secs(10 * 86_400);
    for path in [folder.join("old.txt"), folder.join("keep/old.txt")] {
        let file = fs::File::create(path).unwrap();
        file.set_times(fs::FileTimes::new().set_modified(old))
            .unwrap();
    }
    fs::write(folder.join("recent.txt"), b"recent").unwrap();
    std::os::unix::fs::symlink(folder.join("old.txt"), folder.join("link.txt")).unwrap();
    fs::write(sandbox.0.join("outside.txt"), b"outside").unwrap();

    let rule = sandbox.call(
        "schedule.create",
        json!({
            "kind":"rule", "category":"folder", "locations":[folder],
            "frequency":"daily", "time":"08:00", "minimum_age_days":7, "exclusions":["keep"]
        }),
    );
    assert_eq!(rule["data"]["enabled"], false, "{rule}");
    let id = &rule["data"]["id"];
    let preview = sandbox.call("schedule.simulate", json!({"id": id}));
    assert_eq!(preview["data"]["candidate_count"], 1, "{preview}");
    assert_eq!(preview["data"]["sample"][0]["relative_path"], "old.txt");
    assert_eq!(preview["data"]["folder_identity"]["path"], json!(folder));
    assert_eq!(sandbox.call("schedule.run", json!({"id": id}))["ok"], false);
    assert!(folder.join("old.txt").is_file());
    assert!(folder.join("keep/old.txt").is_file());
    assert!(sandbox.0.join("outside.txt").is_file());
    let run = sandbox.call(
        "schedule.run",
        json!({
            "id": id, "revision": rule["data"]["revision"], "confirmed": true
        }),
    );
    assert_eq!(run["data"]["enabled"], false, "{run}");
    assert_eq!(run["data"]["last_result"]["result"]["trashed"], 1);
    assert!(!folder.join("old.txt").exists());
    assert!(folder.join("keep/old.txt").is_file());
    assert!(sandbox.0.join("outside.txt").is_file());
}

#[test]
fn scheduled_scans_and_rules_keep_independent_notification_preferences() {
    let sandbox = Sandbox::new();
    let root = sandbox.0.join("files");
    let scan = sandbox.call(
        "schedule.create",
        json!({
            "kind":"scan", "name":"Scan", "scope":root, "frequency":"daily", "time":"08:00",
            "notify_execution":true, "notify_result":false
        }),
    );
    let rule = sandbox.call(
        "schedule.create",
        json!({
            "kind":"rule", "name":"Cleanup", "category":"folder", "locations":[root],
            "frequency":"daily", "time":"09:00", "minimum_age_days":7,
            "notify_execution":false, "notify_result":true
        }),
    );
    let scan = &scan["data"];
    let rule = &rule["data"];
    assert_eq!(scan["notify_execution"], true);
    assert_eq!(scan["notify_result"], false);
    assert_eq!(rule["notify_execution"], false);
    assert_eq!(rule["notify_result"], true);

    let update = sandbox.call(
        "schedule.notifications",
        json!({
            "id":scan["id"], "notify_result":true
        }),
    );
    assert_eq!(update["data"]["notify_execution"], true);
    assert_eq!(update["data"]["notify_result"], true);
    assert_eq!(update["data"]["revision"], scan["revision"]);
    assert_eq!(
        sandbox.call(
            "schedule.notifications",
            json!({
                "id":rule["id"], "notify_execution":"true"
            })
        )["ok"],
        false
    );

    let list = sandbox.call("schedule.list", json!({}));
    let tasks = list["data"]["schedules"].as_array().unwrap();
    assert_eq!(tasks[1]["notify_execution"], false);
    assert_eq!(tasks[1]["notify_result"], true);
}

#[test]
fn run_now_sends_enabled_execution_and_result_notifications() {
    use std::os::unix::fs::PermissionsExt;
    let sandbox = Sandbox::new();
    let root = sandbox.0.join("files");
    fs::write(root.join("note.txt"), "hello").unwrap();
    let capture = sandbox.0.join("notifications.txt");
    let mock = sandbox.0.join("notify-send");
    fs::write(
        &mock,
        format!(
            "#!/bin/sh\nshift 3\nprintf '%s|%s\\n' \"$1\" \"$2\" >> '{}'\n",
            capture.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&mock, fs::Permissions::from_mode(0o700)).unwrap();
    let run = |id: &Value| {
        Command::new(env!("CARGO_BIN_EXE_cleanit"))
            .args(["api", "schedule.run", &json!({"id":id}).to_string()])
            .env("HOME", sandbox.0.join("home"))
            .env("XDG_RUNTIME_DIR", sandbox.0.join("runtime"))
            .env("XDG_DATA_HOME", sandbox.0.join("data"))
            .env("XDG_CACHE_HOME", sandbox.0.join("cache"))
            .env("XDG_STATE_HOME", sandbox.0.join("state"))
            .env("XDG_CONFIG_HOME", sandbox.0.join("config"))
            .env("CLEANIT_LANG", "en")
            .env("CLEANIT_TEST_NOTIFY_SEND", &mock)
            .output()
            .unwrap()
    };
    let create = |execution: bool, result: bool| {
        sandbox.call(
            "schedule.create",
            json!({
                "kind":"scan", "name":"Scan", "scope":root, "frequency":"daily", "time":"08:00",
                "notify_execution":execution, "notify_result":result
            }),
        )["data"]["id"]
            .clone()
    };

    assert!(run(&create(true, true)).status.success());
    let both = fs::read_to_string(&capture).unwrap();
    let lines: Vec<_> = both.lines().collect();
    assert_eq!(lines.len(), 2, "{both}");
    assert_eq!(lines[0], "Cleanit|Task execution started.");
    assert!(
        lines[1].starts_with("Cleanit|Task execution completed."),
        "{both}"
    );

    fs::remove_file(&capture).unwrap();
    assert!(run(&create(false, true)).status.success());
    let result_only = fs::read_to_string(&capture).unwrap();
    assert_eq!(result_only.lines().count(), 1);
    assert!(result_only.contains("Task execution completed."));

    fs::remove_file(&capture).unwrap();
    assert!(run(&create(false, false)).status.success());
    assert!(!capture.exists());
}
