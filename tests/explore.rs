use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

struct Sandbox(PathBuf);

impl Sandbox {
    fn new() -> Self {
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "cleanit-explore-{}-{timestamp}",
            std::process::id()
        ));
        for name in ["runtime", "home", "state", "tree"] {
            fs::create_dir_all(root.join(name)).unwrap();
        }
        Self(root)
    }

    fn api(&self, op: &str, input: Value) -> Value {
        let output = Command::new(env!("CARGO_BIN_EXE_cleanit"))
            .args(["api", op, &input.to_string()])
            .env("HOME", self.0.join("home"))
            .env("XDG_RUNTIME_DIR", self.0.join("runtime"))
            .env("XDG_STATE_HOME", self.0.join("state"))
            .output()
            .unwrap();
        let line = String::from_utf8_lossy(&output.stdout)
            .lines()
            .last()
            .unwrap_or_default()
            .to_owned();
        let envelope: Value = serde_json::from_str(&line).unwrap();
        envelope
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn write(path: &Path, bytes: usize) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, vec![7u8; bytes]).unwrap();
}

fn hex(path: &Path) -> String {
    use std::os::unix::ffi::OsStrExt;
    path.as_os_str()
        .as_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn bytes(value: &Value) -> u64 {
    value.as_str().unwrap().parse().unwrap()
}

#[test]
fn indexes_once_and_browses_every_level_by_size() {
    let sandbox = Sandbox::new();
    let tree = fs::canonicalize(sandbox.0.join("tree")).unwrap();
    write(&tree.join("videos/trip/clip.mp4"), 400_000);
    write(&tree.join("videos/trip/notes.txt"), 10_000);
    write(&tree.join("photos/cat.jpg"), 120_000);
    write(&tree.join("loose.zip"), 50_000);
    std::os::unix::fs::symlink(tree.join("videos"), tree.join("shortcut")).unwrap();

    let scan = sandbox.api("explore.scan", json!({"root": tree}));
    assert_eq!(scan["ok"], true, "{scan}");
    let data = &scan["data"];
    let id = data["index_id"].as_str().unwrap().to_owned();
    assert_eq!(data["state"], "complete");
    assert_eq!(data["summary"]["files"], 4);
    assert_eq!(data["summary"]["directories"], 3);
    assert!(bytes(&data["summary"]["kinds"]["video"]) >= 400_000);

    // Largest first; folders carry the cumulative size and their dominant kind.
    let names: Vec<_> = data["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["name"].as_str().unwrap())
        .collect();
    assert_eq!(&names[..3], ["videos", "photos", "loose.zip"]);
    let videos = &data["entries"][0];
    assert_eq!(videos["type"], "folder");
    assert_eq!(videos["kind"], "video");
    assert_eq!(videos["files"], 2);
    assert_eq!(videos["children"][0]["name"], "trip");
    let link = data["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["name"] == "shortcut")
        .unwrap();
    assert_eq!(link["type"], "link");

    // Going deeper only reads the index.
    let trip = sandbox.api(
        "explore.list",
        json!({"index_id": id, "path_bytes_hex": hex(&tree.join("videos/trip"))}),
    );
    let trip = &trip["data"];
    assert_eq!(trip["breadcrumbs"].as_array().unwrap().len(), 3);
    assert_eq!(trip["entries"][0]["name"], "clip.mp4");
    assert_eq!(trip["entries"][0]["kind"], "video");
    assert_eq!(trip["summary"]["files"], 2);
    assert!(trip["summary"]["share_of_root"].as_f64().unwrap() > 0.5);
    assert_eq!(trip["largest"][0]["relative_path"], "clip.mp4");

    // Paths outside the indexed root, directly or through `..` or a link, are refused.
    for outside in [
        sandbox.0.join("home"),
        tree.join("videos/../.."),
        tree.join("shortcut/../../home"),
    ] {
        let refused = sandbox.api(
            "explore.list",
            json!({"index_id": id, "path_bytes_hex": hex(&outside)}),
        );
        assert_eq!(refused["ok"], false, "{outside:?} {refused}");
    }

    // Filters and ordering.
    let files = sandbox.api(
        "explore.list",
        json!({"index_id": id, "show": "files", "order": "name"}),
    );
    let names: Vec<_> = files["data"]["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["loose.zip", "shortcut"]);

    // The index is listed for reuse.
    let recent = sandbox.api("explore.recent", json!({}));
    assert_eq!(recent["data"]["items"][0]["index_id"], id.as_str());
    assert_eq!(recent["data"]["items"][0]["state"], "complete");
}
