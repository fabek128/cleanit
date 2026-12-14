use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

static NEXT: AtomicUsize = AtomicUsize::new(0);

struct Sandbox(PathBuf);

impl Sandbox {
    fn new() -> Self {
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "cleanit-cli-{}-{timestamp}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        for name in ["runtime", "home", "data", "state", "config", "files"] {
            fs::create_dir_all(root.join(name)).unwrap();
        }
        Self(root)
    }

    fn files(&self) -> PathBuf {
        self.0.join("files")
    }

    /// Runs the CLI with `--json` and returns the exit code and the envelope.
    fn cli(&self, args: &[&str]) -> (i32, Value) {
        let output = Command::new(env!("CARGO_BIN_EXE_cleanit"))
            .args(args)
            .arg("--json")
            .env("HOME", self.0.join("home"))
            .env("XDG_RUNTIME_DIR", self.0.join("runtime"))
            .env("XDG_DATA_HOME", self.0.join("data"))
            .env("XDG_STATE_HOME", self.0.join("state"))
            .env("XDG_CONFIG_HOME", self.0.join("config"))
            .env("CLEANIT_LANG", "en")
            .env("CLEANIT_TEST_NOTIFY_SEND", "/bin/true")
            .output()
            .unwrap();
        let stdout = String::from_utf8(output.stdout).unwrap();
        let lines: Vec<&str> = stdout.lines().collect();
        assert_eq!(lines.len(), 1, "stdout must hold one JSON object: {stdout}");
        let envelope: Value = serde_json::from_str(lines[0]).unwrap();
        let code = output.status.code().unwrap();
        assert_eq!(envelope["ok"], code == 0, "{envelope}");
        (code, envelope)
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn age(path: &Path, days: u64) {
    let file = fs::File::options().write(true).open(path).unwrap();
    let when = SystemTime::now() - Duration::from_secs(days * 86_400);
    file.set_times(fs::FileTimes::new().set_modified(when).set_accessed(when))
        .unwrap();
}

#[test]
fn folder_rule_runs_only_with_a_current_plan_and_confirmation() {
    let sandbox = Sandbox::new();
    let root = sandbox.files();
    fs::write(root.join("old.jpg"), "old").unwrap();
    age(&root.join("old.jpg"), 30);
    fs::write(root.join("new.jpg"), "new").unwrap();
    let folder = root.to_str().unwrap();

    let (code, created) = sandbox.cli(&[
        "schedule",
        "create",
        "--kind",
        "rule",
        "--folder",
        folder,
        "--name",
        "Photos",
        "--min-age-days",
        "7",
        "--frequency",
        "daily",
        "--time",
        "09:00",
    ]);
    assert_eq!(code, 0);
    assert_eq!(created["data"]["enabled"], false);

    let (code, missing) = sandbox.cli(&["schedule", "run", "photos", "--yes"]);
    assert_eq!(code, 3);
    assert_eq!(missing["error"]["code"], "simulation_required");

    let (code, simulated) = sandbox.cli(&["schedule", "simulate", "Photos"]);
    assert_eq!(code, 0);
    assert_eq!(simulated["data"]["candidate_count"], 1);
    assert!(simulated["data"].get("entries").is_none());
    let plan = simulated["data"]["plan"].as_str().unwrap().to_string();

    let (code, unconfirmed) = sandbox.cli(&["schedule", "run", "Photos", "--plan", &plan]);
    assert_eq!(code, 3);
    assert_eq!(unconfirmed["error"]["code"], "confirmation_required");
    let (code, stale) = sandbox.cli(&["schedule", "run", "Photos", "--plan", "x", "--yes"]);
    assert_eq!(code, 3);
    assert_eq!(stale["error"]["code"], "plan_stale");
    assert!(root.join("old.jpg").exists());

    let (code, ran) = sandbox.cli(&["schedule", "run", "Photos", "--plan", &plan, "--yes"]);
    assert_eq!(code, 0, "{ran}");
    assert_eq!(ran["data"]["last_result"]["status"], "complete");
    assert!(!root.join("old.jpg").exists());
    assert!(root.join("new.jpg").exists());

    let (_, history) = sandbox.cli(&["history"]);
    assert_eq!(history["data"]["entries"][0]["status"], "complete");
}

#[test]
fn manual_cleanup_applies_only_the_previewed_plan_without_exclusions() {
    let sandbox = Sandbox::new();
    let root = sandbox.files();
    fs::write(root.join("keep.txt"), "keep").unwrap();
    fs::write(root.join("drop.txt"), "drop").unwrap();
    let folder = root.to_str().unwrap();

    let (code, scan) = sandbox.cli(&["clean", "scan", "personal", "--folder", folder]);
    assert_eq!(code, 0, "{scan}");
    assert_eq!(scan["data"]["totals"]["items"], 2);
    assert!(scan["data"].get("preview").is_none());
    let plan = scan["data"]["plan"].as_str().unwrap().to_string();

    let (_, files) = sandbox.cli(&["clean", "files", &plan]);
    let keep = files["data"]["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["relative_path"] == "keep.txt")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();

    let (code, preview) = sandbox.cli(&["clean", "preview", &plan, "--exclude", &keep]);
    assert_eq!(code, 0);
    assert_eq!(preview["data"]["totals"]["items"], 1);
    let (code, foreign) = sandbox.cli(&["clean", "preview", &plan, "--exclude", "abc:1"]);
    assert_eq!(code, 2);
    assert_eq!(foreign["error"]["code"], "invalid_usage");

    let (code, _) = sandbox.cli(&["clean", "apply", &plan]);
    assert_eq!(code, 3);
    assert!(root.join("drop.txt").exists());

    let (code, applied) = sandbox.cli(&["clean", "apply", &plan, "--yes"]);
    assert_eq!(code, 0, "{applied}");
    assert_eq!(applied["data"]["totals"]["trashed"], 1);
    assert!(root.join("keep.txt").exists());
    assert!(!root.join("drop.txt").exists());

    let (code, reused) = sandbox.cli(&["clean", "apply", &plan, "--yes"]);
    assert_eq!(code, 1);
    assert_eq!(reused["error"]["code"], "plan_not_found");
}

#[test]
fn permanent_deletion_and_unknown_usage_are_rejected() {
    let sandbox = Sandbox::new();
    let (code, empty) = sandbox.cli(&["trash", "empty"]);
    assert_eq!(code, 2);
    assert_eq!(empty["error"]["code"], "invalid_usage");
    let (code, _) = sandbox.cli(&["schedule", "list", "--yes"]);
    assert_eq!(code, 2);
    let (code, _) = sandbox.cli(&["schedule", "show", "nothing"]);
    assert_eq!(code, 1);
    let (code, help) = sandbox.cli(&["help"]);
    assert_eq!(code, 0);
    assert!(help["data"]["help"]
        .as_str()
        .unwrap()
        .contains("Exit codes"));
}
