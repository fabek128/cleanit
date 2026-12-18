//! On-demand filesystem analysis and explicitly confirmed cleanup operations.
//!
//! The public JSON API is intentionally small and versioned by the outer CLI.
//! Destructive operations are always bound to a private, expiring manifest.

use crate::{agent_database, rules};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::{BufWriter, Write};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const MANIFEST_TTL: Duration = Duration::from_secs(6 * 60 * 60);
const MAX_MANIFESTS: usize = 32;
const MAX_ENTRIES: usize = 200_000;
const DEFAULT_PAGE: usize = 100;
const MAX_PAGE: usize = 500;

/// Dispatch a cleaning protocol operation. `None` means it belongs to another module.
pub fn dispatch(op: &str, input: &Value) -> Option<Result<Value, String>> {
    let result = match op {
        "clean.scan" => scan(input),
        "clean.page" => page(input),
        "clean.cancel" => Ok(json!({"cancel_requested": true})),
        "clean.preview" => preview(input),
        "clean.apply" => apply(input),
        "clean.retry" => retry(input),
        _ => return None,
    };
    Some(result)
}

fn error(code: &str) -> String {
    code.into()
}
fn path_from_hex(value: &Value) -> Result<PathBuf, String> {
    value
        .as_str()
        .and_then(crate::paths::decode)
        .ok_or_else(|| error("invalid_manifest"))
}
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
fn text<'a>(v: &'a Value, key: &str) -> Result<&'a str, String> {
    v.get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| error("invalid_parameter"))
}
fn state_dir() -> Result<PathBuf, String> {
    let base = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")))
        .ok_or_else(|| error("state_unavailable"))?;
    let app = base.join("cleanit");
    fs::create_dir_all(&app).map_err(|_| error("state_unavailable"))?;
    let meta = fs::symlink_metadata(&app).map_err(|_| error("state_unavailable"))?;
    if !meta.is_dir() || meta.uid() != unsafe { libc::geteuid() } || meta.mode() & 0o022 != 0 {
        return Err(error("state_unavailable"));
    }
    let path = app.join("manifests");
    ensure_private_dir(&path).map_err(|_| error("state_unavailable"))?;
    Ok(path)
}
fn ensure_private_dir(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    match fs::DirBuilder::new().mode(0o700).create(path) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(_) => return Err(error("trash_unavailable")),
    }
    let meta = fs::symlink_metadata(path).map_err(|_| error("trash_unavailable"))?;
    if !meta.is_dir()
        || meta.file_type().is_symlink()
        || meta.uid() != unsafe { libc::geteuid() }
        || meta.permissions().mode() & 0o077 != 0
    {
        return Err(error("trash_unavailable"));
    }
    Ok(())
}
fn manifest_path(id: &str) -> Result<PathBuf, String> {
    if id.len() != 32 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(error("invalid_manifest"));
    }
    Ok(state_dir()?.join(format!("{id}.json")))
}
pub(crate) fn random_id() -> String {
    let mut b = [0u8; 16];
    if File::open("/dev/urandom")
        .and_then(|mut f| std::io::Read::read_exact(&mut f, &mut b))
        .is_err()
    {
        let n = now() ^ (std::process::id() as u64);
        b[..8].copy_from_slice(&n.to_le_bytes());
        b[8..].copy_from_slice(&n.rotate_left(23).to_le_bytes());
    }
    b.iter().map(|x| format!("{x:02x}")).collect()
}
fn save_manifest(m: &Value) -> Result<(), String> {
    let id = text(m, "id")?;
    let path = manifest_path(id)?;
    let tmp = path.with_extension(format!("{}.tmp", random_id()));
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&tmp)
        .map_err(|_| error("state_unavailable"))?;
    f.write_all(m.to_string().as_bytes())
        .and_then(|_| f.sync_all())
        .map_err(|_| error("state_unavailable"))?;
    fs::rename(&tmp, &path).map_err(|_| error("state_unavailable"))?;
    Ok(())
}
fn load_manifest(id: &str) -> Result<Value, String> {
    let path = manifest_path(id)?;
    let data = fs::read(&path).map_err(|_| error("manifest_expired"))?;
    let m: Value = serde_json::from_slice(&data).map_err(|_| error("invalid_manifest"))?;
    if now().saturating_sub(m["created"].as_u64().unwrap_or(0)) > MANIFEST_TTL.as_secs() {
        remove_manifest(&path);
        return Err(error("manifest_expired"));
    }
    Ok(m)
}
fn receipt_path(id: &str) -> Result<PathBuf, String> {
    Ok(manifest_path(id)?.with_extension("receipts"))
}

fn remove_manifest(path: &Path) {
    let _ = fs::remove_file(path);
    let _ = fs::remove_file(path.with_extension("receipts"));
}

fn load_receipts(manifest: &Value) -> Result<Vec<Value>, String> {
    use std::io::{BufRead, BufReader};

    let mut results = manifest["results"].as_array().cloned().unwrap_or_default();
    let path = receipt_path(text(manifest, "id")?)?;
    let file = match OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
    {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(results),
        Err(_) => return Err(error("receipt_failed")),
    };
    for line in BufReader::new(file).lines() {
        let line = line.map_err(|_| error("receipt_failed"))?;
        if let Ok(record) = serde_json::from_str(&line) {
            results.push(record);
        }
    }
    Ok(results)
}

fn prune_manifests(dir: &Path) {
    let mut files: Vec<_> = fs::read_dir(dir)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            if p.extension().and_then(|ext| ext.to_str()) != Some("json") {
                return None;
            }
            let m = e.metadata().ok()?;
            Some((p, m.modified().ok()?))
        })
        .collect();
    files.sort_by_key(|x| x.1);
    let cutoff = SystemTime::now()
        .checked_sub(MANIFEST_TTL)
        .unwrap_or(UNIX_EPOCH);
    while files.len() > MAX_MANIFESTS {
        let (p, _) = files.remove(0);
        remove_manifest(&p);
    }
    for (p, t) in files {
        if t < cutoff {
            remove_manifest(&p);
        }
    }
}

#[derive(Debug)]
struct ScanEntry {
    sequence: usize,
    path: Vec<u8>,
    relative_path: String,
    logical: u64,
    allocated: u64,
    modified: u64,
    mtime_nsec: i64,
    ctime: i64,
    ctime_nsec: i64,
    device: u64,
    inode: u64,
    links: u64,
    mode: u32,
    uid: u32,
    database_stamp: Option<Value>,
}

impl ScanEntry {
    fn value(&self, id: &str) -> Value {
        let mut entry = json!({"id":format!("{id}:{}",self.sequence),"path":String::from_utf8_lossy(&self.path),"path_bytes_hex":crate::paths::encode_bytes(&self.path),"relative_path":self.relative_path,"kind":"file","logical_bytes":self.logical.to_string(),"allocated_bytes":self.allocated.to_string(),"modified_unix":self.modified,"mtime_nsec":self.mtime_nsec,"ctime":self.ctime,"ctime_nsec":self.ctime_nsec,"device":self.device,"inode":self.inode,"links":self.links,"mode":self.mode,"uid":self.uid});
        if let Some(stamp) = &self.database_stamp {
            entry["kind"] = json!("agent-database");
            entry["database_stamp"] = stamp.clone();
        }
        entry
    }
}

fn write_scan_manifest(
    id: &str,
    created: u64,
    root: &Path,
    category: &str,
    entries: &[ScanEntry],
) -> Result<(), String> {
    let path = manifest_path(id)?;
    let tmp = path.with_extension(format!("{}.tmp", random_id()));
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&tmp)
        .map_err(|_| error("state_unavailable"))?;
    let mut out = BufWriter::with_capacity(64 * 1024, file);
    write!(out,"{{\"id\":{},\"created\":{},\"root\":{},\"root_bytes_hex\":{},\"category\":{},\"entries\":[",
        serde_json::to_string(id).map_err(|_|error("state_unavailable"))?,created,
        serde_json::to_string(&root.to_string_lossy()).map_err(|_|error("state_unavailable"))?,
        serde_json::to_string(&crate::paths::encode(root)).map_err(|_|error("state_unavailable"))?,
        serde_json::to_string(category).map_err(|_|error("state_unavailable"))?).map_err(|_|error("state_unavailable"))?;
    for (index, entry) in entries.iter().enumerate() {
        if index > 0 {
            out.write_all(b",")
                .map_err(|_| error("state_unavailable"))?;
        }
        serde_json::to_writer(&mut out, &entry.value(id))
            .map_err(|_| error("state_unavailable"))?;
    }
    out.write_all(b"],\"revision\":1,\"results\":[]}")
        .map_err(|_| error("state_unavailable"))?;
    out.flush().map_err(|_| error("state_unavailable"))?;
    out.get_ref()
        .sync_all()
        .map_err(|_| error("state_unavailable"))?;
    drop(out);
    fs::rename(&tmp, &path).map_err(|_| error("state_unavailable"))?;
    Ok(())
}

fn scan(input: &Value) -> Result<Value, String> {
    scan_with_retention(input, true, false, None)
}

pub(crate) fn prune_group_history() -> Result<(), String> {
    prune_manifests(&state_dir()?);
    Ok(())
}

pub(crate) fn scan_group(input: &Value) -> Result<Value, String> {
    scan_with_retention(input, false, false, None)
}

pub(crate) fn scan_log_group(input: &Value, files: &[Value]) -> Result<Value, String> {
    scan_with_retention(input, false, false, Some(files))
}

fn scan_with_retention(
    input: &Value,
    prune_history: bool,
    folder_rule: bool,
    log_files: Option<&[Value]>,
) -> Result<Value, String> {
    let category = input
        .get("category")
        .and_then(Value::as_str)
        .unwrap_or("personal");
    if (category == "folder-rule" && !folder_rule)
        || (category == "llm-history" && log_files.is_none())
    {
        return Err(error("root_not_allowed"));
    }
    let requested = if input.get("root_bytes_hex").is_some() {
        path_from_hex(&input["root_bytes_hex"])?
    } else {
        PathBuf::from(text(input, "root")?)
    };
    if !requested.is_absolute() {
        return Err(error("invalid_parameter"));
    }
    let allow_external =
        folder_rule || (category == "analysis" && input["include_external"] == true);
    if !allow_external && crate::inventory::is_external_path(&requested) {
        return Err(error("external_volume_excluded"));
    }
    let root = fs::canonicalize(&requested).map_err(|_| error("root_unavailable"))?;
    if !allow_external && root != requested && crate::inventory::is_external_path(&root) {
        return Err(error("external_volume_excluded"));
    }
    if !rules::allows_root(category, &root) {
        return Err(error("root_not_allowed"));
    }
    let root_meta = fs::metadata(&root).map_err(|_| error("root_unavailable"))?;
    if !root_meta.is_dir() {
        return Err(error("root_not_directory"));
    }
    let uid = unsafe { libc::geteuid() };
    if matches!(category, "personal" | "development" | "agent-history") && root_meta.uid() != uid {
        return Err(error("root_not_owned"));
    }
    let history = (category == "agent-history")
        .then(|| rules::history(&root).ok_or("root_not_allowed"))
        .transpose()?;
    let page_size = input
        .get("page_size")
        .and_then(Value::as_u64)
        .unwrap_or(DEFAULT_PAGE as u64)
        .clamp(1, MAX_PAGE as u64) as usize;
    let id = random_id();
    let summary_only = input.get("summary_only").and_then(Value::as_bool) == Some(true);
    let created = now();
    let mut stack = vec![root.clone()];
    let mut entries: Vec<ScanEntry> = Vec::new();
    let mut dirs = 0u64;
    let mut files = 0u64;
    let mut visited = 0u64;
    let mut logical = 0u64;
    let mut allocated = 0u64;
    let mut allocated_inodes = HashSet::new();
    let mut partial: HashSet<&str> = HashSet::new();
    while let Some(dir) = stack.pop() {
        if crate::work::cancelled() {
            partial.insert("cancelled");
            break;
        }
        let paths: Box<dyn Iterator<Item = std::io::Result<PathBuf>>> = match log_files {
            Some(files) => Box::new(
                files
                    .iter()
                    .filter_map(Value::as_str)
                    .map(|path| Ok(PathBuf::from(path))),
            ),
            None => match fs::read_dir(&dir) {
                Ok(entries) => Box::new(entries.map(|entry| entry.map(|item| item.path()))),
                Err(e) => {
                    partial.insert(if e.kind() == std::io::ErrorKind::PermissionDenied {
                        "permission_denied"
                    } else {
                        "unreadable"
                    });
                    continue;
                }
            },
        };
        for item in paths {
            visited = visited.saturating_add(1);
            if files as usize >= MAX_ENTRIES {
                partial.insert("entry_limit");
                break;
            }
            if visited.is_multiple_of(256) {
                crate::work::progress(
                    json!({"work_id":id,"visited":visited,"files":files,"directories":dirs,"logical_bytes":logical.to_string()}),
                );
                if crate::work::cancelled() {
                    partial.insert("cancelled");
                    break;
                }
            }
            let path = match item {
                Ok(i) => i,
                Err(_) => {
                    partial.insert("unreadable");
                    continue;
                }
            };
            let meta = match fs::symlink_metadata(&path) {
                Ok(m) => m,
                Err(_) => {
                    partial.insert("vanished");
                    continue;
                }
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            let relative = path
                .strip_prefix(&root)
                .map_err(|_| error("outside_root"))?;
            let database = history.and_then(|agent| agent.database(&path, relative));
            if let Some(agent) = history {
                if database.is_none() && !agent.allows_path(relative, meta.is_dir()) {
                    continue;
                }
            }
            if meta.is_dir() {
                if log_files.is_some() {
                    partial.insert("changed");
                    continue;
                }
                if category == "temporary" && !crate::agents::temporary_file_allowed(&root, &path) {
                    continue;
                }
                if matches!(
                    category,
                    "personal" | "development" | "temporary" | "cache" | "agent-history"
                ) && meta.uid() != uid
                {
                    partial.insert("other_owner");
                    continue;
                }
                // Do not enter another mount, even when its path is inside the selected root.
                if meta.dev() != root_meta.dev() {
                    partial.insert("mount_boundary");
                    continue;
                }
                dirs += 1;
                stack.push(path);
                continue;
            }
            if !meta.is_file() {
                continue;
            }
            if !rules::allows_file(category, &root, &path, &meta) {
                if log_files.is_some() {
                    partial.insert("server_log_not_cleanable");
                }
                continue;
            }
            if matches!(
                category,
                "personal"
                    | "development"
                    | "temporary"
                    | "cache"
                    | "folder-rule"
                    | "agent-history"
            ) && meta.uid() != uid
            {
                partial.insert("other_owner");
                continue;
            }
            let database_stamp = match database {
                Some(database) => match agent_database::inspect(&path, database) {
                    Ok(Some(stamp)) => Some(stamp),
                    Ok(None) => continue,
                    Err(reason) => {
                        partial.insert(reason);
                        continue;
                    }
                },
                None => None,
            };
            files += 1;
            let bytes = if database_stamp.is_some() {
                0
            } else {
                meta.len()
            };
            logical = logical.saturating_add(bytes);
            let blocks = if database_stamp.is_some() {
                0
            } else {
                meta.blocks().saturating_mul(512)
            };
            if allocated_inodes.insert((meta.dev(), meta.ino())) {
                allocated = allocated.saturating_add(blocks);
            }
            let modified = meta.mtime().max(0) as u64;
            if !summary_only {
                entries.push(ScanEntry {
                    sequence: entries.len(),
                    path: path.as_os_str().as_bytes().to_vec(),
                    relative_path: relative.to_string_lossy().into_owned(),
                    logical: bytes,
                    allocated: blocks,
                    modified,
                    mtime_nsec: meta.mtime_nsec(),
                    ctime: meta.ctime(),
                    ctime_nsec: meta.ctime_nsec(),
                    device: meta.dev(),
                    inode: meta.ino(),
                    links: meta.nlink(),
                    mode: meta.mode(),
                    uid: meta.uid(),
                    database_stamp,
                });
            }
        }
    }
    entries.sort_by_key(|entry| std::cmp::Reverse(entry.logical));
    let first: Vec<_> = entries
        .iter()
        .take(page_size)
        .map(|entry| entry.value(&id))
        .collect();
    if !summary_only {
        let dir = state_dir()?;
        if prune_history {
            prune_manifests(&dir);
        }
        write_scan_manifest(&id, created, &root, category, &entries)?;
    }
    let complete = partial.is_empty();
    let state = if partial.contains("cancelled") {
        "cancelled"
    } else if complete {
        "complete"
    } else {
        "partial"
    };
    Ok(
        json!({"work_id":id,"manifest_id":id,"state":state,"totals":{"files":files,"directories":dirs,"logical_bytes":logical.to_string(),"allocated_bytes":allocated.to_string(),"known":complete},"entries":first,"next_cursor":if first.len()<files as usize {json!(page_size)}else{Value::Null},"partial_reasons":partial.into_iter().collect::<Vec<_>>()}),
    )
}

fn recognized_temporary_root(root: &Path) -> Result<PathBuf, String> {
    let selected = fs::canonicalize(root).map_err(|_| error("root_unavailable"))?;
    if !crate::rules::allows_root("temporary", &selected) {
        return Err(error("temporary_root_not_allowed"));
    }
    Ok(selected)
}

pub(crate) fn rule_folder_identity(path: &Path) -> Result<Value, String> {
    if !path.is_absolute() {
        return Err(error("invalid_parameter"));
    }
    let directory = path.canonicalize().map_err(|_| error("root_unavailable"))?;
    let metadata = fs::metadata(&directory).map_err(|_| error("root_unavailable"))?;
    if !metadata.is_dir() {
        return Err(error("root_not_directory"));
    }
    Ok(json!({"path":directory,"device":metadata.dev(),"inode":metadata.ino()}))
}

/// Simulate an automatic cleanup rule without moving any files.
pub(crate) fn simulate_cleanup_rule(
    root: &Path,
    category: &str,
    min_age_seconds: u64,
    exclusions: &[String],
) -> Result<Value, String> {
    let identity = match category {
        "temporary" => None,
        "folder" => Some(rule_folder_identity(root)?),
        _ => return Err(error("automatic_category_forbidden")),
    };
    let mut result = if let Some(identity) = &identity {
        let folder = identity["path"].as_str().ok_or("root_unavailable")?;
        scan_with_retention(
            &json!({"root":folder,"category":"folder-rule","page_size":MAX_PAGE}),
            true,
            true,
            None,
        )?
    } else {
        let root = recognized_temporary_root(root)?;
        scan(&json!({"root":root,"category":"temporary","page_size":MAX_PAGE}))?
    };
    if let Some(identity) = identity {
        if rule_folder_identity(root)? != identity {
            return Err(error("scheduled_folder_changed"));
        }
        result["folder_identity"] = identity;
    }
    let id = result["manifest_id"]
        .as_str()
        .ok_or_else(|| error("invalid_manifest"))?
        .to_string();
    let manifest = load_manifest(&id)?;
    if exclusions.iter().any(|s| {
        s.is_empty() || s.starts_with('/') || s.split('/').any(|p| p == ".." || p.is_empty())
    }) {
        return Err(error("invalid_exclusions"));
    }
    let snapshot = now();
    let entries: Vec<&Value> = manifest["entries"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|entry| {
            let relative = entry["relative_path"].as_str().unwrap_or("");
            let excluded = exclusions.iter().any(|rule| {
                relative == rule
                    || relative
                        .strip_prefix(rule)
                        .is_some_and(|suffix| suffix.starts_with('/'))
            });
            !excluded
                && snapshot.saturating_sub(entry["modified_unix"].as_u64().unwrap_or(snapshot))
                    >= min_age_seconds
        })
        .collect();
    let ids: Vec<_> = entries.iter().map(|entry| &entry["id"]).collect();
    result["candidates"] = json!(ids);
    result["candidate_count"] = json!(ids.len());
    result["estimated_bytes"] = json!(estimated_bytes(entries.iter().copied()).to_string());
    result["min_age_seconds"] = json!(min_age_seconds);
    result["sample"] = json!(entries
        .iter()
        .take(10)
        .map(|entry| json!({
            "relative_path": entry["relative_path"], "logical_bytes": entry["logical_bytes"],
            "modified_unix": entry["modified_unix"]
        }))
        .collect::<Vec<_>>());
    result["entries"] = json!(entries.iter().take(MAX_PAGE).collect::<Vec<_>>());
    Ok(result)
}

/// Re-evaluate eligibility immediately before moving files to Trash.
pub(crate) fn run_cleanup_rule(
    root: &Path,
    category: &str,
    min_age_seconds: u64,
    exclusions: &[String],
    approved_identity: &Value,
) -> Result<Value, String> {
    if category == "folder" && &rule_folder_identity(root)? != approved_identity {
        return Err(error("scheduled_folder_changed"));
    }
    let simulation = simulate_cleanup_rule(root, category, min_age_seconds, exclusions)?;
    if category == "folder" && &simulation["folder_identity"] != approved_identity {
        return Err(error("scheduled_folder_changed"));
    }
    let ids = simulation["candidates"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    if ids.is_empty() {
        return Ok(json!({"state":"complete","trashed":0,"omitted":0}));
    }
    let manifest_id = simulation["manifest_id"]
        .as_str()
        .ok_or_else(|| error("invalid_manifest"))?;
    let preview = preview(&json!({"manifest_id":manifest_id,"selected_ids":ids}))?;
    apply(
        &json!({"manifest_id":manifest_id,"revision":preview["revision"],"selected_ids":ids,"destination":"trash","confirmation_token":preview["confirmation_token"],"confirmed":true}),
    )
}

/// Scheduled scans retain only aggregate totals and a small sample, never a path manifest.
pub(crate) fn scheduled_scan_summary(root: &Path) -> Result<Value, String> {
    let result = scan(&json!({"root":root,"summary_only":true,"page_size":20}))?;
    Ok(
        json!({"state":result["state"],"totals":result["totals"],"partial_reasons":result["partial_reasons"]}),
    )
}
#[derive(serde::Deserialize)]
struct PageEntry {
    #[serde(default)]
    id: String,
    #[serde(default)]
    path: String,
    #[serde(default)]
    path_bytes_hex: String,
    #[serde(default)]
    relative_path: String,
    #[serde(default)]
    kind: String,
    #[serde(default)]
    logical_bytes: String,
    #[serde(default)]
    allocated_bytes: String,
    #[serde(default)]
    modified_unix: u64,
    #[serde(default)]
    device: u64,
    #[serde(default)]
    inode: u64,
    #[serde(default)]
    links: u64,
    #[serde(default)]
    mode: u32,
    #[serde(default)]
    uid: u32,
}

impl PageEntry {
    fn value(self) -> Value {
        json!({"id":self.id,"path":self.path,"path_bytes_hex":self.path_bytes_hex,"relative_path":self.relative_path,"kind":self.kind,"logical_bytes":self.logical_bytes,"allocated_bytes":self.allocated_bytes,"modified_unix":self.modified_unix,"device":self.device,"inode":self.inode,"links":self.links,"mode":self.mode,"uid":self.uid})
    }
    fn size(&self) -> u64 {
        self.logical_bytes.parse().unwrap_or(0)
    }
}

struct PageSpec {
    cursor: usize,
    size: usize,
    query: String,
    min_bytes: u64,
    older_cutoff: Option<u64>,
    extension: Option<String>,
    order: String,
}

struct PageCollector<'a> {
    spec: &'a PageSpec,
    total: usize,
    rows: Vec<PageEntry>,
}

impl PageCollector<'_> {
    fn accepts(&self, row: &PageEntry) -> bool {
        let path = &row.relative_path;
        let ext = Path::new(path)
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_lowercase();
        (self.spec.query.is_empty() || path.to_lowercase().contains(&self.spec.query))
            && row.size() >= self.spec.min_bytes
            && self
                .spec
                .older_cutoff
                .is_none_or(|cutoff| row.modified_unix <= cutoff)
            && self
                .spec
                .extension
                .as_ref()
                .is_none_or(|wanted| &ext == wanted)
    }
}

struct EntriesSeed<'c, 's>(&'c mut PageCollector<'s>);
impl<'de, 'c, 's> serde::de::DeserializeSeed<'de> for EntriesSeed<'c, 's> {
    type Value = ();
    fn deserialize<D: serde::Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        struct EntriesVisitor<'c, 's>(&'c mut PageCollector<'s>);
        impl<'de> serde::de::Visitor<'de> for EntriesVisitor<'_, '_> {
            type Value = ();
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("manifest entry array")
            }
            fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
                while let Some(row) = seq.next_element::<PageEntry>()? {
                    if self.0.accepts(&row) {
                        let position = self.0.total;
                        self.0.total += 1;
                        if self.0.spec.order == "size" {
                            let end = self.0.spec.cursor.saturating_add(self.0.spec.size);
                            if position >= self.0.spec.cursor && position < end {
                                self.0.rows.push(row);
                            }
                        } else {
                            self.0.rows.push(row);
                        }
                    }
                }
                Ok(())
            }
        }
        deserializer.deserialize_seq(EntriesVisitor(self.0))
    }
}

fn page(input: &Value) -> Result<Value, String> {
    let id = text(input, "manifest_id")?;
    let cursor = input.get("cursor").and_then(Value::as_u64).unwrap_or(0) as usize;
    let size = input
        .get("page_size")
        .and_then(Value::as_u64)
        .unwrap_or(DEFAULT_PAGE as u64)
        .clamp(1, MAX_PAGE as u64) as usize;
    let query = input
        .get("query")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_lowercase();
    let min_bytes = input
        .get("min_bytes")
        .and_then(|v| v.as_u64().or_else(|| v.as_str()?.parse().ok()))
        .unwrap_or(0);
    let older_cutoff = input
        .get("older_than_days")
        .and_then(Value::as_u64)
        .map(|days| now().saturating_sub(days.saturating_mul(86_400)));
    let extension = input
        .get("type")
        .and_then(Value::as_str)
        .map(|s| s.trim_start_matches('.').to_lowercase());
    let order = input
        .get("order")
        .and_then(Value::as_str)
        .unwrap_or("size")
        .to_owned();
    if !matches!(order.as_str(), "size" | "date" | "name") {
        return Err(error("invalid_order"));
    }
    let path = manifest_path(id)?;
    let file = File::open(&path).map_err(|_| error("manifest_expired"))?;
    let spec = PageSpec {
        cursor,
        size,
        query,
        min_bytes,
        older_cutoff,
        extension,
        order,
    };
    let mut collector = PageCollector {
        spec: &spec,
        total: 0,
        rows: Vec::new(),
    };
    let mut created = None;
    let mut revision = None;
    {
        use serde::de::{MapAccess, Visitor};
        struct ManifestSeed<'c, 's> {
            collector: &'c mut PageCollector<'s>,
            created: &'c mut Option<u64>,
            revision: &'c mut Option<u64>,
        }
        impl<'de, 'c, 's> serde::de::DeserializeSeed<'de> for ManifestSeed<'c, 's> {
            type Value = ();
            fn deserialize<D: serde::Deserializer<'de>>(self, d: D) -> Result<(), D::Error> {
                struct ManifestVisitor<'c, 's>(ManifestSeed<'c, 's>);
                impl<'de> Visitor<'de> for ManifestVisitor<'_, '_> {
                    type Value = ();
                    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                        f.write_str("manifest object")
                    }
                    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
                        while let Some(key) = map.next_key::<String>()? {
                            match key.as_str() {
                                "entries" => {
                                    map.next_value_seed(EntriesSeed(&mut *self.0.collector))?
                                }
                                "created" => *self.0.created = Some(map.next_value()?),
                                "revision" => *self.0.revision = Some(map.next_value()?),
                                _ => {
                                    let _: serde::de::IgnoredAny = map.next_value()?;
                                }
                            }
                        }
                        Ok(())
                    }
                }
                d.deserialize_map(ManifestVisitor(self))
            }
        }
        let mut deserializer = serde_json::Deserializer::from_reader(file);
        serde::de::DeserializeSeed::deserialize(
            ManifestSeed {
                collector: &mut collector,
                created: &mut created,
                revision: &mut revision,
            },
            &mut deserializer,
        )
        .map_err(|_| error("invalid_manifest"))?;
    }
    let created = created.ok_or_else(|| error("invalid_manifest"))?;
    if now().saturating_sub(created) > MANIFEST_TTL.as_secs() {
        remove_manifest(&path);
        return Err(error("manifest_expired"));
    }
    if spec.order != "size" {
        collector.rows.sort_by(|a, b| match spec.order.as_str() {
            "date" => b.modified_unix.cmp(&a.modified_unix),
            "name" => a.relative_path.cmp(&b.relative_path),
            _ => b.size().cmp(&a.size()),
        });
        if cursor > collector.rows.len() {
            return Err(error("invalid_cursor"));
        }
        collector.rows = collector.rows.into_iter().skip(cursor).take(size).collect();
    }
    if cursor > collector.total {
        return Err(error("invalid_cursor"));
    }
    let rows = std::mem::take(&mut collector.rows)
        .into_iter()
        .map(PageEntry::value)
        .collect::<Vec<_>>();
    let end = cursor.saturating_add(rows.len());
    Ok(
        json!({"manifest_id":id,"entries":rows,"next_cursor":if end<collector.total{json!(end)}else{Value::Null},"revision":revision.ok_or_else(||error("invalid_manifest"))?,"total":collector.total}),
    )
}
pub(crate) fn group_entry_ids(id: &str) -> Result<Vec<Value>, String> {
    let manifest = load_manifest(id)?;
    if !matches!(
        manifest["category"].as_str(),
        Some("cache" | "temporary" | "personal" | "agent-history" | "llm-history")
    ) {
        return Err(error("category_not_cleanable"));
    }
    Ok(manifest["entries"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|entry| entry["id"].clone())
        .collect())
}

pub(crate) fn group_selection(id: &str, revision: u64) -> Result<Vec<Value>, String> {
    let manifest = load_manifest(id)?;
    if !matches!(
        manifest["category"].as_str(),
        Some("cache" | "temporary" | "personal" | "agent-history" | "llm-history")
    ) {
        return Err(error("category_not_cleanable"));
    }
    if manifest["revision"].as_u64() != Some(revision) {
        return Err(error("stale_revision"));
    }
    manifest["selection"]
        .as_array()
        .cloned()
        .ok_or_else(|| error("selection_changed"))
}

fn selected(m: &Value, ids: &[Value]) -> Result<Vec<Value>, String> {
    let all = m["entries"]
        .as_array()
        .ok_or_else(|| error("invalid_manifest"))?;
    let wanted: HashSet<&str> = ids.iter().filter_map(Value::as_str).collect();
    if wanted.len() != ids.len() {
        return Err(error("invalid_selection"));
    }
    let found: Vec<_> = all
        .iter()
        .filter(|e| wanted.contains(e["id"].as_str().unwrap_or("")))
        .cloned()
        .collect();
    if found.len() != wanted.len() {
        return Err(error("selection_changed"));
    }
    Ok(found)
}
fn estimated_bytes<'a>(entries: impl Iterator<Item = &'a Value>) -> u64 {
    use std::collections::HashMap;
    let mut allocations = HashMap::new();
    for entry in entries {
        let device = entry["device"].as_u64().unwrap_or(0);
        let inode = entry["inode"].as_u64().unwrap_or(0);
        let size = entry["allocated_bytes"]
            .as_str()
            .and_then(|value| value.parse().ok())
            .unwrap_or(0);
        let links = entry["links"].as_u64().unwrap_or(1);
        let selected = allocations
            .entry((device, inode))
            .or_insert((0u64, links, size));
        selected.0 = selected.0.saturating_add(1);
    }
    allocations
        .into_values()
        .filter(|(selected, links, _)| selected >= links)
        .fold(0u64, |sum, (_, _, bytes)| sum.saturating_add(bytes))
}

fn history_database(
    category: &str,
    root: &Path,
    path: &Path,
) -> Result<Option<crate::agents::Database>, String> {
    if category != "agent-history" {
        return Ok(None);
    }
    let agent = rules::history(root).ok_or("root_not_allowed")?;
    let relative = path.strip_prefix(root).map_err(|_| error("outside_root"))?;
    let database = agent.database(path, relative);
    if database.is_none() && !agent.allows_path(relative, false) {
        return Err(error("selection_not_allowed"));
    }
    Ok(database)
}

fn preview(input: &Value) -> Result<Value, String> {
    let id = text(input, "manifest_id")?;
    let mut m = load_manifest(id)?;
    let category = m["category"]
        .as_str()
        .ok_or_else(|| error("invalid_manifest"))?;
    if category == "analysis" {
        return Err(error("category_not_cleanable"));
    }
    let root = path_from_hex(&m["root_bytes_hex"])?;
    if !crate::rules::allows_root(category, &root) {
        return Err(error("root_not_allowed"));
    }
    let ids = input
        .get("selected_ids")
        .and_then(Value::as_array)
        .ok_or_else(|| error("invalid_selection"))?;
    let chosen = selected(&m, ids)?;
    let requested_destination = input
        .get("destination")
        .and_then(Value::as_str)
        .unwrap_or("trash");
    if requested_destination == "permanent" && category == "personal" {
        return Err(error("personal_must_use_trash"));
    }
    let allow_permanent = category != "personal";
    let destinations = crate::trash::Destinations::current();
    let mut available_count = 0;
    let mut permanent_count = 0;
    for entry in &chosen {
        let path = path_from_hex(&entry["path_bytes_hex"])?;
        let metadata = fs::symlink_metadata(&path).map_err(|_| error("changed"))?;
        if !metadata.is_file()
            || metadata.file_type().is_symlink()
            || !crate::rules::allows_file(category, &root, &path, &metadata)
            || metadata.uid() != unsafe { libc::geteuid() }
        {
            return Err(error("selection_not_allowed"));
        }
        if requested_destination == "permanent" {
            // Permanent delete does not require a Trash destination on the same volume.
            available_count += 1;
        } else if history_database(category, &root, &path)?.is_some() {
            if agent_database::stamp(&path)? != entry["database_stamp"] {
                return Err(error("changed"));
            }
            permanent_count += 1;
            available_count += 1;
        } else if entry["device"]
            .as_u64()
            .and_then(|device| destinations.for_file(&path, device))
            .is_some()
        {
            available_count += 1;
        }
    }
    let bytes = estimated_bytes(chosen.iter());
    let unavailable_count = chosen.len().saturating_sub(available_count);
    let rev = m["revision"].as_u64().unwrap_or(1) + 1;
    m["revision"] = json!(rev);
    m["selection"] = json!(ids);
    m["previewed"] = json!(now());
    let destination = if requested_destination == "permanent" {
        // Explicit permanent delete: only allowed for non-personal categories (checked above).
        "permanent"
    } else if permanent_count > 0 {
        // Agent/database history is always deleted outright, never moved to Trash.
        "agent-history"
    } else {
        "trash"
    };
    m["destination"] = json!(destination);
    save_manifest(&m)?;
    Ok(
        json!({"manifest_id":id,"revision":rev,"selected_ids":ids,"items":chosen.len(),"available_count":available_count,"unavailable_count":unavailable_count,"permanent_count":permanent_count,"estimate_bytes":bytes.to_string(),"destination":destination,"permanent_allowed":allow_permanent,"confirmation_token":format!("{id}:{rev}:{destination}")}),
    )
}

/// Delete a file permanently without using Trash. Same identity and ownership
/// checks as `trash_file`, but the entry is removed outright instead of moved.
fn delete_file(
    path: &Path,
    root: &Path,
    entry: &Value,
    category: &str,
) -> Result<(), String> {
    let canonical = fs::canonicalize(path).map_err(|_| error("changed"))?;
    if !canonical.starts_with(root) {
        return Err(error("outside_root"));
    }
    let meta = fs::symlink_metadata(path).map_err(|_| error("changed"))?;
    if !meta.is_file()
        || meta.file_type().is_symlink()
        || meta.uid() != unsafe { libc::geteuid() }
        || meta.dev() != entry["device"].as_u64().unwrap_or(0)
        || meta.ino() != entry["inode"].as_u64().unwrap_or(0)
        || Some(meta.mtime().max(0) as u64) != entry["modified_unix"].as_u64()
        || Some(meta.mtime_nsec()) != entry["mtime_nsec"].as_i64()
        || Some(meta.ctime()) != entry["ctime"].as_i64()
        || Some(meta.ctime_nsec()) != entry["ctime_nsec"].as_i64()
        || Some(meta.nlink()) != entry["links"].as_u64()
        || meta.len()
            != entry["logical_bytes"]
                .as_str()
                .and_then(|s| s.parse().ok())
                .unwrap_or(u64::MAX)
    {
        return Err(error("changed"));
    }
    if !crate::rules::allows_root(category, root)
        || !crate::rules::allows_file(category, root, path, &meta)
    {
        return Err(error("selection_not_allowed"));
    }
    // Refuse directory trees that cross mount boundaries.
    if meta.is_dir() {
        let mounted_paths = crate::inventory::mount_points();
        if mounted_paths.iter().any(|mounted| mounted.starts_with(path)) {
            return Err(error("mount_boundary"));
        }
    }
    if meta.is_dir() {
        fs::remove_dir_all(path).map_err(|_| error("delete_failed"))?;
    } else {
        fs::remove_file(path).map_err(|_| error("delete_failed"))?;
    }
    Ok(())
}
fn trash_file(
    path: &Path,
    root: &Path,
    entry: &Value,
    category: &str,
    destination: crate::trash::Destination,
) -> Result<(), String> {
    let canonical = fs::canonicalize(path).map_err(|_| error("changed"))?;
    if !canonical.starts_with(root) {
        return Err(error("outside_root"));
    }
    let meta = fs::symlink_metadata(path).map_err(|_| error("changed"))?;
    if !meta.is_file()
        || meta.file_type().is_symlink()
        || meta.uid() != unsafe { libc::geteuid() }
        || meta.dev() != entry["device"].as_u64().unwrap_or(0)
        || meta.ino() != entry["inode"].as_u64().unwrap_or(0)
        || Some(meta.mtime().max(0) as u64) != entry["modified_unix"].as_u64()
        || Some(meta.mtime_nsec()) != entry["mtime_nsec"].as_i64()
        || Some(meta.ctime()) != entry["ctime"].as_i64()
        || Some(meta.ctime_nsec()) != entry["ctime_nsec"].as_i64()
        || Some(meta.nlink()) != entry["links"].as_u64()
        || meta.len()
            != entry["logical_bytes"]
                .as_str()
                .and_then(|s| s.parse().ok())
                .unwrap_or(u64::MAX)
    {
        return Err(error("changed"));
    }
    if !crate::rules::allows_root(category, root)
        || !crate::rules::allows_file(category, root, path, &meta)
    {
        return Err(error("selection_not_allowed"));
    }
    let trash = destination.root;
    if destination.top.is_none() {
        let data = trash.parent().ok_or_else(|| error("trash_unavailable"))?;
        fs::create_dir_all(data).map_err(|_| error("trash_unavailable"))?;
    }
    let files = trash.join("files");
    let info = trash.join("info");
    ensure_private_dir(&trash)?;
    ensure_private_dir(&files)?;
    ensure_private_dir(&info)?;
    let name = path
        .file_name()
        .ok_or_else(|| error("invalid_path"))?
        .to_string_lossy();
    let mut target_name = name.to_string();
    if files.join(&target_name).exists() {
        target_name = format!("{}-{}", random_id(), name);
    }
    use std::os::unix::ffi::OsStrExt;
    let original_path = if let Some(top) = &destination.top {
        path.strip_prefix(top).map_err(|_| error("invalid_path"))?
    } else {
        path
    };
    let original = original_path
        .as_os_str()
        .as_bytes()
        .iter()
        .map(|b| {
            if b.is_ascii_alphanumeric() || matches!(*b, b'/' | b'-' | b'_' | b'.' | b'~') {
                (*b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect::<String>();
    let timestamp = now();
    let mut tm = unsafe { std::mem::zeroed::<libc::tm>() };
    let seconds = timestamp as libc::time_t;
    if unsafe { libc::localtime_r(&seconds, &mut tm) }.is_null() {
        return Err(error("receipt_failed"));
    }
    let date = format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
        tm.tm_year + 1900,
        tm.tm_mon + 1,
        tm.tm_mday,
        tm.tm_hour,
        tm.tm_min,
        tm.tm_sec
    );
    let data = format!("[Trash Info]\nPath={}\nDeletionDate={}\n", original, date);
    let info_name = std::ffi::CString::new(format!("{target_name}.trashinfo"))
        .map_err(|_| error("invalid_path"))?;
    let info_path_c =
        std::ffi::CString::new(info.as_os_str().as_bytes()).map_err(|_| error("invalid_path"))?;
    let info_fd = unsafe {
        libc::open(
            info_path_c.as_ptr(),
            libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC | libc::O_NOFOLLOW,
        )
    };
    if info_fd < 0 {
        return Err(error("trash_unavailable"));
    }
    let info_dir = unsafe { File::from_raw_fd(info_fd) };
    let receipt_fd = unsafe {
        libc::openat(
            info_dir.as_raw_fd(),
            info_name.as_ptr(),
            libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_CLOEXEC | libc::O_NOFOLLOW,
            0o600,
        )
    };
    if receipt_fd < 0 {
        return Err(error("receipt_failed"));
    }
    let mut f = unsafe { File::from_raw_fd(receipt_fd) };
    if f.write_all(data.as_bytes())
        .and_then(|_| f.sync_all())
        .is_err()
    {
        let _ = unsafe { libc::unlinkat(info_dir.as_raw_fd(), info_name.as_ptr(), 0) };
        return Err(error("receipt_failed"));
    }
    drop(f);
    let (source_dir, source_name) = match open_parent_beneath(root, path) {
        Ok(value) => value,
        Err(reason) => {
            let _ = unsafe { libc::unlinkat(info_dir.as_raw_fd(), info_name.as_ptr(), 0) };
            return Err(reason);
        }
    };
    let files_path_c =
        std::ffi::CString::new(files.as_os_str().as_bytes()).map_err(|_| error("invalid_path"))?;
    let files_fd = unsafe {
        libc::open(
            files_path_c.as_ptr(),
            libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC | libc::O_NOFOLLOW,
        )
    };
    if files_fd < 0 {
        let _ = unsafe { libc::unlinkat(info_dir.as_raw_fd(), info_name.as_ptr(), 0) };
        return Err(error("trash_unavailable"));
    }
    let files_dir = unsafe { File::from_raw_fd(files_fd) };
    let destination = std::ffi::CString::new(target_name).map_err(|_| error("invalid_path"))?;
    let mut current = unsafe { std::mem::zeroed::<libc::stat>() };
    if unsafe {
        libc::fstatat(
            source_dir.as_raw_fd(),
            source_name.as_ptr(),
            &mut current,
            libc::AT_SYMLINK_NOFOLLOW,
        )
    } != 0
        || current.st_dev as u64 != entry["device"].as_u64().unwrap_or(0)
        || current.st_ino as u64 != entry["inode"].as_u64().unwrap_or(0)
        || Some(current.st_mtime.max(0) as u64) != entry["modified_unix"].as_u64()
        || Some(current.st_mtime_nsec) != entry["mtime_nsec"].as_i64()
        || Some(current.st_ctime) != entry["ctime"].as_i64()
        || Some(current.st_ctime_nsec) != entry["ctime_nsec"].as_i64()
    {
        let _ = unsafe { libc::unlinkat(info_dir.as_raw_fd(), info_name.as_ptr(), 0) };
        return Err(error("changed"));
    }
    // Never replace an existing Trash entry if another process races the name check.
    let renamed = unsafe {
        libc::syscall(
            libc::SYS_renameat2,
            source_dir.as_raw_fd(),
            source_name.as_ptr(),
            files_dir.as_raw_fd(),
            destination.as_ptr(),
            libc::RENAME_NOREPLACE,
        ) == 0
    };
    if !renamed {
        let _ = unsafe { libc::unlinkat(info_dir.as_raw_fd(), info_name.as_ptr(), 0) };
        return Err(error("trash_unavailable"));
    }
    let mut moved = unsafe { std::mem::zeroed::<libc::stat>() };
    let matches = unsafe {
        libc::fstatat(
            files_dir.as_raw_fd(),
            destination.as_ptr(),
            &mut moved,
            libc::AT_SYMLINK_NOFOLLOW,
        )
    } == 0
        && moved.st_dev == current.st_dev
        && moved.st_ino == current.st_ino;
    if !matches {
        let _ = unsafe {
            libc::syscall(
                libc::SYS_renameat2,
                files_dir.as_raw_fd(),
                destination.as_ptr(),
                source_dir.as_raw_fd(),
                source_name.as_ptr(),
                libc::RENAME_NOREPLACE,
            )
        };
        let _ = unsafe { libc::unlinkat(info_dir.as_raw_fd(), info_name.as_ptr(), 0) };
        return Err(error("changed"));
    }
    Ok(())
}

fn open_parent_beneath(root: &Path, path: &Path) -> Result<(File, std::ffi::CString), String> {
    use std::os::unix::ffi::OsStrExt;
    let relative = path.strip_prefix(root).map_err(|_| error("outside_root"))?;
    let mut components = relative.components().collect::<Vec<_>>();
    let name = components.pop().ok_or_else(|| error("invalid_path"))?;
    let basename =
        std::ffi::CString::new(name.as_os_str().as_bytes()).map_err(|_| error("invalid_path"))?;
    let root_name =
        std::ffi::CString::new(root.as_os_str().as_bytes()).map_err(|_| error("invalid_path"))?;
    let fd = unsafe {
        libc::open(
            root_name.as_ptr(),
            libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC | libc::O_NOFOLLOW,
        )
    };
    if fd < 0 {
        return Err(error("changed"));
    }
    let mut directory = unsafe { File::from_raw_fd(fd) };
    for component in components {
        let part = std::ffi::CString::new(component.as_os_str().as_bytes())
            .map_err(|_| error("invalid_path"))?;
        let next = unsafe {
            libc::openat(
                directory.as_raw_fd(),
                part.as_ptr(),
                libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC | libc::O_NOFOLLOW,
            )
        };
        if next < 0 {
            return Err(error("changed"));
        }
        directory = unsafe { File::from_raw_fd(next) };
    }
    Ok((directory, basename))
}
fn apply(input: &Value) -> Result<Value, String> {
    if input.get("confirmed").and_then(Value::as_bool) != Some(true) {
        return Err(error("confirmation_required"));
    }
    let id = text(input, "manifest_id")?;
    let m = load_manifest(id)?;
    let rev = input
        .get("revision")
        .and_then(Value::as_u64)
        .ok_or_else(|| error("revision_required"))?;
    if rev != m["revision"].as_u64().unwrap_or(0) {
        return Err(error("stale_revision"));
    }
    let ids = input
        .get("selected_ids")
        .and_then(Value::as_array)
        .ok_or_else(|| error("invalid_selection"))?;
    if m.get("selection").and_then(Value::as_array) != Some(ids) {
        return Err(error("selection_changed"));
    }
    let input_destination = input.get("destination").and_then(Value::as_str).unwrap_or("trash");
    if input_destination == "permanent" && m["category"].as_str() == Some("personal") {
        return Err(error("personal_must_use_trash"));
    }
    let manifest_destination = m["destination"].as_str().unwrap_or("trash");
    if (manifest_destination == "agent-history" && input_destination != manifest_destination)
        || text(input, "confirmation_token")? != format!("{id}:{rev}:{manifest_destination}")
    {
        return Err(error("confirmation_mismatch"));
    }
    let chosen = selected(&m, ids)?;
    let root = path_from_hex(&m["root_bytes_hex"])?;
    let category = m["category"]
        .as_str()
        .ok_or_else(|| error("invalid_manifest"))?
        .to_string();
    if category == "analysis" || !crate::rules::allows_root(&category, &root) {
        return Err(error("category_not_cleanable"));
    }
    let destinations = crate::trash::Destinations::current();
    let open_logs = if category == "llm-history" {
        let identities = chosen
            .iter()
            .filter_map(|entry| entry["device"].as_u64().zip(entry["inode"].as_u64()))
            .collect();
        crate::llm::open_logs(&identities)
    } else {
        HashSet::new()
    };
    let previous = load_receipts(&m)?;
    let processed: HashSet<_> = previous
        .iter()
        .filter(|entry| matches!(entry["status"].as_str(), Some("trashed" | "cleared")))
        .filter_map(|entry| entry["id"].as_str())
        .collect();
    let mut journal = OpenOptions::new()
        .append(true)
        .create(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(receipt_path(id)?)
        .map_err(|_| error("receipt_failed"))?;
    let mut results = Vec::new();
    let mut trashed_bytes = 0u64;
    let is_permanent = input_destination == "permanent";
    for entry in chosen {
        if crate::work::cancelled() {
            break;
        }
        if processed.contains(entry["id"].as_str().unwrap_or("")) {
            continue;
        }
        let path = path_from_hex(&entry["path_bytes_hex"])?;
        let result = if is_permanent {
            delete_file(&path, &root, &entry, &category).map(|()| "deleted")
        } else {
            history_database(&category, &root, &path).and_then(|database| {
                if let Some(database) = database {
                    agent_database::clear(&path, database, &entry["database_stamp"])?;
                    return Ok("cleared");
                }
                if entry["device"]
                    .as_u64()
                    .zip(entry["inode"].as_u64())
                    .is_some_and(|identity| open_logs.contains(&identity))
                {
                    return Err(error("server_log_open"));
                }
                let dest = entry["device"]
                    .as_u64()
                    .and_then(|device| destinations.for_file(&path, device))
                    .ok_or("trash_unavailable")?;
                trash_file(&path, &root, &entry, &category, dest)?;
                Ok("trashed")
            })
        };
        let row = match result {
            Ok(status) => {
                trashed_bytes = trashed_bytes.saturating_add(
                    entry["logical_bytes"]
                        .as_str()
                        .and_then(|n| n.parse().ok())
                        .unwrap_or(0),
                );
                json!({"id":entry["id"],"status":status})
            }
            Err(e) => json!({"id":entry["id"],"status":"omitted","reason":e}),
        };
        // A receipt becomes visible only after the complete record has been appended.
        let record = format!("{row}\n");
        journal
            .write_all(record.as_bytes())
            .and_then(|_| journal.sync_data())
            .map_err(|_| error("receipt_failed"))?;
        results.push(row);
        if results.len().is_multiple_of(32) || results.len() == ids.len() {
            crate::work::progress(
                json!({"work_id":id,"processed":results.len(),"total":ids.len()}),
            );
        }
    }
    Ok(
        json!({"manifest_id":id,"results":results,"trashed_bytes":trashed_bytes.to_string(),"cancelled":crate::work::cancelled(),"trashed":results.iter().filter(|r|r["status"]=="trashed").count(),"deleted":results.iter().filter(|r|r["status"]=="deleted").count(),"cleared":results.iter().filter(|r|r["status"]=="cleared").count(),"omitted":results.iter().filter(|r|r["status"]=="omitted").count()}),
    )
}
fn retry(input: &Value) -> Result<Value, String> {
    // Retry is intentionally a fresh preview and confirmation over only the omitted IDs.
    let id = text(input, "manifest_id")?;
    let m = load_manifest(id)?;
    let receipts = load_receipts(&m)?;
    let status_by_id: std::collections::HashMap<_, _> = receipts
        .iter()
        .filter_map(|row| Some((row["id"].as_str()?, row["status"].as_str()?)))
        .collect();
    let selected: HashSet<&str> = m["selection"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let retry_ids: Vec<_> = m["entries"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|e| {
            selected.contains(e["id"].as_str().unwrap_or(""))
                && status_by_id.get(e["id"].as_str().unwrap_or("")) == Some(&"omitted")
        })
        .map(|e| e["id"].clone())
        .collect();
    Ok(json!({"manifest_id":id,"retry_ids":retry_ids,"requires_new_preview":true}))
}
