//! Folder explorer: one recursive scan builds a size index for every folder,
//! then browsing any depth only reads that index plus the folder itself.
//!
//! `explore.scan` walks a root on its device (it never crosses into other
//! mounts or follows symlinks) and stores, per folder, the cumulative size,
//! file and folder counts, newest change, and bytes per file kind, plus the
//! largest files overall. `explore.list` lists one folder of an index:
//! subfolders take their sizes from the index and files are read live.
//! Nothing here modifies files.

use crate::paths;
use serde_json::{json, Value};
use std::collections::{BinaryHeap, HashMap, HashSet};
use std::fs;
use std::io::Write;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Folders recorded per index. Larger trees are marked partial.
const MAX_DIRS: usize = 400_000;
/// Largest files kept per index for the "largest files" view.
const TOP_FILES: usize = 1_000;
/// Indexes kept on disk; older ones are removed.
const KEEP_INDEXES: usize = 8;
const DEFAULT_LIMIT: usize = 200;
const MAX_LIMIT: usize = 2_000;

pub(crate) const KINDS: [&str; 7] = [
    "images",
    "video",
    "audio",
    "documents",
    "archives",
    "code",
    "other",
];

/// Classify a file name into one of `KINDS` by its extension.
pub(crate) fn kind_of(name: &[u8]) -> usize {
    let name = String::from_utf8_lossy(name).to_lowercase();
    let extension = match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => ext,
        _ => return 6,
    };
    match extension {
        "jpg" | "jpeg" | "png" | "gif" | "webp" | "heic" | "heif" | "avif" | "bmp" | "tif"
        | "tiff" | "svg" | "raw" | "cr2" | "nef" | "arw" | "dng" | "psd" | "xcf" | "ico" => 0,
        "mp4" | "mkv" | "webm" | "mov" | "avi" | "m4v" | "wmv" | "flv" | "mpg" | "mpeg" | "3gp" => {
            1
        }
        "mp3" | "flac" | "wav" | "ogg" | "opus" | "m4a" | "aac" | "wma" | "aiff" | "mid" => 2,
        "pdf" | "doc" | "docx" | "odt" | "rtf" | "txt" | "md" | "xls" | "xlsx" | "ods" | "csv"
        | "ppt" | "pptx" | "odp" | "epub" | "mobi" | "tex" | "pages" | "numbers" | "key" => 3,
        "zip" | "tar" | "gz" | "tgz" | "xz" | "zst" | "bz2" | "7z" | "rar" | "iso" | "img"
        | "dmg" | "deb" | "rpm" | "pkg" | "appimage" | "flatpak" | "qcow2" | "vdi" | "vmdk" => 4,
        "rs" | "js" | "mjs" | "ts" | "tsx" | "jsx" | "py" | "c" | "h" | "cc" | "cpp" | "hpp"
        | "go" | "java" | "kt" | "rb" | "php" | "sh" | "lua" | "qml" | "json" | "toml" | "yaml"
        | "yml" | "html" | "css" | "scss" | "sql" | "swift" | "zig" | "o" | "a" | "so" | "rlib"
        | "class" | "jar" | "wasm" | "pyc" | "lock" => 5,
        _ => 6,
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub fn dispatch(op: &str, input: &Value) -> Option<Result<Value, String>> {
    let result = match op {
        "explore.scan" => scan(input),
        "explore.list" => list(input),
        "explore.recent" => recent(),
        _ => return None,
    };
    Some(result)
}

// ------------------------------------------------------------------ storage

fn index_dir() -> Result<PathBuf, String> {
    let base = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")))
        .ok_or("state_unavailable")?;
    let dir = base.join("cleanit").join("explore");
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dir)
        .map_err(|_| "state_unavailable")?;
    let meta = fs::symlink_metadata(&dir).map_err(|_| "state_unavailable")?;
    if !meta.is_dir() || meta.uid() != unsafe { libc::geteuid() } || meta.mode() & 0o077 != 0 {
        return Err("state_unavailable".into());
    }
    Ok(dir)
}

fn index_path(id: &str) -> Result<PathBuf, String> {
    if id.len() != 32 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("index_not_found".into());
    }
    Ok(index_dir()?.join(format!("{id}.json")))
}

fn prune(dir: &Path) {
    let mut files: Vec<_> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    files.sort_by_key(|a| std::cmp::Reverse(a.0));
    for (_, path) in files.into_iter().skip(KEEP_INDEXES) {
        let _ = fs::remove_file(path.with_extension("meta"));
        let _ = fs::remove_file(path);
    }
}

fn save(id: &str, index: &Value, meta: &Value) -> Result<(), String> {
    let path = index_path(id)?;
    write_private(&path, index)?;
    // A small sidecar lets `explore.recent` list indexes without parsing them.
    write_private(&path.with_extension("meta"), meta)
}

fn write_private(path: &Path, value: &Value) -> Result<(), String> {
    let tmp = path.with_extension("tmp");
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(&tmp)
        .map_err(|_| "state_unavailable")?;
    file.write_all(value.to_string().as_bytes())
        .map_err(|_| "state_unavailable")?;
    fs::rename(&tmp, path).map_err(|_| "state_unavailable".into())
}

// ------------------------------------------------------------------- scan

#[derive(Default, Clone)]
struct Folder {
    parent: usize,
    relative: Vec<u8>,
    allocated: u64,
    logical: u64,
    files: u64,
    dirs: u64,
    newest: u64,
    kinds: [u64; KINDS.len()],
    unreadable: bool,
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct TopFile {
    // Reverse ordering turns the max-heap into a min-heap on size.
    size: std::cmp::Reverse<u64>,
    relative: Vec<u8>,
    logical: u64,
    modified: u64,
    kind: usize,
}

fn requested_root(input: &Value) -> Result<PathBuf, String> {
    let path = match input.get("root_bytes_hex").and_then(Value::as_str) {
        Some(hex) => paths::decode(hex).ok_or("invalid_parameter")?,
        None => PathBuf::from(
            input
                .get("root")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .ok_or("invalid_parameter")?,
        ),
    };
    if !path.is_absolute() {
        return Err("invalid_parameter".into());
    }
    Ok(path)
}

fn scan(input: &Value) -> Result<Value, String> {
    let requested = requested_root(input)?;
    let include_external = input["include_external"] == true;
    if !include_external && crate::inventory::is_external_path(&requested) {
        return Err("external_volume_excluded".into());
    }
    let root = fs::canonicalize(&requested).map_err(|_| "root_unavailable")?;
    if !include_external && crate::inventory::is_external_path(&root) {
        return Err("external_volume_excluded".into());
    }
    let root_meta = fs::metadata(&root).map_err(|_| "root_unavailable")?;
    if !root_meta.is_dir() {
        return Err("root_not_directory".into());
    }
    let id = crate::cleaning::random_id();
    let started = now();
    let mut folders = vec![Folder::default()];
    let mut stack = vec![(0usize, root.clone())];
    let mut partial: HashSet<&str> = HashSet::new();
    let mut seen_inodes = HashSet::new();
    let mut top: BinaryHeap<TopFile> = BinaryHeap::new();
    let mut visited = 0u64;
    let mut total_files = 0u64;
    let mut total_bytes = 0u64;
    'walk: while let Some((index, dir)) = stack.pop() {
        if crate::work::cancelled() {
            partial.insert("cancelled");
            break;
        }
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(error) => {
                folders[index].unreadable = true;
                partial.insert(if error.kind() == std::io::ErrorKind::PermissionDenied {
                    "permission_denied"
                } else {
                    "unreadable"
                });
                continue;
            }
        };
        for entry in entries {
            visited += 1;
            if visited.is_multiple_of(512) {
                crate::work::progress(json!({
                    "work_id": id, "visited": visited, "files": total_files,
                    "directories": folders.len() - 1, "allocated_bytes": total_bytes.to_string(),
                    "current": String::from_utf8_lossy(&folders[index].relative),
                }));
                if crate::work::cancelled() {
                    partial.insert("cancelled");
                    break 'walk;
                }
            }
            let Ok(entry) = entry else {
                partial.insert("unreadable");
                continue;
            };
            let path = entry.path();
            let Ok(meta) = fs::symlink_metadata(&path) else {
                partial.insert("vanished");
                continue;
            };
            let name = entry.file_name();
            let relative = if folders[index].relative.is_empty() {
                name.as_bytes().to_vec()
            } else {
                let mut bytes = folders[index].relative.clone();
                bytes.push(b'/');
                bytes.extend_from_slice(name.as_bytes());
                bytes
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                // Other mounts are listed but never entered.
                if meta.dev() != root_meta.dev() {
                    partial.insert("mount_boundary");
                    continue;
                }
                if folders.len() >= MAX_DIRS {
                    partial.insert("entry_limit");
                    continue;
                }
                folders.push(Folder {
                    parent: index,
                    relative,
                    newest: meta.mtime().max(0) as u64,
                    ..Folder::default()
                });
                stack.push((folders.len() - 1, path));
                continue;
            }
            if !meta.is_file() {
                continue;
            }
            let allocated = if seen_inodes.insert((meta.dev(), meta.ino())) {
                meta.blocks().saturating_mul(512)
            } else {
                0
            };
            let kind = kind_of(name.as_bytes());
            let modified = meta.mtime().max(0) as u64;
            let folder = &mut folders[index];
            folder.files += 1;
            folder.allocated = folder.allocated.saturating_add(allocated);
            folder.logical = folder.logical.saturating_add(meta.len());
            folder.kinds[kind] = folder.kinds[kind].saturating_add(allocated);
            folder.newest = folder.newest.max(modified);
            total_files += 1;
            total_bytes = total_bytes.saturating_add(allocated);
            if top.len() < TOP_FILES
                || top
                    .peek()
                    .is_some_and(|smallest| smallest.size.0 < allocated)
            {
                top.push(TopFile {
                    size: std::cmp::Reverse(allocated),
                    relative,
                    logical: meta.len(),
                    modified,
                    kind,
                });
                if top.len() > TOP_FILES {
                    top.pop();
                }
            }
        }
    }
    // Children always come after their parent, so a reverse pass folds every
    // folder into its ancestors.
    for index in (1..folders.len()).rev() {
        let child = folders[index].clone();
        let parent = &mut folders[child.parent];
        parent.allocated = parent.allocated.saturating_add(child.allocated);
        parent.logical = parent.logical.saturating_add(child.logical);
        parent.files = parent.files.saturating_add(child.files);
        parent.dirs = parent.dirs.saturating_add(child.dirs + 1);
        parent.newest = parent.newest.max(child.newest);
        for (total, value) in parent.kinds.iter_mut().zip(child.kinds) {
            *total = total.saturating_add(value);
        }
    }
    let state = if partial.contains("cancelled") {
        "cancelled"
    } else if partial.is_empty() {
        "complete"
    } else {
        "partial"
    };
    let mut largest: Vec<TopFile> = top.into_vec();
    largest.sort();
    let index = json!({
        "version": 1,
        "root_bytes_hex": paths::encode(&root),
        "device": root_meta.dev(),
        "scanned_at": started,
        "state": state,
        "partial_reasons": partial.iter().collect::<Vec<_>>(),
        // [relative_hex, allocated, logical, files, dirs, newest, unreadable, kinds...]
        "folders": folders.iter().map(|f| {
            let mut row = vec![
                json!(paths::encode_bytes(&f.relative)), json!(f.allocated), json!(f.logical),
                json!(f.files), json!(f.dirs), json!(f.newest), json!(f.unreadable),
            ];
            row.extend(f.kinds.iter().map(|k| json!(k)));
            Value::Array(row)
        }).collect::<Vec<_>>(),
        // [relative_hex, allocated, logical, modified, kind]
        "largest": largest.iter().map(|f| json!([
            paths::encode_bytes(&f.relative), f.size.0, f.logical, f.modified, f.kind
        ])).collect::<Vec<_>>(),
    });
    let dir = index_dir()?;
    let meta = json!({
        "index_id": id, "root": root.to_string_lossy(), "root_bytes_hex": paths::encode(&root),
        "scanned_at": started, "finished_at": now(), "state": state,
        "allocated_bytes": folders[0].allocated.to_string(), "files": folders[0].files,
    });
    save(&id, &index, &meta)?;
    prune(&dir);
    let mut listing = list(
        &json!({"index_id": id, "limit": input.get("limit").cloned().unwrap_or(json!(DEFAULT_LIMIT))}),
    )?;
    listing["work_id"] = json!(id);
    Ok(listing)
}

/// Indexes on disk, newest first.
fn recent() -> Result<Value, String> {
    let dir = index_dir()?;
    let mut items: Vec<Value> = fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.path().extension().is_some_and(|x| x == "meta"))
        .filter(|entry| entry.path().with_extension("json").is_file())
        .filter_map(|entry| serde_json::from_slice::<Value>(&fs::read(entry.path()).ok()?).ok())
        .collect();
    items.sort_by_key(|item| std::cmp::Reverse(item["scanned_at"].as_u64().unwrap_or(0)));
    Ok(json!({ "items": items }))
}

// ------------------------------------------------------------------- list

struct Index {
    root: PathBuf,
    device: u64,
    scanned_at: u64,
    state: Value,
    partial_reasons: Value,
    folders: HashMap<Vec<u8>, Vec<Value>>,
    largest: Vec<Value>,
}

/// Number of subfolders previewed inside each folder of a listing.
const PREVIEW_CHILDREN: usize = 8;

impl Index {
    /// Largest direct subfolders of every folder in `parents`, for the map preview.
    fn previews(&self, parents: &HashSet<Vec<u8>>) -> HashMap<Vec<u8>, Vec<(u64, Vec<u8>)>> {
        let mut found: HashMap<Vec<u8>, Vec<(u64, Vec<u8>)>> = HashMap::new();
        for (relative, row) in &self.folders {
            let Some(slash) = relative.iter().rposition(|&b| b == b'/') else {
                if !relative.is_empty() && parents.contains(&Vec::new()) {
                    found
                        .entry(Vec::new())
                        .or_default()
                        .push((row[0].as_u64().unwrap_or(0), relative.clone()));
                }
                continue;
            };
            let parent = &relative[..slash];
            if parents.contains(parent) {
                found
                    .entry(parent.to_vec())
                    .or_default()
                    .push((row[0].as_u64().unwrap_or(0), relative.clone()));
            }
        }
        for children in found.values_mut() {
            children.sort_by_key(|child| std::cmp::Reverse(child.0));
            children.truncate(PREVIEW_CHILDREN);
        }
        found
    }
}

fn load(id: &str) -> Result<Index, String> {
    let bytes = fs::read(index_path(id)?).map_err(|_| "index_not_found")?;
    let mut value: Value = serde_json::from_slice(&bytes).map_err(|_| "index_not_found")?;
    let root = value["root_bytes_hex"]
        .as_str()
        .and_then(paths::decode)
        .ok_or("index_not_found")?;
    let folders = value["folders"]
        .as_array_mut()
        .map(std::mem::take)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|row| {
            let mut row = match row {
                Value::Array(row) => row,
                _ => return None,
            };
            let key = row.first()?.as_str().and_then(hex_bytes)?;
            row.remove(0);
            Some((key, row))
        })
        .collect();
    Ok(Index {
        root,
        device: value["device"].as_u64().unwrap_or(0),
        scanned_at: value["scanned_at"].as_u64().unwrap_or(0),
        state: value["state"].take(),
        partial_reasons: value["partial_reasons"].take(),
        folders,
        largest: value["largest"].as_array().cloned().unwrap_or_default(),
    })
}

fn hex_bytes(hex: &str) -> Option<Vec<u8>> {
    if hex.is_empty() {
        return Some(Vec::new());
    }
    paths::decode(hex).map(|path| path.into_os_string().into_vec())
}

fn relative_of(root: &Path, path: &Path) -> Option<Vec<u8>> {
    path.strip_prefix(root)
        .ok()
        .map(|rel| rel.as_os_str().as_bytes().to_vec())
}

fn kinds_value(row: &[Value]) -> Value {
    let mut kinds = serde_json::Map::new();
    for (offset, name) in KINDS.iter().enumerate() {
        kinds.insert(
            (*name).into(),
            json!(row
                .get(6 + offset)
                .and_then(Value::as_u64)
                .unwrap_or(0)
                .to_string()),
        );
    }
    Value::Object(kinds)
}

/// The kind holding most bytes in a folder row, or "other" when it is empty.
fn dominant_kind(row: &[Value]) -> &'static str {
    (0..KINDS.len())
        .map(|kind| (row.get(6 + kind).and_then(Value::as_u64).unwrap_or(0), kind))
        .filter(|(bytes, _)| *bytes > 0)
        .max()
        .map_or("other", |(_, kind)| KINDS[kind])
}

fn folder_summary(row: &[Value]) -> Value {
    json!({
        "allocated_bytes": row[0].as_u64().unwrap_or(0).to_string(),
        "logical_bytes": row[1].as_u64().unwrap_or(0).to_string(),
        "files": row[2], "directories": row[3], "newest_unix": row[4],
        "unreadable": row[5], "kinds": kinds_value(row),
    })
}

fn name_of(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string_lossy().into_owned())
}

fn list(input: &Value) -> Result<Value, String> {
    let id = input
        .get("index_id")
        .and_then(Value::as_str)
        .ok_or("invalid_parameter")?;
    let index = load(id)?;
    let target = match input.get("path_bytes_hex").and_then(Value::as_str) {
        Some(hex) => paths::decode(hex).ok_or("invalid_parameter")?,
        None => index.root.clone(),
    };
    // Only folders inside the indexed root can be listed; resolving the path
    // first keeps `..` and symlinks from leading outside it.
    let target = fs::canonicalize(&target).map_err(|_| "root_unavailable")?;
    let relative = relative_of(&index.root, &target).ok_or("outside_root")?;
    let summary_row = index.folders.get(&relative);
    let query = input
        .get("query")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_lowercase();
    let show = input.get("show").and_then(Value::as_str).unwrap_or("all");
    let mut entries = Vec::new();
    let mut unreadable = false;
    match fs::read_dir(&target) {
        Ok(items) => {
            for item in items.flatten() {
                let path = item.path();
                let name = item.file_name();
                let display = name.to_string_lossy().into_owned();
                if !query.is_empty() && !display.to_lowercase().contains(&query) {
                    continue;
                }
                let Ok(meta) = fs::symlink_metadata(&path) else {
                    continue;
                };
                let mut row = json!({
                    "name": display,
                    "path": path.to_string_lossy(),
                    "path_bytes_hex": paths::encode(&path),
                    "modified_unix": meta.mtime().max(0),
                    "hidden": name.as_bytes().first() == Some(&b'.'),
                });
                if meta.file_type().is_symlink() {
                    if show == "folders" {
                        continue;
                    }
                    row["type"] = json!("link");
                    row["allocated_bytes"] = json!("0");
                    row["logical_bytes"] = json!("0");
                } else if meta.is_dir() {
                    if show == "files" {
                        continue;
                    }
                    row["type"] = json!("folder");
                    let child = relative_of(&index.root, &path).unwrap_or_default();
                    match index.folders.get(&child) {
                        Some(stats) => {
                            row["allocated_bytes"] =
                                json!(stats[0].as_u64().unwrap_or(0).to_string());
                            row["logical_bytes"] =
                                json!(stats[1].as_u64().unwrap_or(0).to_string());
                            row["files"] = stats[2].clone();
                            row["directories"] = stats[3].clone();
                            row["newest_unix"] = stats[4].clone();
                            row["unreadable"] = stats[5].clone();
                            row["kind"] = json!(dominant_kind(stats));
                        }
                        None => {
                            row["allocated_bytes"] = Value::Null;
                            row["logical_bytes"] = Value::Null;
                            row["not_indexed"] = json!(if meta.dev() != index.device {
                                "other_volume"
                            } else if meta.mtime().max(0) as u64 > index.scanned_at {
                                "new_since_scan"
                            } else {
                                "not_scanned"
                            });
                        }
                    }
                } else if meta.is_file() {
                    if show == "folders" {
                        continue;
                    }
                    row["type"] = json!("file");
                    row["kind"] = json!(KINDS[kind_of(name.as_bytes())]);
                    row["allocated_bytes"] = json!(meta.blocks().saturating_mul(512).to_string());
                    row["logical_bytes"] = json!(meta.len().to_string());
                } else {
                    if show != "all" {
                        continue;
                    }
                    row["type"] = json!("special");
                    row["allocated_bytes"] = json!("0");
                    row["logical_bytes"] = json!("0");
                }
                entries.push(row);
            }
        }
        Err(_) => unreadable = true,
    }
    let size = |row: &Value| {
        row["allocated_bytes"]
            .as_str()
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0)
    };
    let items =
        |row: &Value| row["files"].as_u64().unwrap_or(0) + row["directories"].as_u64().unwrap_or(0);
    match input.get("order").and_then(Value::as_str).unwrap_or("size") {
        "name" => entries.sort_by_key(|row| row["name"].as_str().unwrap_or("").to_lowercase()),
        "date" => {
            entries.sort_by_key(|row| std::cmp::Reverse(row["modified_unix"].as_i64().unwrap_or(0)))
        }
        "items" => entries.sort_by_key(|row| std::cmp::Reverse(items(row))),
        _ => entries.sort_by(|a, b| {
            size(b)
                .cmp(&size(a))
                .then_with(|| a["name"].as_str().cmp(&b["name"].as_str()))
        }),
    }
    let total = entries.len();
    // Attach a preview of the largest subfolders to the largest folders.
    let parents: HashSet<Vec<u8>> = entries
        .iter()
        .filter(|row| row["type"] == "folder" && !row["allocated_bytes"].is_null())
        .take(64)
        .filter_map(|row| {
            let path = paths::decode(row["path_bytes_hex"].as_str()?)?;
            relative_of(&index.root, &path)
        })
        .collect();
    let previews = index.previews(&parents);
    for row in entries.iter_mut() {
        let Some(path) = row["path_bytes_hex"].as_str().and_then(paths::decode) else {
            continue;
        };
        let Some(children) = relative_of(&index.root, &path).and_then(|rel| previews.get(&rel))
        else {
            continue;
        };
        row["children"] = children
            .iter()
            .filter(|(bytes, _)| *bytes > 0)
            .map(|(bytes, rel)| {
                let child = index.root.join(std::ffi::OsStr::from_bytes(rel));
                json!({
                    "name": name_of(&child),
                    "path_bytes_hex": paths::encode(&child),
                    "allocated_bytes": bytes.to_string(),
                    "kind": index.folders.get(rel).map_or("other", |r| dominant_kind(r)),
                })
            })
            .collect();
    }
    let cursor = input.get("cursor").and_then(Value::as_u64).unwrap_or(0) as usize;
    let limit = input
        .get("limit")
        .and_then(Value::as_u64)
        .unwrap_or(DEFAULT_LIMIT as u64)
        .clamp(1, MAX_LIMIT as u64) as usize;
    let page: Vec<Value> = entries.into_iter().skip(cursor).take(limit).collect();
    let next = (cursor + page.len() < total).then_some(cursor + page.len());

    let mut crumbs =
        vec![json!({"name": name_of(&index.root), "path_bytes_hex": paths::encode(&index.root)})];
    let mut walked = index.root.clone();
    for part in Path::new(std::ffi::OsStr::from_bytes(&relative)).components() {
        walked.push(part);
        crumbs.push(json!({"name": name_of(&walked), "path_bytes_hex": paths::encode(&walked)}));
    }
    let prefix = if relative.is_empty() {
        Vec::new()
    } else {
        let mut prefix = relative.clone();
        prefix.push(b'/');
        prefix
    };
    let largest: Vec<Value> = index
        .largest
        .iter()
        .filter_map(|row| {
            let rel = row.get(0)?.as_str().and_then(hex_bytes)?;
            if !rel.starts_with(&prefix) {
                return None;
            }
            let path = index.root.join(std::ffi::OsStr::from_bytes(&rel));
            Some(json!({
                "name": name_of(&path),
                "relative_path": String::from_utf8_lossy(&rel[prefix.len()..]),
                "path": path.to_string_lossy(),
                "path_bytes_hex": paths::encode(&path),
                "allocated_bytes": row.get(1)?.as_u64()?.to_string(),
                "logical_bytes": row.get(2)?.as_u64()?.to_string(),
                "modified_unix": row.get(3)?,
                "kind": KINDS.get(row.get(4)?.as_u64()? as usize).copied().unwrap_or("other"),
            }))
        })
        .take(
            input
                .get("largest")
                .and_then(Value::as_u64)
                .unwrap_or(10)
                .min(100) as usize,
        )
        .collect();
    let root_size = index
        .folders
        .get(&Vec::new())
        .and_then(|row| row[0].as_u64())
        .unwrap_or(0);
    let mut summary = summary_row.map_or(Value::Null, |row| folder_summary(row));
    if !summary.is_null() {
        summary["share_of_root"] = json!(if root_size > 0 {
            summary["allocated_bytes"]
                .as_str()
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(0) as f64
                / root_size as f64
        } else {
            0.0
        });
    }
    Ok(json!({
        "index_id": id,
        "root": index.root.to_string_lossy(),
        "root_bytes_hex": paths::encode(&index.root),
        "path": target.to_string_lossy(),
        "path_bytes_hex": paths::encode(&target),
        "name": name_of(&target),
        "parent_bytes_hex": if relative.is_empty() { Value::Null }
            else { target.parent().map_or(Value::Null, |p| json!(paths::encode(p))) },
        "breadcrumbs": crumbs,
        "scanned_at": index.scanned_at,
        "state": index.state,
        "partial_reasons": index.partial_reasons,
        "summary": summary,
        "unreadable": unreadable,
        "entries": page,
        "total_entries": total,
        "next_cursor": next,
        "largest": largest,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_common_extensions() {
        assert_eq!(KINDS[kind_of(b"IMG_0001.JPG")], "images");
        assert_eq!(KINDS[kind_of(b"movie.mkv")], "video");
        assert_eq!(KINDS[kind_of(b"song.flac")], "audio");
        assert_eq!(KINDS[kind_of(b"report.pdf")], "documents");
        assert_eq!(KINDS[kind_of(b"backup.tar")], "archives");
        assert_eq!(KINDS[kind_of(b"main.rs")], "code");
        assert_eq!(KINDS[kind_of(b".bashrc")], "other");
        assert_eq!(KINDS[kind_of(b"README")], "other");
    }
}
