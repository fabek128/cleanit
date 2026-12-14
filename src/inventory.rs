//! Read-only storage and XDG folder inventory used by the UI protocol.
//!
//! This module deliberately performs no recursive directory walks. Storage
//! capacity comes from `statvfs` and folder properties from a single metadata
//! query.

use serde_json::{json, Value};
use std::collections::HashMap;
use std::env;
use std::ffi::CString;
use std::fs;
use std::os::fd::AsRawFd;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::UNIX_EPOCH;

const PROTOCOL_VERSION: u64 = 1;

/// Dispatches the phase-one JSON operations. `None` means another module owns
/// the operation name.
pub fn dispatch(op: &str, input: &Value) -> Option<Result<Value, String>> {
    let result = match op {
        "inventory" => no_fields(input).and_then(|_| inventory()),
        "inventory.watch" => no_fields(input).and_then(|_| watch_mounts()),
        "folders" => no_fields(input).and_then(|_| folders()),
        "folder-info" => folder_info(input),
        "open-location" => open_location(input),
        _ => return None,
    };
    Some(result)
}

fn no_fields(input: &Value) -> Result<(), String> {
    let object = input.as_object().ok_or("input must be a JSON object")?;
    if object.is_empty() {
        Ok(())
    } else {
        Err("operation does not accept fields".into())
    }
}

#[derive(Debug)]
struct Mount {
    major_minor: String,
    root: String,
    point: PathBuf,
    options: String,
    fs_type: String,
    source: String,
}

fn unescape_mount(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 3 < bytes.len() {
            if let Ok(code) = std::str::from_utf8(&bytes[i + 1..i + 4]) {
                if code.bytes().all(|b| (b'0'..=b'7').contains(&b)) {
                    if let Ok(byte) = u8::from_str_radix(code, 8) {
                        out.push(byte);
                        i += 4;
                        continue;
                    }
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    out
}

fn parse_mounts(contents: &[u8]) -> Vec<Mount> {
    contents
        .split(|byte| *byte == b'\n')
        .filter_map(|line| {
            let fields: Vec<_> = line.split(|byte| *byte == b' ').collect();
            let split = fields.iter().position(|field| *field == b"-")?;
            if split < 6 || fields.len() < split + 4 {
                return None;
            }
            Some(Mount {
                major_minor: String::from_utf8_lossy(fields[2]).into_owned(),
                root: String::from_utf8_lossy(&unescape_mount(fields[3])).into_owned(),
                point: PathBuf::from(std::ffi::OsString::from_vec(unescape_mount(fields[4]))),
                options: String::from_utf8_lossy(fields[5]).into_owned(),
                fs_type: String::from_utf8_lossy(fields[split + 1]).into_owned(),
                source: String::from_utf8_lossy(&unescape_mount(fields[split + 2])).into_owned(),
            })
        })
        .collect()
}

fn network(mount: &Mount) -> bool {
    matches!(
        mount.fs_type.as_str(),
        "nfs" | "nfs4" | "cifs" | "smb3" | "sshfs" | "fuse.sshfs" | "9p" | "ceph" | "glusterfs"
    ) || mount.source.starts_with("//")
}

pub(crate) fn mount_points() -> Vec<PathBuf> {
    fs::read("/proc/self/mountinfo")
        .ok()
        .map_or_else(Vec::new, |contents| {
            parse_mounts(&contents)
                .into_iter()
                .map(|mount| mount.point)
                .collect()
        })
}

pub(crate) fn local_mount_points() -> Vec<PathBuf> {
    fs::read("/proc/self/mountinfo")
        .ok()
        .map_or_else(Vec::new, |contents| {
            parse_mounts(&contents)
                .into_iter()
                .filter(|mount| !network(mount) && !is_pseudo_fs(&mount.fs_type))
                .map(|mount| mount.point)
                .collect()
        })
}

pub(crate) fn is_external_path(path: &Path) -> bool {
    let Ok(contents) = fs::read("/proc/self/mountinfo") else {
        return false;
    };
    let mounts = parse_mounts(&contents);
    let Some(mount) = mounts
        .iter()
        .filter(|mount| path.starts_with(&mount.point))
        .max_by_key(|mount| mount.point.as_os_str().as_bytes().len())
    else {
        return false;
    };
    if network(mount) || mount.point.starts_with("/run/media") || mount.point.starts_with("/media")
    {
        return true;
    }
    fs::canonicalize(Path::new("/sys/dev/block").join(&mount.major_minor)).is_ok_and(|device| {
        device.ancestors().any(|path| {
            path.file_name()
                .and_then(|value| value.to_str())
                .is_some_and(|name| name.starts_with("usb"))
                || fs::read_to_string(path.join("removable")).is_ok_and(|flag| flag.trim() == "1")
        })
    })
}

fn is_pseudo_fs(fs: &str) -> bool {
    matches!(
        fs,
        "proc"
            | "sysfs"
            | "devtmpfs"
            | "devpts"
            | "cgroup"
            | "cgroup2"
            | "securityfs"
            | "pstore"
            | "debugfs"
            | "tracefs"
            | "configfs"
            | "fusectl"
            | "mqueue"
            | "autofs"
            | "hugetlbfs"
            | "rpc_pipefs"
            | "nsfs"
            | "ramfs"
    )
}

fn statvfs_for(path: &Path) -> Option<(u64, u64, u64)> {
    let cpath = CString::new(path.as_os_str().as_bytes()).ok()?;
    // libc supplies the platform's exact struct layout.
    let mut stats = std::mem::MaybeUninit::<libc::statvfs64>::uninit();
    // `path` is a live mountpoint from the kernel's mount table.
    if unsafe { libc::statvfs64(cpath.as_ptr(), stats.as_mut_ptr()) } != 0 {
        return None;
    }
    let stats = unsafe { stats.assume_init() };
    let unit = if stats.f_frsize == 0 {
        stats.f_bsize
    } else {
        stats.f_frsize
    };
    #[cfg(target_pointer_width = "32")]
    let unit = u64::from(unit);
    Some((
        unit.saturating_mul(stats.f_blocks),
        unit.saturating_mul(stats.f_blocks.saturating_sub(stats.f_bfree)),
        unit.saturating_mul(stats.f_bavail),
    ))
}

fn watch_mounts() -> Result<Value, String> {
    let file = fs::File::open("/proc/self/mounts").map_err(|error| error.to_string())?;
    let mut event = libc::pollfd {
        fd: file.as_raw_fd(),
        events: libc::POLLPRI,
        revents: 0,
    };
    if unsafe { libc::poll(&mut event, 1, -1) } < 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    Ok(json!({"changed": true}))
}

fn block_devices() -> Vec<Value> {
    let Ok(output) = Command::new("lsblk")
        .args([
            "--json",
            "--bytes",
            "--list",
            "-o",
            "KNAME,PKNAME,PATH,TYPE,SIZE,RO,RM,TRAN,MODEL,FSTYPE,LABEL,MAJ:MIN",
        ])
        .stderr(Stdio::null())
        .output()
    else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    serde_json::from_slice::<Value>(&output.stdout)
        .ok()
        .and_then(|mut value| value["blockdevices"].take().as_array().cloned())
        .unwrap_or_default()
}

fn inventory() -> Result<Value, String> {
    let data =
        fs::read("/proc/self/mountinfo").map_err(|e| format!("cannot read mount table: {e}"))?;
    let mounts = parse_mounts(&data);
    let mut counts: HashMap<String, usize> = HashMap::new();
    for m in &mounts {
        if !is_pseudo_fs(&m.fs_type) {
            *counts.entry(m.major_minor.clone()).or_default() += 1;
        }
    }
    let blocks = block_devices();
    let mut items: Vec<Value> = mounts.into_iter().filter(|m| !is_pseudo_fs(&m.fs_type)).map(|m| {
        let id = format!("{}:{}", m.major_minor, crate::paths::encode(&m.point));
        let filesystem_id = m.major_minor.clone();
        let is_network = network(&m);
        let sys_path = PathBuf::from("/sys/dev/block").join(&m.major_minor);
        let device_path = fs::canonicalize(&sys_path).ok();
        let removable = device_path.as_ref().and_then(|p| p.ancestors().find_map(|p| fs::read_to_string(p.join("removable")).ok()))
            .is_some_and(|v| v.trim() == "1");
        let block = blocks.iter().find(|object| object["maj:min"] == m.major_minor || object["path"] == m.source);
        let parent = block.and_then(|item| blocks.iter().find(|object|
            item["pkname"].is_string() && object["kname"] == item["pkname"])).or(block);
        let removable = removable || block.is_some_and(|item| item["rm"] == true || item["tran"] == "usb");
        // Network metadata is safe to show without reading a possibly unavailable server.
        let capacity = if is_network { None } else { statvfs_for(&m.point) };
        let device = if m.source.starts_with('/') { Value::String(m.source.clone()) } else { Value::Null };
        json!({
            "id": id,
            "filesystem_id": filesystem_id,
            "shared": counts.get(&m.major_minor).copied().unwrap_or(0) > 1,
            "source": m.source,
            "device": device,
            "major_minor": m.major_minor,
            "mountpoint": path_string(&m.point),
            "mountpoint_bytes_hex": crate::paths::encode(&m.point),
            "mount_root": m.root,
            "group": parent.and_then(|item| item["path"].as_str()).unwrap_or(&m.source),
            "model": parent.and_then(|item| item["model"].as_str()),
            "label": block.and_then(|item| item["label"].as_str()),
            "transport": parent.and_then(|item| item["tran"].as_str()),
            "parent_capacity_bytes": parent.and_then(|item| item["size"].as_u64()).map(|size| size.to_string()),
            "filesystem": m.fs_type,
            "mounted": true,
            "readonly": m.options.split(',').any(|o| o == "ro"),
            "connection": if is_network { "network" } else if removable { "removable" } else if device_path.is_some() { "local" } else { "virtual" },
            "removable": removable,
            "capacity_bytes": capacity.map(|v| v.0.to_string()),
            "used_bytes": capacity.map(|v| v.1.to_string()),
            "available_bytes": capacity.map(|v| v.2.to_string()),
        })
    }).collect();
    for block in &blocks {
        let Some(device) = block["path"].as_str() else {
            continue;
        };
        let key = block["maj:min"].as_str().unwrap_or(device);
        if items
            .iter()
            .any(|item| item["major_minor"] == key || item["device"] == device)
            || block["fstype"] == "swap"
            || !matches!(
                block["type"].as_str(),
                Some("part" | "lvm" | "crypt" | "disk")
            )
            || blocks
                .iter()
                .any(|other| other["pkname"].is_string() && other["pkname"] == block["kname"])
        {
            continue;
        }
        let parent = blocks
            .iter()
            .find(|object| block["pkname"].is_string() && object["kname"] == block["pkname"])
            .unwrap_or(block);
        let removable = parent["rm"] == true || parent["tran"] == "usb";
        items.push(json!({
            "id": format!("{key}:unmounted"), "filesystem_id": key, "shared": false,
            "source": device, "device": device, "major_minor": key, "mountpoint": null,
            "group": parent["path"], "model": parent["model"], "label": block["label"],
            "filesystem": block["fstype"], "transport": parent["tran"],
            "mounted": false, "readonly": block["ro"], "connection": if removable {"removable"} else {"local"},
            "removable": removable, "capacity_bytes": block["size"].as_u64().map(|size| size.to_string()),
            "parent_capacity_bytes": parent["size"].as_u64().map(|size| size.to_string()),
            "used_bytes": null, "available_bytes": null
        }));
    }
    items.sort_by(|first, second| {
        let key = |value: &Value| value["group"].as_str().unwrap_or("").to_owned();
        key(first)
            .cmp(&key(second))
            .then_with(|| first["id"].as_str().cmp(&second["id"].as_str()))
    });
    Ok(json!({"version": PROTOCOL_VERSION, "items": items}))
}

fn home_dir() -> Option<PathBuf> {
    env::var_os("HOME").map(PathBuf::from)
}

fn xdg_dirs(home: &Path) -> HashMap<String, PathBuf> {
    let mut dirs = HashMap::new();
    let config = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".config"));
    if let Ok(text) = fs::read_to_string(config.join("user-dirs.dirs")) {
        for line in text.lines() {
            let line = line.trim();
            let Some((key, raw)) = line.split_once('=') else {
                continue;
            };
            let Some(id) = key
                .trim()
                .strip_prefix("XDG_")
                .and_then(|k| k.strip_suffix("_DIR"))
            else {
                continue;
            };
            let raw = raw.trim().trim_matches('"');
            let path = raw
                .strip_prefix("$HOME")
                .map(|suffix| home.join(suffix.trim_start_matches('/')))
                .or_else(|| {
                    raw.strip_prefix("${HOME}")
                        .map(|suffix| home.join(suffix.trim_start_matches('/')))
                })
                .or_else(|| Path::new(raw).is_absolute().then(|| PathBuf::from(raw)));
            if let Some(path) = path {
                let id = if id == "DOWNLOAD" {
                    "downloads".to_owned()
                } else {
                    id.to_ascii_lowercase()
                };
                dirs.insert(id, path);
            }
        }
    }
    for (id, default) in [
        ("desktop", "Desktop"),
        ("documents", "Documents"),
        ("downloads", "Downloads"),
        ("pictures", "Pictures"),
        ("music", "Music"),
        ("videos", "Videos"),
    ] {
        dirs.entry(id.to_owned())
            .or_insert_with(|| home.join(default));
    }
    dirs
}

fn folders() -> Result<Value, String> {
    let Some(home) = home_dir() else {
        return Err("HOME is not set".into());
    };
    let dirs = xdg_dirs(&home);
    let definitions = [
        ("desktop", "Desktop"),
        ("documents", "Documents"),
        ("downloads", "Downloads"),
        ("pictures", "Pictures"),
        ("music", "Music"),
        ("videos", "Videos"),
    ];
    let items: Vec<Value> = definitions
        .iter()
        .map(|(id, label)| {
            let path = dirs.get(*id).expect("default folder path");
            let mut folder = folder_properties(id, label, path, false);
            if path == &home {
                folder["available"] = json!(false);
            }
            folder
        })
        .collect();
    Ok(json!({"version": PROTOCOL_VERSION, "items": items}))
}

fn path_string(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn folder_properties(id: &str, label: &str, path: &Path, custom: bool) -> Value {
    match fs::metadata(path) {
        Ok(meta) => {
            let c = CString::new(path.as_os_str().as_bytes()).ok();
            let readable = c
                .as_ref()
                .is_some_and(|p| unsafe { libc::access(p.as_ptr(), libc::R_OK) == 0 });
            let writable = c
                .as_ref()
                .is_some_and(|p| unsafe { libc::access(p.as_ptr(), libc::W_OK) == 0 });
            let kind = if meta.is_dir() {
                "directory"
            } else if meta.is_file() {
                "file"
            } else {
                "other"
            };
            let mtime = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs().to_string());
            json!({"id": id, "label": label, "path": path_string(path), "path_bytes_hex": crate::paths::encode(path), "custom": custom, "available": true, "exists": true, "type": kind, "modified_unix_seconds": mtime, "readable": readable, "writable": writable, "size_bytes": meta.is_file().then(|| meta.len().to_string())})
        }
        Err(e) => {
            json!({"id": id, "label": label, "path": path_string(path), "path_bytes_hex": crate::paths::encode(path), "custom": custom, "available": false, "exists": e.kind() != std::io::ErrorKind::NotFound, "type": Value::Null, "modified_unix_seconds": Value::Null, "readable": false, "writable": false, "size_bytes": Value::Null})
        }
    }
}

fn requested_path(input: &Value) -> Result<PathBuf, String> {
    let object = input.as_object().ok_or("input must be a JSON object")?;
    if object.len() != 1 {
        return Err("expected exactly one field: path".into());
    }
    let path = if let Some(value) = object.get("path").and_then(Value::as_str) {
        PathBuf::from(value)
    } else {
        object
            .get("path_bytes_hex")
            .and_then(Value::as_str)
            .and_then(crate::paths::decode)
            .ok_or("path must be a string")?
    };
    if !path.is_absolute() {
        return Err("path must be absolute".into());
    }
    Ok(path)
}

fn folder_info(input: &Value) -> Result<Value, String> {
    let path = requested_path(input)?;
    let canonical = fs::canonicalize(&path).unwrap_or(path);
    Ok(
        json!({"version": PROTOCOL_VERSION, "folder": folder_properties("custom", "Custom folder", &canonical, true)}),
    )
}

fn open_location(input: &Value) -> Result<Value, String> {
    let path = requested_path(input)?;
    let path = fs::canonicalize(&path).map_err(|e| format!("location is unavailable: {e}"))?;
    let directory = if path.is_dir() {
        path.as_path()
    } else {
        path.parent().ok_or("location is unavailable")?
    };
    // Absolute paths cannot be mistaken for command options; the path is passed
    // as one argument and never interpreted by a shell.
    Command::new("xdg-open")
        .arg(directory.as_os_str())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("cannot open location: {e}"))?;
    Ok(json!({"version": PROTOCOL_VERSION, "opened": true, "path": path_string(directory)}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_mountinfo_escapes_and_identity() {
        let row = "36 25 8:1 / /mnt/My\\040Disk rw,relatime - ext4 /dev/sda1 rw";
        let mounts = parse_mounts(row.as_bytes());
        assert_eq!(mounts[0].point, Path::new("/mnt/My Disk"));
        assert_eq!(mounts[0].major_minor, "8:1");
        assert_eq!(mounts[0].fs_type, "ext4");
    }

    #[test]
    fn rejects_relative_or_malformed_paths() {
        assert!(requested_path(&json!({"path": "relative"})).is_err());
        assert!(requested_path(&json!({"path": 4})).is_err());
        assert!(requested_path(&json!({"path": "/tmp", "extra": true})).is_err());
    }

    #[test]
    fn unknown_operation_is_not_claimed() {
        assert!(dispatch("scan", &json!({})).is_none());
    }
}
