use serde_json::{json, Value};
use std::fs::{self, Metadata};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

fn cache_home() -> Option<PathBuf> {
    std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .map(|home| home.join(".cache"))
        })
}

fn cache_roots() -> Vec<(String, PathBuf)> {
    let Some(cache) = cache_home() else {
        return Vec::new();
    };
    let mut roots: Vec<_> = [
        ("Thumbnails", "thumbnails"),
        ("Fontconfig", "fontconfig"),
        ("Mesa", "mesa_shader_cache"),
        ("Mesa", "mesa_shader_cache_db"),
        ("pip", "pip/http-v2"),
        ("pip", "pip/wheels"),
        ("Spotify", "spotify/Storage"),
    ]
    .into_iter()
    .map(|(name, path)| (name.into(), cache.join(path)))
    .collect();

    for (name, base, subdirectories) in [
        ("Mozilla Firefox", "mozilla/firefox", &["cache2"][..]),
        (
            "Chromium",
            "chromium",
            &["Cache", "Code Cache", "GPUCache"][..],
        ),
        (
            "Google Chrome",
            "google-chrome",
            &["Cache", "Code Cache", "GPUCache"][..],
        ),
    ] {
        if let Ok(profiles) = fs::read_dir(cache.join(base)) {
            for profile in profiles.flatten() {
                if profile.file_type().is_ok_and(|kind| kind.is_dir()) {
                    roots.extend(
                        subdirectories
                            .iter()
                            .map(|path| (name.to_owned(), profile.path().join(path))),
                    );
                }
            }
        }
    }
    roots
}

fn temporary_roots() -> Vec<(String, PathBuf)> {
    let mut roots = vec![
        ("/tmp".into(), PathBuf::from("/tmp")),
        ("/var/tmp".into(), PathBuf::from("/var/tmp")),
    ];
    if let Some(cache) = cache_home() {
        roots.push(("Cleanit".into(), cache.join("cleanit/tmp")));
    }
    roots
}

fn discovered(category: &str) -> Vec<(String, PathBuf)> {
    match category {
        "cache" => cache_roots(),
        "temporary" => temporary_roots(),
        _ => Vec::new(),
    }
}

fn is_same_directory(expected: &Path, actual: &Path) -> bool {
    expected.is_dir()
        && fs::symlink_metadata(expected).is_ok_and(|meta| !meta.is_symlink())
        && fs::canonicalize(expected).is_ok_and(|path| path == actual && path == expected)
}

pub(crate) fn allows_root(category: &str, root: &Path) -> bool {
    match category {
        "analysis" | "personal" | "folder-rule" => true,
        "development" => root.parent().is_some_and(|project| {
            let marker = match root.file_name().and_then(|name| name.to_str()) {
                Some("target") => "Cargo.toml",
                Some("node_modules") => "package.json",
                _ => return false,
            };
            fs::symlink_metadata(project.join(marker)).is_ok_and(|metadata| metadata.is_file())
        }),
        "cache" | "temporary" => discovered(category)
            .iter()
            .any(|(_, expected)| is_same_directory(expected, root)),
        _ => false,
    }
}

pub(crate) fn allows_file(category: &str, root: &Path, path: &Path, metadata: &Metadata) -> bool {
    if !matches!(category, "temporary" | "folder-rule") {
        return true;
    }
    let Some(relative) = path.strip_prefix(root).ok() else {
        return false;
    };
    if relative.components().any(|component| {
        let name = component.as_os_str().to_string_lossy();
        name.starts_with('.')
            || name.starts_with("systemd-private-")
            || name.ends_with(".sock")
            || name.ends_with(".lock")
            || name.ends_with(".pid")
    }) {
        return false;
    }
    if category == "folder-rule" {
        return true;
    }
    let days = if root == Path::new("/var/tmp") { 30 } else { 7 };
    metadata
        .modified()
        .ok()
        .and_then(|time| SystemTime::now().duration_since(time).ok())
        .is_some_and(|age| age >= Duration::from_secs(days * 86_400))
}

pub(crate) fn dispatch(op: &str, input: &Value) -> Option<Result<Value, String>> {
    if op != "clean.locations" {
        return None;
    }
    let category = input["category"].as_str().unwrap_or("");
    let items: Vec<_> = discovered(category)
        .into_iter()
        .filter(|(_, path)| is_same_directory(path, path))
        .map(|(name, path)| json!({ "name": name, "path": path }))
        .collect();
    Some(Ok(json!({ "items": items })))
}
