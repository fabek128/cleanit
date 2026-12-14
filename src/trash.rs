use crate::work;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::fs::{self, Metadata};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub(crate) fn trash_home() -> Result<PathBuf, String> {
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .map(|home| home.join(".local/share"))
        })
        .map(|root| root.join("Trash"))
        .ok_or_else(|| "trash-unavailable".into())
}

fn private_directory(path: &Path) -> Result<bool, String> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if meta.is_dir() && meta.uid() == unsafe { libc::geteuid() } && meta.mode() & 0o077 == 0
            {
                Ok(true)
            } else {
                Err("trash-unavailable".into())
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error.to_string()),
    }
}

pub(crate) struct Destination {
    pub(crate) root: PathBuf,
    pub(crate) top: Option<PathBuf>,
}

pub(crate) struct Destinations {
    home: Option<(PathBuf, u64)>,
    mounts: Vec<PathBuf>,
    home_unavailable: bool,
}

fn private_trash(root: &Path) -> bool {
    let Ok(exists) = private_directory(root) else {
        return false;
    };
    !exists
        || (private_directory(&root.join("files")).is_ok()
            && private_directory(&root.join("info")).is_ok())
}

fn volume_trashes(top: &Path, can_create: bool) -> Vec<PathBuf> {
    let uid = unsafe { libc::geteuid() };
    let shared = top.join(".Trash");
    let mut roots = Vec::new();
    if fs::symlink_metadata(&shared)
        .is_ok_and(|meta| meta.is_dir() && (meta.mode() & libc::S_ISVTX) != 0)
    {
        let root = shared.join(uid.to_string());
        if private_directory(&root) == Ok(true) && private_trash(&root) {
            roots.push(root);
        }
    }
    let personal = top.join(format!(".Trash-{uid}"));
    if (private_directory(&personal) == Ok(true)
        || (can_create
            && private_directory(&personal) == Ok(false)
            && fs::symlink_metadata(top)
                .is_ok_and(|meta| meta.is_dir() && meta.uid() == uid && meta.mode() & 0o022 == 0)))
        && private_trash(&personal)
    {
        roots.push(personal);
    }
    roots
}

impl Destinations {
    pub(crate) fn current() -> Self {
        let home = trash_home()
            .ok()
            .filter(|root| private_trash(root))
            .and_then(|root| {
                let device = root
                    .ancestors()
                    .find_map(|path| fs::metadata(path).ok().map(|meta| meta.dev()))?;
                Some((root, device))
            });
        Self {
            home_unavailable: home.is_none(),
            home,
            mounts: crate::inventory::local_mount_points(),
        }
    }

    pub(crate) fn for_file(&self, path: &Path, device: u64) -> Option<Destination> {
        if let Some((root, home_device)) = &self.home {
            if device == *home_device {
                return Some(Destination {
                    root: root.clone(),
                    top: None,
                });
            }
        }
        let top = self
            .mounts
            .iter()
            .filter(|top| path.starts_with(top))
            .max_by_key(|top| top.as_os_str().as_bytes().len())?;
        let root = volume_trashes(top, true).into_iter().next()?;
        Some(Destination {
            root,
            top: Some(top.clone()),
        })
    }

    fn existing(&self) -> HashSet<PathBuf> {
        let mut roots = HashSet::new();
        if let Some((root, _)) = &self.home {
            roots.insert(root.clone());
        }
        for top in &self.mounts {
            if work::cancelled() {
                break;
            }
            roots.extend(volume_trashes(top, false));
        }
        roots
    }
}

fn identity(path: &Path, metadata: &Metadata) -> String {
    let name: String = path
        .file_name()
        .unwrap_or_default()
        .as_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!(
        "{}:{}:{}:{}:{name}",
        metadata.dev(),
        metadata.ino(),
        metadata.ctime(),
        metadata.ctime_nsec()
    )
}

fn bytes(path: &Path, metadata: Metadata) -> Result<u64, String> {
    let mut total = 0u64;
    let partition = metadata.dev();
    let mut entries = vec![(path.to_path_buf(), metadata)];
    while let Some((entry, meta)) = entries.pop() {
        if work::cancelled() {
            return Err("cancelled".into());
        }
        if meta.dev() != partition {
            return Err("mount-boundary".into());
        }
        total = total.saturating_add(meta.blocks().saturating_mul(512));
        if meta.is_dir() {
            for child in fs::read_dir(entry).map_err(|error| error.to_string())? {
                let child = child.map_err(|error| error.to_string())?.path();
                let info = fs::symlink_metadata(&child).map_err(|error| error.to_string())?;
                entries.push((child, info));
            }
        }
    }
    Ok(total)
}

fn list(root: &Path) -> Result<Value, String> {
    let files = root.join("files");
    let mut items = Vec::new();
    let mut total = 0u64;
    let mut partial = false;
    if private_directory(root)? && private_directory(&files)? {
        for entry in fs::read_dir(files).map_err(|error| error.to_string())? {
            let Ok(entry) = entry else {
                partial = true;
                continue;
            };
            let path = entry.path();
            let Ok(metadata) = fs::symlink_metadata(&path) else {
                partial = true;
                continue;
            };
            let id = identity(&path, &metadata);
            let size = bytes(&path, metadata).ok();
            partial |= size.is_none();
            total = total.saturating_add(size.unwrap_or(0));
            items.push(
                json!({ "id": id, "name": entry.file_name().to_string_lossy(),
                "bytes": size.map(|size| size.to_string()) }),
            );
        }
    }
    items.sort_by(|left, right| left["name"].as_str().cmp(&right["name"].as_str()));
    Ok(json!({ "items": items, "total_bytes": total.to_string(), "partial": partial }))
}

fn all_trash() -> Result<Value, String> {
    let mut items = Vec::new();
    let mut total = 0u64;
    let destinations = Destinations::current();
    let mut partial = destinations.home_unavailable;
    for root in destinations.existing() {
        if work::cancelled() {
            partial = true;
            break;
        }
        match list(&root) {
            Ok(data) => {
                items.extend(data["items"].as_array().into_iter().flatten().cloned());
                total = total.saturating_add(
                    data["total_bytes"]
                        .as_str()
                        .and_then(|n| n.parse().ok())
                        .unwrap_or(0),
                );
                partial |= data["partial"] == true;
            }
            Err(_) => partial = true,
        }
    }
    items.sort_by(|left, right| left["name"].as_str().cmp(&right["name"].as_str()));
    Ok(json!({ "items": items, "total_bytes": total.to_string(), "partial": partial }))
}

fn empty(input: &Value) -> Result<Value, String> {
    if input["confirmed"] != true {
        return Err("confirmation-required".into());
    }
    let ids = input["ids"].as_array().ok_or("expected-trash-selection")?;
    let mut missing: std::collections::HashSet<&str> =
        ids.iter().filter_map(Value::as_str).collect();
    if missing.len() != ids.len() {
        return Err("invalid-trash-selection".into());
    }
    let mut removed = 0;
    for root in Destinations::current().existing() {
        if missing.is_empty() || work::cancelled() {
            break;
        }
        if let Ok(count) = empty_at(&root, &mut missing) {
            removed += count;
        }
    }
    Ok(json!({ "removed": removed, "omitted": missing.len() }))
}

fn empty_at(root: &Path, missing: &mut HashSet<&str>) -> Result<usize, String> {
    let files = root.join("files");
    let info = root.join("info");
    if !private_directory(root)? || !private_directory(&files)? {
        return Ok(0);
    }
    let update_info = private_directory(&info)?;
    let mounted_paths = crate::inventory::mount_points();
    let mut removed = 0;
    for entry in fs::read_dir(&files)
        .map_err(|error| error.to_string())?
        .flatten()
    {
        if work::cancelled() {
            break;
        }
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        let id = identity(&path, &meta);
        if !missing.contains(id.as_str()) {
            continue;
        }
        // Refuse directory trees containing any mount boundary or unreadable entry.
        if meta.is_dir()
            && (mounted_paths
                .iter()
                .any(|mounted| mounted.starts_with(&path))
                || bytes(&path, meta.clone()).is_err())
        {
            continue;
        }
        match fs::symlink_metadata(&path) {
            Ok(current) if identity(&path, &current) == id => {}
            _ => continue,
        }
        let removal = if meta.is_dir() {
            fs::remove_dir_all(&path)
        } else {
            fs::remove_file(&path)
        };
        if removal.is_ok() {
            removed += 1;
            missing.remove(id.as_str());
            if update_info {
                let mut name = entry.file_name();
                name.push(".trashinfo");
                let _ = fs::remove_file(info.join(name));
            }
        }
    }
    Ok(removed)
}

pub(crate) fn dispatch(operation: &str, input: &Value) -> Option<Result<Value, String>> {
    match operation {
        "trash.list" => Some(all_trash()),
        "trash.empty" => Some(empty(input)),
        "trash.open" => Some(
            Command::new("xdg-open")
                .arg("trash:///")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map(|_| json!({ "opened": true }))
                .map_err(|error| error.to_string()),
        ),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::DirBuilderExt;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn resolves_only_owned_non_symlink_trash_on_another_volume() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let top =
            std::env::temp_dir().join(format!("cleanit-volume-{}-{stamp}", std::process::id()));
        fs::DirBuilder::new().mode(0o700).create(&top).unwrap();
        let destinations = Destinations {
            home: None,
            mounts: vec![top.clone()],
            home_unavailable: true,
        };
        let source = top.join("file");
        let device = fs::metadata(&top).unwrap().dev();
        let destination = destinations.for_file(&source, device).unwrap();
        assert_eq!(destination.top.as_ref(), Some(&top));
        assert!(
            !destination.root.exists(),
            "resolving a destination must be read only"
        );
        std::os::unix::fs::symlink(&top, &destination.root).unwrap();
        assert!(destinations.for_file(&source, device).is_none());
        fs::remove_file(&destination.root).unwrap();
        fs::DirBuilder::new()
            .mode(0o700)
            .create(&destination.root)
            .unwrap();
        assert!(destinations.existing().contains(&destination.root));
        fs::remove_dir_all(&top).unwrap();
    }
}
