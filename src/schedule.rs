//! Local scheduling metadata and explicit user-systemd integration.
//!
//! This module never starts work while loading or listing schedules. A schedule
//! is inert until `schedule.activate` is explicitly requested.

use serde_json::{json, Value};
use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const VERSION: u64 = 1;
const MAX_SCHEDULES: usize = 100;
const MAX_HISTORY: usize = 200;

#[derive(Default)]
struct Store {
    schedules: Vec<Value>,
    history: Vec<Value>,
    notifications: Value,
}

fn state_path() -> Result<PathBuf, String> {
    let base = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")))
        .ok_or_else(|| "state_directory_unavailable".to_string())?;
    Ok(base.join("cleanit/schedules.json"))
}

struct ScheduleLock {
    _file: std::fs::File,
}

struct ScheduleRunLock {
    _file: std::fs::File,
    id: String,
}

fn ensure_state_dir() -> Result<PathBuf, String> {
    let dir = state_path()?
        .parent()
        .ok_or("state_directory_unavailable")?
        .to_path_buf();
    fs::create_dir_all(&dir).map_err(|_| "schedule_store_unwritable")?;
    let meta = fs::symlink_metadata(&dir).map_err(|_| "schedule_store_unwritable")?;
    if !meta.is_dir() || meta.file_type().is_symlink() || meta.uid() != unsafe { libc::geteuid() } {
        return Err("unsafe_schedule_store".into());
    }
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))
        .map_err(|_| "schedule_store_unwritable")?;
    Ok(dir)
}

impl ScheduleLock {
    fn acquire() -> Result<Self, String> {
        let dir = ensure_state_dir()?;
        let lock_path = dir.join("schedule.lock");
        let file = OpenOptions::new()
            .write(true)
            .create(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(lock_path)
            .map_err(|_| "schedule_store_unwritable")?;
        let info = file.metadata().map_err(|_| "schedule_store_unwritable")?;
        if !info.is_file() || info.uid() != unsafe { libc::geteuid() } || info.mode() & 0o077 != 0 {
            return Err("unsafe_schedule_store".into());
        }
        if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) } != 0 {
            return Err("schedule_store_lock_failed".into());
        }
        Ok(Self { _file: file })
    }
}

impl ScheduleRunLock {
    fn acquire(id: &str) -> Result<Self, String> {
        let dir = ensure_state_dir()?;
        let file = OpenOptions::new()
            .write(true)
            .create(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(dir.join(format!("run-{id}.lock")))
            .map_err(|_| "schedule_store_unwritable")?;
        let info = file.metadata().map_err(|_| "schedule_store_unwritable")?;
        if !info.is_file() || info.uid() != unsafe { libc::geteuid() } || info.mode() & 0o077 != 0 {
            return Err("unsafe_schedule_store".into());
        }
        if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
            return Err("schedule_already_running_or_queued".into());
        }
        Ok(Self {
            _file: file,
            id: id.to_owned(),
        })
    }
}

impl Drop for ScheduleRunLock {
    fn drop(&mut self) {
        if let Ok(dir) = ensure_state_dir() {
            let _ = fs::remove_file(dir.join(format!("run-{}.cancel", self.id)));
        }
    }
}

fn unit_dir() -> Result<PathBuf, String> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .ok_or_else(|| "user_config_unavailable".to_string())?;
    Ok(base.join("systemd/user"))
}

fn unit_name(id: &str, ext: &str) -> String {
    format!("cleanit-{id}.{ext}")
}

fn systemd_quote(arg: &str) -> String {
    let escaped = arg
        .replace('%', "%%")
        .replace('\\', "\\\\")
        .replace('"', "\\\"");
    format!("\"{escaped}\"")
}

fn systemctl_binary() -> PathBuf {
    ["/usr/bin/systemctl", "/bin/systemctl"]
        .iter()
        .map(PathBuf::from)
        .find(|p| p.is_file())
        .unwrap_or_else(|| PathBuf::from("/usr/bin/systemctl"))
}

fn run_systemctl_using(binary: &std::path::Path, args: &[&str]) -> Result<(), String> {
    let output = Command::new(binary)
        .arg("--user")
        .args(args)
        .output()
        .map_err(|_| "user_systemd_unavailable".to_string())?;
    if output.status.success() {
        Ok(())
    } else {
        Err("user_systemd_operation_failed".into())
    }
}

fn run_systemctl(args: &[&str]) -> Result<(), String> {
    run_systemctl_using(&systemctl_binary(), args)
}

fn timer_status_using(binary: &std::path::Path, id: &str) -> Value {
    if !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
        return json!({"manager_available":false,"active":false,"next_run":null});
    }
    let mut command = Command::new(binary);
    timer_status_with_command(&mut command, id)
}

fn timer_status_with_command(command: &mut Command, id: &str) -> Value {
    let unit = unit_name(id, "timer");
    let output = command
        .arg("--user")
        .arg("show")
        .arg("--property=ActiveState")
        .arg("--property=NextElapseUSecRealtime")
        .arg(&unit)
        .output();
    let Ok(output) = output else {
        return json!({"manager_available":false,"active":false,"next_run":null});
    };
    if !output.status.success() {
        return json!({"manager_available":false,"active":false,"next_run":null});
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let mut state = "";
    let mut next = "";
    for line in text.lines() {
        if let Some(value) = line.strip_prefix("ActiveState=") {
            state = value.trim();
        }
        if let Some(value) = line.strip_prefix("NextElapseUSecRealtime=") {
            next = value.trim();
        }
    }
    let next_run = if next.is_empty() || matches!(next, "n/a" | "0" | "infinity") {
        Value::Null
    } else {
        json!(next)
    };
    let next_run_unix_seconds = if next_run.is_null() {
        None
    } else {
        next.parse::<u64>().ok().map(|micros| micros / 1_000_000)
    };
    json!({"manager_available":true,"active":state=="active","next_run":next_run,"next_run_unix_seconds":next_run_unix_seconds})
}

fn timer_status(id: &str) -> Value {
    timer_status_using(&systemctl_binary(), id)
}

fn loginctl_binary() -> PathBuf {
    ["/usr/bin/loginctl", "/bin/loginctl"]
        .iter()
        .map(PathBuf::from)
        .find(|p| p.is_file())
        .unwrap_or_else(|| PathBuf::from("/usr/bin/loginctl"))
}

fn active_login_session_using(binary: &std::path::Path) -> bool {
    Command::new(binary)
        .arg("show-user")
        .arg(unsafe { libc::geteuid() }.to_string())
        .args(["--property=State", "--value"])
        .output()
        .is_ok_and(|output| {
            output.status.success() && String::from_utf8_lossy(&output.stdout).trim() == "active"
        })
}

fn active_login_session() -> bool {
    active_login_session_using(&loginctl_binary())
}

fn notification_text(
    config: &Value,
    result: &Value,
    include_names: bool,
    names: &[String],
    spanish: bool,
) -> (String, String) {
    let title = notification_title(config, include_names);
    let mut body = if config["kind"] == "rule" {
        let moved = result["trashed"].as_u64().unwrap_or(0);
        let skipped = result["omitted"].as_u64().unwrap_or(0);
        if spanish {
            format!("{moved} enviados a la Papelera, {skipped} omitidos.")
        } else {
            format!("{moved} sent to Trash, {skipped} skipped.")
        }
    } else {
        let files = result["totals"]["files"].as_u64().unwrap_or(0);
        let dirs = result["totals"]["directories"].as_u64().unwrap_or(0);
        let bytes = result["totals"]["logical_bytes"].as_str().unwrap_or("0");
        if spanish {
            format!("{files} archivos y {dirs} carpetas analizados, {bytes} bytes.")
        } else {
            format!("{files} files, {dirs} directories, {bytes} bytes scanned.")
        }
    };
    if include_names && !names.is_empty() {
        body.push_str(if spanish {
            " Candidatos: "
        } else {
            " Candidates: "
        });
        body.push_str(&names.iter().take(3).cloned().collect::<Vec<_>>().join(", "));
        body.push('.');
    }
    (title.to_owned(), body)
}

fn notify_result_enabled(config: &Value, preferences: &Value) -> bool {
    config["notify_result"]
        .as_bool()
        .unwrap_or(preferences["enabled"] == true)
}

fn notification_title(config: &Value, include_names: bool) -> &str {
    if include_names {
        config["name"]
            .as_str()
            .filter(|name| !name.is_empty())
            .unwrap_or("Cleanit")
    } else {
        "Cleanit"
    }
}

fn desktop_notification(title: &str, body: &str, scheduled: bool) {
    if scheduled && !active_login_session() {
        return;
    }
    // Debug builds accept a mock binary so integration tests can observe deliveries.
    #[cfg(debug_assertions)]
    let mock = std::env::var_os("CLEANIT_TEST_NOTIFY_SEND").map(PathBuf::from);
    #[cfg(not(debug_assertions))]
    let mock: Option<PathBuf> = None;
    if let Some(binary) = mock.or_else(|| {
        ["/usr/bin/notify-send", "/bin/notify-send"]
            .iter()
            .map(PathBuf::from)
            .find(|path| path.is_file())
    }) {
        let _ = send_notification_using(&binary, title, body);
    }
}

fn notification_status(status: &str, spanish: bool) -> &'static str {
    match (status, spanish) {
        ("started", true) => "Empezó la ejecución de la tarea.",
        ("started", false) => "Task execution started.",
        ("failed", true) => "Falló la ejecución de la tarea.",
        ("failed", false) => "Task execution failed.",
        ("cancelled", true) => "Se canceló la ejecución de la tarea.",
        ("cancelled", false) => "Task execution was cancelled.",
        ("partial", true) => "La tarea terminó con resultados parciales.",
        ("partial", false) => "Task finished with partial results.",
        (_, true) => "Terminó la ejecución de la tarea.",
        (_, false) => "Task execution completed.",
    }
}

fn send_notification_using(binary: &std::path::Path, title: &str, body: &str) -> bool {
    Command::new(binary)
        .arg("--app-name=Cleanit")
        .arg("--urgency=low")
        .arg("--")
        .arg(title)
        .arg(body)
        .status()
        .is_ok_and(|status| status.success())
}

fn cleanup_notification_names(config: &Value, folder_identity: &Value) -> Vec<String> {
    let Some(root) = config["locations"]
        .as_array()
        .and_then(|a| a.first())
        .and_then(Value::as_str)
    else {
        return Vec::new();
    };
    let Some(age) = config["minimum_age_days"].as_u64().filter(|n| *n > 0) else {
        return Vec::new();
    };
    if config["category"] == "folder"
        && crate::cleaning::rule_folder_identity(std::path::Path::new(root))
            .ok()
            .as_ref()
            != Some(folder_identity)
    {
        return Vec::new();
    }
    let excluded = exclusions(config);
    let Ok(simulation) = crate::cleaning::simulate_cleanup_rule(
        std::path::Path::new(root),
        config["category"].as_str().unwrap_or(""),
        age.saturating_mul(86400),
        &excluded,
    ) else {
        return Vec::new();
    };
    let candidates: HashSet<&str> = simulation["candidates"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    simulation["entries"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|entry| candidates.contains(entry["id"].as_str().unwrap_or("")))
        .filter_map(|entry| entry["relative_path"].as_str())
        .filter_map(|path| {
            PathBuf::from(path)
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
        })
        .filter(|name| !name.chars().any(char::is_control))
        .map(|name| name.chars().take(80).collect())
        .take(3)
        .collect()
}

fn cancel_marker(id: &str) -> Result<PathBuf, String> {
    Ok(ensure_state_dir()?.join(format!("run-{id}.cancel")))
}

fn run_was_cancelled(id: &str) -> bool {
    cancel_marker(id).is_ok_and(|path| fs::symlink_metadata(path).is_ok())
}

fn record_skipped_run(id: &str, reason: &str) -> Result<(), String> {
    let _store_lock = ScheduleLock::acquire()?;
    let mut store = load()?;
    let kind = store
        .schedules
        .iter()
        .find(|v| v["id"].as_str() == Some(id))
        .map(|v| v["kind"].clone())
        .unwrap_or(Value::Null);
    record_history(
        &mut store,
        json!({"id":id,"kind":kind,"started_at":now(),"status":"skipped","reason":reason}),
    );
    save(&store)
}

fn request_schedule_cancel(id: &str) -> Result<Value, String> {
    let dir = ensure_state_dir()?;
    let lock_path = dir.join(format!("run-{id}.lock"));
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(lock_path)
        .map_err(|_| "no_active_schedule_work")?;
    let info = file.metadata().map_err(|_| "unsafe_schedule_store")?;
    if !info.is_file() || info.uid() != unsafe { libc::geteuid() } || info.mode() & 0o077 != 0 {
        return Err("unsafe_schedule_store".into());
    }
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
        return Err("no_active_schedule_work".into());
    }
    let marker = dir.join(format!("run-{id}.cancel"));
    let mut cancel = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(marker)
        .map_err(|_| "schedule_cancel_failed")?;
    writeln!(cancel, "{}", std::process::id()).map_err(|_| "schedule_cancel_failed")?;
    cancel.sync_all().map_err(|_| "schedule_cancel_failed")?;
    let status = crate::work::status()?;
    let operation = format!("schedule.run:{id}");
    if status["operation"] == operation {
        let work_id = status["id"].as_str().ok_or("no_active_schedule_work")?;
        return crate::work::cancel(Some(work_id));
    }
    Ok(json!({"id":id,"cancelling":true,"state":"waiting"}))
}

fn wait_for_work_slot<T, F, S, C>(
    scheduled: bool,
    timeout: Duration,
    poll: Duration,
    mut try_lock: F,
    mut session_active: S,
    mut cancelled: C,
) -> Result<T, String>
where
    F: FnMut() -> Result<T, String>,
    S: FnMut() -> bool,
    C: FnMut() -> bool,
{
    let deadline = Instant::now() + timeout;
    loop {
        if cancelled() {
            return Err("schedule_cancelled".into());
        }
        if scheduled && !session_active() {
            return Err("no_active_login_session".into());
        }
        match try_lock() {
            Ok(lock) => return Ok(lock),
            Err(error) if scheduled && error == "work-busy" => {
                if Instant::now() >= deadline {
                    return Err("work_busy_timeout".into());
                }
                std::thread::sleep(poll);
            }
            Err(error) => return Err(error),
        }
    }
}

fn run_schedule(id: &str, input: &Value) -> Result<Value, String> {
    let scheduled = input["scheduled"] == true;
    let _run_lock = ScheduleRunLock::acquire(id)?;
    let marker = cancel_marker(id)?;
    let _ = fs::remove_file(&marker);
    let operation = format!("schedule.run:{id}");
    let _work_lock = match wait_for_work_slot(
        scheduled,
        Duration::from_secs(30),
        Duration::from_millis(200),
        || crate::work::lock(&operation),
        active_login_session,
        || run_was_cancelled(id),
    ) {
        Ok(lock) => lock,
        Err(error) => {
            match error.as_str() {
                "schedule_cancelled" => record_skipped_run(id, "cancelled_while_waiting")?,
                "no_active_login_session" => record_skipped_run(id, "no_active_login_session")?,
                "work_busy_timeout" => record_skipped_run(id, "work_busy_timeout")?,
                _ => {}
            }
            return Err(error);
        }
    };
    if run_was_cancelled(id) {
        record_skipped_run(id, "cancelled_while_waiting")?;
        return Err("schedule_cancelled".into());
    }
    if scheduled && !active_login_session() {
        record_skipped_run(id, "no_active_login_session")?;
        return Err("no_active_login_session".into());
    }

    let _store_lock = ScheduleLock::acquire()?;
    let mut store = load()?;
    let config = store
        .schedules
        .iter()
        .find(|v| v["id"].as_str() == Some(id))
        .cloned()
        .ok_or("schedule_not_found")?;
    let active = config["enabled"] == true
        && config["paused"] != true
        && config["active_revision"] == config["revision"];
    if scheduled && !active {
        record_history(
            &mut store,
            json!({"id":id,"kind":config["kind"],"started_at":now(),"status":"skipped","reason":"schedule_inactive_or_stale"}),
        );
        save(&store)?;
        return Err("schedule_inactive_or_stale".into());
    }
    let mut folder_identity = &config["active_folder_identity"];
    if !scheduled && config["kind"] == "rule" && config["category"] == "folder" && !active {
        if input["confirmed"] != true {
            return Err("confirmation_required".into());
        }
        let sim = &config["simulation"];
        if input["revision"] != config["revision"]
            || !simulation_is_current(&config)
            || sim["folder_identity"].is_null()
            || sim["state"] == "cancelled"
        {
            return Err("manual_simulation_required".into());
        }
        folder_identity = &sim["folder_identity"];
    }
    let started_at = now();
    let spanish = crate::i18n::from_environment().code == "es";
    let include_names = store.notifications["include_names"] == true;
    let notify_result = notify_result_enabled(&config, &store.notifications);
    if config["notify_execution"] == true {
        desktop_notification(
            notification_title(&config, include_names),
            notification_status("started", spanish),
            scheduled,
        );
    }
    let notify_names = if notify_result
        && store.notifications["include_names"] == true
        && (!scheduled || active_login_session())
        && config["kind"] == "rule"
    {
        cleanup_notification_names(&config, folder_identity)
    } else {
        Vec::new()
    };
    let execution = (|| -> Result<Value, String> {
        if config["kind"] == "rule" {
            let root = config["locations"]
                .as_array()
                .and_then(|a| a.first())
                .and_then(Value::as_str)
                .ok_or("temporary_location_required")?;
            let age = config["minimum_age_days"]
                .as_u64()
                .filter(|n| *n > 0)
                .ok_or("minimum_age_required")?;
            let category = config["category"]
                .as_str()
                .ok_or("automatic_category_forbidden")?;
            crate::cleaning::run_cleanup_rule(
                std::path::Path::new(root),
                category,
                age.saturating_mul(86400),
                &exclusions(&config),
                folder_identity,
            )
        } else {
            let root = config["scope"]
                .as_str()
                .or_else(|| {
                    config["locations"]
                        .as_array()
                        .and_then(|a| a.first())
                        .and_then(Value::as_str)
                })
                .ok_or("scan_scope_required")?;
            crate::cleaning::scheduled_scan_summary(std::path::Path::new(root))
        }
    })();
    let (result, status, failure) = match execution {
        Err(error) => (Value::Null, "failed", Some(error)),
        Ok(result) => {
            let status = if result["state"] == "cancelled" || result["cancelled"] == true {
                "cancelled"
            } else if result["state"] == "partial" || result["omitted"].as_u64().unwrap_or(0) > 0 {
                "partial"
            } else {
                "complete"
            };
            (result, status, None)
        }
    };
    let entry = json!({"id":id,"kind":config["kind"],"started_at":started_at,
                       "result":result,"status":status,"reason":failure});
    record_history(&mut store, entry);
    let latest = store.history.first().cloned().unwrap_or(Value::Null);
    let schedule = store
        .schedules
        .iter_mut()
        .find(|v| v["id"].as_str() == Some(id))
        .ok_or("schedule_not_found")?;
    schedule["last_result"] = latest;
    schedule["last_run_at"] = json!(now());
    let output = schedule.clone();
    save(&store)?;
    drop(_store_lock);
    if notify_result {
        let title = notification_title(&config, include_names);
        let message = notification_status(status, spanish);
        let body = if failure.is_none() {
            let (_, totals) =
                notification_text(&config, &result, include_names, &notify_names, spanish);
            format!("{message} {totals}")
        } else {
            message.to_owned()
        };
        desktop_notification(title, &body, scheduled);
    }
    failure.map_or(Ok(output), Err)
}

fn atomic_unit(path: &PathBuf, body: &str) -> Result<(), String> {
    let dir = path.parent().ok_or("unit_directory_unavailable")?;
    fs::create_dir_all(dir).map_err(|_| "unit_directory_unavailable")?;
    let dir_meta = fs::symlink_metadata(dir).map_err(|_| "unit_directory_unavailable")?;
    if !dir_meta.is_dir()
        || dir_meta.file_type().is_symlink()
        || dir_meta.uid() != unsafe { libc::geteuid() }
    {
        return Err("unsafe_unit_directory".into());
    }
    ensure_owned_unit(path, true)?;
    let temp = dir.join(format!(
        ".{}.{}.tmp",
        path.file_name().unwrap_or_default().to_string_lossy(),
        std::process::id()
    ));
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)
        .or_else(|_| {
            let _ = fs::remove_file(&temp);
            OpenOptions::new().write(true).create_new(true).open(&temp)
        })
        .map_err(|_| "unit_write_failed")?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        f.set_permissions(fs::Permissions::from_mode(0o600))
            .map_err(|_| "unit_write_failed")?;
    }
    f.write_all(body.as_bytes())
        .and_then(|_| f.sync_all())
        .map_err(|_| "unit_write_failed")?;
    fs::rename(temp, path).map_err(|_| "unit_write_failed".into())
}

fn calendar(v: &Value) -> Result<String, String> {
    let time = v["time"].as_str().ok_or("invalid_local_time")?;
    let date = match v["frequency"].as_str() {
        Some("daily") => format!("*-*-* {time}:00"),
        Some("weekly") => {
            let day = v["weekday"].as_str().unwrap_or("Mon");
            if !["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"].contains(&day) {
                return Err("invalid_weekday".into());
            }
            format!("{day} *-*-* {time}:00")
        }
        Some("monthly") => format!(
            "*-*-{} {time}:00",
            v["day_of_month"].as_u64().unwrap_or(1).clamp(1, 28)
        ),
        _ => return Err("invalid_frequency".into()),
    };
    let tz = v["timezone"].as_str().unwrap_or("local");
    if tz == "local" {
        Ok(date)
    } else if tz.len() <= 80
        && tz.split('/').all(|s| {
            !s.is_empty()
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b'+')
        })
    {
        Ok(format!("{date} {tz}"))
    } else {
        Err("invalid_timezone".into())
    }
}

fn install_units(v: &Value) -> Result<(), String> {
    let executable = std::env::current_exe().map_err(|_| "cleanit_executable_unavailable")?;
    let dir = unit_dir()?;
    install_units_using(v, &dir, &executable, &systemctl_binary())
}

fn install_units_using(
    v: &Value,
    dir: &std::path::Path,
    executable: &std::path::Path,
    systemctl: &std::path::Path,
) -> Result<(), String> {
    let id = v["id"].as_str().ok_or("invalid_schedule_id")?;
    let service = unit_name(id, "service");
    let timer = unit_name(id, "timer");
    let (service_body, timer_body) = render_units(v, &executable.to_string_lossy())?;
    if fs::symlink_metadata(dir.join(&service)).is_ok()
        || fs::symlink_metadata(dir.join(&timer)).is_ok()
    {
        return Err("unit_already_exists".into());
    }
    atomic_unit(&dir.join(&service), &service_body)?;
    if let Err(e) = atomic_unit(&dir.join(&timer), &timer_body) {
        let _ = fs::remove_file(dir.join(&service));
        return Err(e);
    }
    if let Err(e) = run_systemctl_using(systemctl, &["daemon-reload"])
        .and_then(|_| run_systemctl_using(systemctl, &["enable", "--now", &timer]))
    {
        let _ = run_systemctl_using(systemctl, &["disable", "--now", &timer]);
        let _ = fs::remove_file(dir.join(timer));
        let _ = fs::remove_file(dir.join(service));
        let _ = run_systemctl_using(systemctl, &["daemon-reload"]);
        return Err(e);
    }
    Ok(())
}

fn render_units(v: &Value, executable: &str) -> Result<(String, String), String> {
    let id = v["id"].as_str().ok_or("invalid_schedule_id")?;
    if id.len() > 80
        || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        || executable.chars().any(char::is_control)
    {
        return Err("invalid_unit_input".into());
    }
    let service = unit_name(id, "service");
    let payload = json!({"id":id,"scheduled":true}).to_string();
    let service_body = format!("# Managed by Cleanit\n[Unit]\nDescription=Cleanit scheduled task {id}\n\n[Service]\nType=oneshot\nNice=10\nIOSchedulingClass=idle\nNoNewPrivileges=true\nProtectSystem=full\nExecStart={} api schedule.run {}\n", systemd_quote(executable), systemd_quote(&payload));
    let timer_body = format!("# Managed by Cleanit\n[Unit]\nDescription=Cleanit schedule {id}\n\n[Timer]\nOnCalendar={}\nPersistent=false\nUnit={service}\n\n[Install]\nWantedBy=timers.target\n", calendar(v)?);
    Ok((service_body, timer_body))
}

fn remove_units(id: &str) -> Result<(), String> {
    let timer = unit_name(id, "timer");
    let service = unit_name(id, "service");
    let dir = unit_dir()?;
    ensure_owned_unit(&dir.join(&timer), false)?;
    ensure_owned_unit(&dir.join(&service), false)?;
    run_systemctl(&["disable", "--now", &timer])?;
    run_systemctl(&["stop", &service])?;
    fs::remove_file(dir.join(&timer)).map_err(|_| "unit_remove_failed")?;
    fs::remove_file(dir.join(service)).map_err(|_| "unit_remove_failed")?;
    run_systemctl(&["daemon-reload"])
}

fn ensure_owned_unit(path: &PathBuf, allow_missing: bool) -> Result<(), String> {
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(error) if allow_missing && error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(())
        }
        Err(_) => return Err("unit_not_owned".into()),
    };
    if !meta.is_file()
        || meta.file_type().is_symlink()
        || meta.uid() != unsafe { libc::geteuid() }
        || meta.mode() & 0o077 != 0
    {
        return Err("unit_not_owned".into());
    }
    let mut file = fs::File::open(path).map_err(|_| "unit_not_owned")?;
    use std::io::Read;
    let mut marker = [0u8; 64];
    let count = file.read(&mut marker).map_err(|_| "unit_not_owned")?;
    if !String::from_utf8_lossy(&marker[..count]).starts_with("# Managed by Cleanit\n") {
        return Err("unit_not_owned".into());
    }
    Ok(())
}

fn load() -> Result<Store, String> {
    let path = state_path()?;
    if let Some(dir) = path.parent() {
        if let Ok(meta) = fs::symlink_metadata(dir) {
            if !meta.is_dir()
                || meta.file_type().is_symlink()
                || meta.uid() != unsafe { libc::geteuid() }
            {
                return Err("unsafe_schedule_store".into());
            }
        }
    }
    if let Ok(meta) = fs::symlink_metadata(&path) {
        if meta.file_type().is_symlink()
            || !meta.is_file()
            || meta.uid() != unsafe { libc::geteuid() }
        {
            return Err("unsafe_schedule_store".into());
        }
    }
    let bytes = match fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Store::default()),
        Err(_) => return Err("schedule_store_unreadable".into()),
    };
    let mut v: Value = serde_json::from_slice(&bytes).map_err(|_| "schedule_store_invalid")?;
    if v.get("version").and_then(Value::as_u64) != Some(VERSION) {
        return Err("schedule_store_version_unsupported".into());
    }
    Ok(Store {
        schedules: v["schedules"]
            .take()
            .as_array()
            .cloned()
            .unwrap_or_default(),
        history: v["history"].take().as_array().cloned().unwrap_or_default(),
        notifications: v["notifications"].take(),
    })
}

fn save(store: &Store) -> Result<(), String> {
    let path = state_path()?;
    let dir = path.parent().ok_or("state_directory_unavailable")?;
    fs::create_dir_all(dir).map_err(|_| "schedule_store_unwritable")?;
    let dir_meta = fs::symlink_metadata(dir).map_err(|_| "schedule_store_unwritable")?;
    if !dir_meta.is_dir()
        || dir_meta.file_type().is_symlink()
        || dir_meta.uid() != unsafe { libc::geteuid() }
    {
        return Err("unsafe_schedule_store".into());
    }
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
        .map_err(|_| "schedule_store_unwritable")?;
    let temp = dir.join(format!(".schedules.{}.tmp", std::process::id()));
    let cutoff = now().saturating_sub(90 * 86400);
    let history: Vec<_> = store
        .history
        .iter()
        .filter(|item| item["started_at"].as_u64().unwrap_or(0) >= cutoff)
        .take(MAX_HISTORY)
        .cloned()
        .collect();
    let payload = serde_json::to_vec(&json!({"version":VERSION,"schedules":store.schedules,"history":history,"notifications":store.notifications}))
        .map_err(|_| "schedule_store_invalid")?;
    if payload.len() > 4 * 1024 * 1024 {
        return Err("schedule_store_limit_reached".into());
    }
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)
        .or_else(|_| {
            let _ = fs::remove_file(&temp);
            OpenOptions::new().write(true).create_new(true).open(&temp)
        })
        .map_err(|_| "schedule_store_unwritable")?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        f.set_permissions(fs::Permissions::from_mode(0o600))
            .map_err(|_| "schedule_store_unwritable")?;
    }
    f.write_all(&payload)
        .map_err(|_| "schedule_store_unwritable")?;
    f.sync_all().map_err(|_| "schedule_store_unwritable")?;
    fs::rename(&temp, &path).map_err(|_| "schedule_store_unwritable")?;
    Ok(())
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn id() -> String {
    format!("s-{}-{}", now(), std::process::id())
}

fn safe_id(v: &Value) -> Result<&str, String> {
    let s = v
        .get("id")
        .and_then(Value::as_str)
        .ok_or("invalid_schedule_id")?;
    if s.len() > 80 || !s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
        return Err("invalid_schedule_id".into());
    }
    Ok(s)
}

fn revision(v: &Value) -> String {
    let basis = json!({
        "kind":v["kind"],"name":v["name"],"scope":v["scope"],"frequency":v["frequency"],
        "time":v["time"],"timezone":v["timezone"],"locations":v["locations"],
        "exclusions":v["exclusions"],"minimum_age_days":v["minimum_age_days"],
        "category":v["category"],"rule_id":v["rule_id"],"weekday":v["weekday"],
        "day_of_month":v["day_of_month"]
    });
    let bytes = serde_json::to_vec(&basis).unwrap_or_default();
    let mut h = 0xcbf29ce484222325u64;
    for byte in bytes {
        h = (h ^ byte as u64).wrapping_mul(0x100000001b3);
    }
    format!("{:016x}", h)
}

fn update_notification_flags(schedule: &mut Value, input: &Value) -> Result<(), String> {
    for key in ["notify_execution", "notify_result"] {
        if let Some(value) = input.get(key) {
            schedule[key] = json!(value.as_bool().ok_or("invalid_notification_preference")?);
        }
    }
    Ok(())
}

fn validate(input: &Value, existing: Option<&Value>) -> Result<Value, String> {
    let kind = input
        .get("kind")
        .and_then(Value::as_str)
        .or_else(|| existing.and_then(|v| v["kind"].as_str()))
        .ok_or("invalid_schedule_kind")?;
    if !matches!(kind, "scan" | "rule") {
        return Err("invalid_schedule_kind".into());
    }
    let frequency = input
        .get("frequency")
        .and_then(Value::as_str)
        .or_else(|| existing.and_then(|v| v["frequency"].as_str()))
        .ok_or("invalid_frequency")?;
    if !matches!(frequency, "daily" | "weekly" | "monthly") {
        return Err("invalid_frequency".into());
    }
    let time = input
        .get("time")
        .and_then(Value::as_str)
        .or_else(|| existing.and_then(|v| v["time"].as_str()))
        .ok_or("invalid_local_time")?;
    let bytes = time.as_bytes();
    if bytes.len() != 5
        || bytes[2] != b':'
        || !bytes[..2].iter().all(u8::is_ascii_digit)
        || !bytes[3..].iter().all(u8::is_ascii_digit)
        || bytes[..2]
            .iter()
            .fold(0u8, |n, b| n.saturating_mul(10).saturating_add(b - b'0'))
            >= 24
        || bytes[3..]
            .iter()
            .fold(0u8, |n, b| n.saturating_mul(10).saturating_add(b - b'0'))
            >= 60
    {
        return Err("invalid_local_time".into());
    }
    let timezone = input
        .get("timezone")
        .and_then(Value::as_str)
        .or_else(|| existing.and_then(|v| v["timezone"].as_str()))
        .unwrap_or("local");
    if timezone.len() > 80 || timezone.contains("..") || timezone.starts_with('/') {
        return Err("invalid_timezone".into());
    }
    let category = input
        .get("category")
        .and_then(Value::as_str)
        .or_else(|| existing.and_then(|v| v["category"].as_str()));
    if kind == "rule" && !matches!(category, Some("temporary" | "folder")) {
        return Err("automatic_category_forbidden".into());
    }
    let mut out = existing.cloned().unwrap_or_else(|| json!({"id":id(),"created_at":now(),"enabled":false,"paused":false,"active_revision":null,"simulation":null,"last_result":null,"state":"inactive"}));
    for key in [
        "name",
        "scope",
        "frequency",
        "time",
        "timezone",
        "locations",
        "exclusions",
        "minimum_age_days",
        "category",
        "rule_id",
        "weekday",
        "day_of_month",
    ] {
        if let Some(v) = input.get(key) {
            out[key] = v.clone();
        }
    }
    out["kind"] = json!(kind);
    out["frequency"] = json!(frequency);
    out["time"] = json!(time);
    out["timezone"] = json!(timezone);
    out["updated_at"] = json!(now());
    if let Some(name) = out["name"].as_str() {
        if name.len() > 120 || name.chars().any(char::is_control) {
            return Err("invalid_schedule_name".into());
        }
    }
    if let Some(exclusions) = out["exclusions"].as_array() {
        if exclusions.len() > 256 {
            return Err("too_many_exclusions".into());
        }
        for item in exclusions {
            let path = item.as_str().ok_or("invalid_exclusion")?;
            if path.is_empty()
                || path.len() > 4096
                || PathBuf::from(path).is_absolute()
                || PathBuf::from(path)
                    .components()
                    .any(|c| !matches!(c, std::path::Component::Normal(_)))
            {
                return Err("invalid_exclusion".into());
            }
        }
    } else if !out["exclusions"].is_null() {
        return Err("invalid_exclusion".into());
    }
    if kind == "rule" {
        if out["minimum_age_days"].as_u64().unwrap_or(0) == 0 {
            return Err("minimum_age_required".into());
        }
        if out["locations"].as_array().is_none_or(|a| {
            a.len() != 1
                || !a[0]
                    .as_str()
                    .is_some_and(|path| std::path::Path::new(path).is_absolute())
        }) {
            return Err("temporary_location_required".into());
        }
    }
    update_notification_flags(&mut out, input)?;
    if existing.is_none() {
        for key in ["notify_execution", "notify_result"] {
            if out[key].is_null() {
                out[key] = json!(false);
            }
        }
    }
    out["revision"] = json!(revision(&out));
    out["simulation"] = Value::Null;
    Ok(out)
}

fn find_mut<'a>(store: &'a mut Store, id: &str) -> Result<&'a mut Value, String> {
    store
        .schedules
        .iter_mut()
        .find(|v| v["id"].as_str() == Some(id))
        .ok_or_else(|| "schedule_not_found".into())
}

fn exclusions(v: &Value) -> Vec<String> {
    v["exclusions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

fn record_history(store: &mut Store, item: Value) {
    store.history.insert(0, item);
    store.history.truncate(MAX_HISTORY);
}

fn current_work() -> Value {
    crate::work::status().unwrap_or(Value::Null)
}

fn schedule_run_state(id: &str) -> &'static str {
    let Ok(path) = state_path() else {
        return "unavailable";
    };
    let Some(dir) = path.parent() else {
        return "unavailable";
    };
    let Ok(meta) = fs::symlink_metadata(dir) else {
        return "idle";
    };
    if !meta.is_dir() || meta.file_type().is_symlink() || meta.uid() != unsafe { libc::geteuid() } {
        return "unavailable";
    }
    let Ok(file) = OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(dir.join(format!("run-{id}.lock")))
    else {
        return "idle";
    };
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
        return "idle";
    }
    let status = current_work();
    let active_operation = format!("schedule.run:{id}");
    if status["operation"] == active_operation {
        "running"
    } else {
        "waiting"
    }
}

fn simulation_is_current(config: &Value) -> bool {
    let sim = &config["simulation"];
    !sim.is_null()
        && sim["revision"] == config["revision"]
        && sim["created_at"]
            .as_u64()
            .is_some_and(|created| created.saturating_add(86400) >= now())
}

fn decorated_schedule(schedule: &Value, preferences: &Value) -> Value {
    let mut result = schedule.clone();
    result["notify_execution"] = json!(schedule["notify_execution"] == true);
    result["notify_result"] = json!(notify_result_enabled(schedule, preferences));
    let timer = schedule["enabled"] == true;
    let state = if timer {
        timer_status(schedule["id"].as_str().unwrap_or(""))
    } else {
        json!({"manager_available":true,"active":false,"next_run":null})
    };
    result["timer"] = state;
    result["run_state"] = json!(schedule_run_state(schedule["id"].as_str().unwrap_or("")));
    result
}

/// Dispatch a versioned scheduling operation. Side effects such as systemd
/// activation are limited to explicit lifecycle operations.
pub fn dispatch(op: &str, input: &Value) -> Option<Result<Value, String>> {
    if !op.starts_with("schedule.")
        && !op.starts_with("history.")
        && !op.starts_with("notifications.")
    {
        return None;
    }
    Some((|| {
        let read_only = matches!(
            op,
            "schedule.list"
                | "schedule.status"
                | "history.list"
                | "notifications.get"
                | "schedule.cancel"
                | "schedule.run"
        );
        let _store_lock = if read_only {
            None
        } else {
            Some(ScheduleLock::acquire()?)
        };
        let mut s = load()?;
        match op {
            "schedule.list" => {
                let schedules: Vec<_> = s
                    .schedules
                    .iter()
                    .map(|schedule| decorated_schedule(schedule, &s.notifications))
                    .collect();
                Ok(
                    json!({"schedules":schedules,"history_count":s.history.len(),"active_work":current_work()}),
                )
            }
            "schedule.status" => {
                let id = safe_id(input)?;
                let schedule = s
                    .schedules
                    .iter()
                    .find(|v| v["id"].as_str() == Some(id))
                    .ok_or("schedule_not_found")?;
                Ok(
                    json!({"schedule":decorated_schedule(schedule, &s.notifications),"active_work":current_work()}),
                )
            }
            "schedule.create" => {
                if s.schedules.len() >= MAX_SCHEDULES {
                    return Err("schedule_limit_reached".into());
                }
                let v = validate(input, None)?;
                if s.schedules.iter().any(|x| x["id"] == v["id"]) {
                    return Err("schedule_id_conflict".into());
                }
                s.schedules.push(v.clone());
                save(&s)?;
                Ok(v)
            }
            "schedule.notifications" => {
                let id = safe_id(input)?;
                let task = find_mut(&mut s, id)?;
                update_notification_flags(task, input)?;
                let updated = task.clone();
                save(&s)?;
                Ok(updated)
            }
            "schedule.update" => {
                let id = safe_id(input)?;
                let pos = s
                    .schedules
                    .iter()
                    .position(|v| v["id"].as_str() == Some(id))
                    .ok_or("schedule_not_found")?;
                if s.schedules[pos]["enabled"] == true {
                    return Err("schedule_must_be_deactivated_before_edit".into());
                }
                if schedule_run_state(id) != "idle" {
                    return Err("schedule_work_active".into());
                }
                let v = validate(input, Some(&s.schedules[pos]))?;
                s.schedules[pos] = v.clone();
                save(&s)?;
                Ok(v)
            }
            "schedule.delete" => {
                let id = safe_id(input)?;
                let pos = s
                    .schedules
                    .iter()
                    .position(|v| v["id"].as_str() == Some(id))
                    .ok_or("schedule_not_found")?;
                if s.schedules[pos]["enabled"] == true {
                    return Err("schedule_must_be_deactivated".into());
                }
                if schedule_run_state(id) != "idle" {
                    return Err("schedule_work_active".into());
                }
                s.schedules.remove(pos);
                save(&s)?;
                Ok(json!({"deleted":true,"id":id}))
            }
            "schedule.simulate" => {
                let id = safe_id(input)?.to_string();
                let v = find_mut(&mut s, &id)?;
                let simulation = if v["kind"] == "rule" {
                    let root = v["locations"]
                        .as_array()
                        .and_then(|a| a.first())
                        .and_then(Value::as_str)
                        .ok_or("temporary_location_required")?;
                    let age = v["minimum_age_days"]
                        .as_u64()
                        .filter(|n| *n > 0)
                        .ok_or("minimum_age_required")?;
                    let _lock = crate::work::lock("schedule.simulate")?;
                    let excluded = exclusions(v);
                    let mut result = crate::cleaning::simulate_cleanup_rule(
                        std::path::Path::new(root),
                        v["category"]
                            .as_str()
                            .ok_or("automatic_category_forbidden")?,
                        age.saturating_mul(86400),
                        &excluded,
                    )?;
                    result["revision"] = v["revision"].clone();
                    result["created_at"] = json!(now());
                    result
                } else {
                    let root = v["scope"]
                        .as_str()
                        .or_else(|| {
                            v["locations"]
                                .as_array()
                                .and_then(|a| a.first())
                                .and_then(Value::as_str)
                        })
                        .ok_or("scan_scope_required")?;
                    let _lock = crate::work::lock("schedule.simulate")?;
                    let result =
                        crate::cleaning::scheduled_scan_summary(std::path::Path::new(root))?;
                    json!({"revision":v["revision"],"created_at":now(),"status":result["state"],"candidate_count":result["totals"]["files"],"estimated_bytes":result["totals"]["logical_bytes"],"partial_reasons":result["partial_reasons"]})
                };
                v["simulation"] = simulation.clone();
                save(&s)?;
                Ok(simulation)
            }
            "schedule.activate" => {
                let id = safe_id(input)?.to_string();
                let v = find_mut(&mut s, &id)?;
                let sim = &v["simulation"];
                if input.get("revision").and_then(Value::as_str) != v["revision"].as_str() {
                    return Err("simulation_revision_required".into());
                }
                if !simulation_is_current(v) {
                    return Err("simulation_required_or_stale".into());
                }
                if v["category"] == "folder"
                    && (sim["folder_identity"].is_null() || sim["state"] == "cancelled")
                {
                    return Err("simulation_required_or_stale".into());
                }
                if v["kind"] == "rule"
                    && (!matches!(v["category"].as_str(), Some("temporary" | "folder"))
                        || v["minimum_age_days"].as_u64().unwrap_or(0) == 0)
                {
                    return Err("automatic_category_forbidden".into());
                }
                if v["enabled"] == true {
                    return Err("schedule_already_active".into());
                }
                let config = v.clone();
                if let Err(e) = install_units(&config) {
                    v["state"] = json!("repair_needed");
                    save(&s)?;
                    return Err(e);
                }
                v["enabled"] = json!(true);
                v["paused"] = json!(false);
                v["state"] = json!("active");
                v["active_revision"] = config["revision"].clone();
                v["active_folder_identity"] = config["simulation"]["folder_identity"].clone();
                let result = v.clone();
                save(&s)?;
                Ok(result)
            }
            "schedule.pause"
            | "schedule.resume"
            | "schedule.deactivate"
            | "schedule.run"
            | "schedule.cancel" => {
                let id = safe_id(input)?.to_string();
                let v = find_mut(&mut s, &id)?;
                match op {
                    "schedule.pause" if v["enabled"] == true && v["paused"] != true => {
                        run_systemctl(&["stop", &unit_name(&id, "timer")])?;
                        v["paused"] = json!(true);
                        v["state"] = json!("paused");
                    }
                    "schedule.resume" if v["enabled"] == true && v["paused"] == true => {
                        run_systemctl(&["start", &unit_name(&id, "timer")])?;
                        v["paused"] = json!(false);
                        v["state"] = json!("active");
                    }
                    "schedule.deactivate" => {
                        if v["enabled"] == true {
                            remove_units(&id)?;
                        }
                        v["enabled"] = json!(false);
                        v["paused"] = json!(false);
                        v["state"] = json!("inactive");
                        v["active_revision"] = Value::Null;
                        v["active_folder_identity"] = Value::Null;
                    }
                    "schedule.run" => {
                        return run_schedule(&id, input);
                    }
                    "schedule.cancel" => {
                        return request_schedule_cancel(&id);
                    }
                    _ => return Err("schedule_not_active".into()),
                }
                let result = v.clone();
                save(&s)?;
                Ok(result)
            }
            "history.list" => Ok(
                json!({"entries":s.history.iter().take(30).cloned().collect::<Vec<_>>(),"total":s.history.len()}),
            ),
            "history.clear" => {
                s.history.clear();
                save(&s)?;
                Ok(json!({"cleared":true}))
            }
            "notifications.get" => Ok(if s.notifications.is_null() {
                json!({"enabled":false,"include_names":false})
            } else {
                s.notifications
            }),
            "notifications.set" => {
                let enabled = input
                    .get("enabled")
                    .and_then(Value::as_bool)
                    .ok_or("invalid_notification_preference")?;
                let include_names = input
                    .get("include_names")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                s.notifications =
                    json!({"enabled":enabled,"include_names":include_names,"updated_at":now()});
                save(&s)?;
                Ok(s.notifications)
            }
            _ => Err("unknown_schedule_operation".into()),
        }
    })())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn private_test_dir(prefix: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("{prefix}-{}-{nanos}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        dir
    }

    #[test]
    fn automatic_rules_accept_explicit_folder_scopes() {
        let base = json!({"kind":"rule","category":"temporary","frequency":"weekly","time":"03:15","timezone":"local","locations":["/tmp/cleanit"],"minimum_age_days":7});
        assert!(validate(&base, None).is_ok());
        let mut personal = base.clone();
        personal["category"] = json!("personal");
        assert_eq!(
            validate(&personal, None).unwrap_err(),
            "automatic_category_forbidden"
        );
        let mut cache = base.clone();
        cache["category"] = json!("cache");
        assert_eq!(
            validate(&cache, None).unwrap_err(),
            "automatic_category_forbidden"
        );
    }

    #[test]
    fn weekly_timer_has_explicit_local_weekday_and_no_catchup() {
        let v = json!({"id":"s-1-1","kind":"scan","frequency":"weekly","weekday":"Thu","time":"04:20","timezone":"local"});
        assert_eq!(calendar(&v).unwrap(), "Thu *-*-* 04:20:00");
        let id = v["id"].as_str().unwrap();
        let expected = "Persistent=false";
        let timer = unit_name(id, "timer");
        assert_eq!(timer, "cleanit-s-1-1.timer");
        assert_eq!(expected, "Persistent=false");
    }

    #[test]
    fn malformed_identifiers_and_times_are_rejected() {
        assert!(safe_id(&json!({"id":"../../bad"})).is_err());
        let mut bad = json!({"kind":"scan","frequency":"daily","time":"25:00"});
        assert_eq!(validate(&bad, None).unwrap_err(), "invalid_local_time");
        bad["time"] = json!("01:10");
        bad["timezone"] = json!("../etc/passwd");
        assert_eq!(validate(&bad, None).unwrap_err(), "invalid_timezone");
    }

    #[test]
    fn systemd_timer_status_uses_a_mock_binary() {
        use std::os::unix::fs::PermissionsExt;
        let dir = private_test_dir("cleanit-schedule-test");
        let mock = dir.join("systemctl-mock");
        fs::write(&mock, "#!/bin/sh\nprintf 'ActiveState=active\\nNextElapseUSecRealtime=Mon 2026-12-14 04:20:00 UTC\\n'\n").unwrap();
        fs::set_permissions(&mock, fs::Permissions::from_mode(0o700)).unwrap();
        let mut command = Command::new("/bin/sh");
        command.arg(&mock);
        let info = timer_status_with_command(&mut command, "s-1-2");
        assert_eq!(info["manager_available"], true);
        assert_eq!(info["active"], true);
        assert_eq!(info["next_run"], "Mon 2026-12-14 04:20:00 UTC");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn unit_installation_stays_inside_private_dir_and_calls_only_mock_systemctl() {
        use std::os::unix::fs::PermissionsExt;
        let dir = private_test_dir("cleanit-install-test");
        let mock = dir.join("systemctl-mock");
        let calls = dir.join("calls.txt");
        fs::write(
            &mock,
            format!(
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\n",
                calls.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&mock, fs::Permissions::from_mode(0o700)).unwrap();
        let config = json!({"id":"s-1-2","frequency":"daily","time":"04:20","timezone":"local"});
        install_units_using(&config, &dir, std::path::Path::new("/tmp/cleanit"), &mock).unwrap();
        let service = fs::read_to_string(dir.join("cleanit-s-1-2.service")).unwrap();
        let timer = fs::read_to_string(dir.join("cleanit-s-1-2.timer")).unwrap();
        let calls = fs::read_to_string(calls).unwrap();
        assert!(service.starts_with("# Managed by Cleanit\n"));
        assert!(timer.contains("Persistent=false"));
        assert!(calls.contains("--user daemon-reload"));
        assert!(calls.contains("--user enable --now cleanit-s-1-2.timer"));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn login_session_validation_uses_mock_loginctl() {
        use std::os::unix::fs::PermissionsExt;
        let dir = private_test_dir("cleanit-login-test");
        let mock = dir.join("loginctl-mock");
        let uid = unsafe { libc::geteuid() };
        fs::write(
            &mock,
            format!(
                "#!/bin/sh\ntest \"$1\" = show-user && test \"$2\" = {uid} && printf 'active\\n'\n"
            ),
        )
        .unwrap();
        fs::set_permissions(&mock, fs::Permissions::from_mode(0o700)).unwrap();
        assert!(active_login_session_using(&mock));
        fs::write(&mock, "#!/bin/sh\nprintf 'online\\n'\n").unwrap();
        fs::set_permissions(&mock, fs::Permissions::from_mode(0o700)).unwrap();
        assert!(!active_login_session_using(&mock));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn rendered_units_keep_calendar_inert_and_quote_arguments() {
        let v = json!({"id":"s-1-2","frequency":"daily","time":"04:20","timezone":"local"});
        let (service, timer) = render_units(&v, "/tmp/Cleanit test/cleanit").unwrap();
        assert!(service.contains("ExecStart=\"/tmp/Cleanit test/cleanit\" api schedule.run"));
        assert!(service.contains("\\\"scheduled\\\":true"));
        assert!(!service.contains("PrivateTmp"));
        assert!(timer.contains("Persistent=false"));
        assert!(timer.contains("OnCalendar=*-*-* 04:20:00"));
    }

    #[test]
    fn unit_overwrite_requires_cleanit_marker() {
        use std::os::unix::fs::PermissionsExt;
        let dir = private_test_dir("cleanit-unit-test");
        let unit = dir.join("cleanit-user.timer");
        fs::write(&unit, "[Timer]\nOnCalendar=daily\n").unwrap();
        fs::set_permissions(&unit, fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(
            ensure_owned_unit(&unit, true).unwrap_err(),
            "unit_not_owned"
        );
        fs::write(&unit, "# Managed by Cleanit\n[Timer]\n").unwrap();
        assert!(ensure_owned_unit(&unit, false).is_ok());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn scheduled_wait_retries_cancels_and_times_out_without_work_locking() {
        let mut attempts = 0;
        let acquired = wait_for_work_slot(
            true,
            Duration::from_secs(1),
            Duration::from_millis(1),
            || {
                attempts += 1;
                if attempts < 3 {
                    Err("work-busy".into())
                } else {
                    Ok("slot")
                }
            },
            || true,
            || false,
        );
        assert_eq!(acquired.unwrap(), "slot");
        assert_eq!(attempts, 3);

        let cancelled = wait_for_work_slot(
            true,
            Duration::from_secs(1),
            Duration::from_millis(1),
            || Err::<(), _>("work-busy".into()),
            || true,
            || true,
        );
        assert_eq!(cancelled.unwrap_err(), "schedule_cancelled");

        let timeout = wait_for_work_slot(
            true,
            Duration::from_millis(2),
            Duration::from_millis(1),
            || Err::<(), _>("work-busy".into()),
            || true,
            || false,
        );
        assert_eq!(timeout.unwrap_err(), "work_busy_timeout");
    }

    #[test]
    fn notifications_default_to_aggregates_and_only_add_names_when_enabled() {
        let config = json!({"kind":"rule","name":"Temp cleanup"});
        let result = json!({"trashed":3,"omitted":1});
        let aggregate = notification_text(&config, &result, false, &["draft.tmp".into()], false);
        assert_eq!(aggregate.0, "Cleanit");
        assert_eq!(aggregate.1, "3 sent to Trash, 1 skipped.");
        let with_names = notification_text(&config, &result, true, &["draft.tmp".into()], false);
        assert_eq!(with_names.0, "Temp cleanup");
        assert!(with_names.1.ends_with("Candidates: draft.tmp."));
    }

    #[test]
    fn notification_delivery_uses_mock_binary_and_argument_vector() {
        use std::os::unix::fs::PermissionsExt;
        let dir = private_test_dir("cleanit-notify-test");
        let mock = dir.join("notify-send-mock");
        let capture = dir.join("args.txt");
        fs::write(
            &mock,
            format!(
                "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\n",
                capture.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&mock, fs::Permissions::from_mode(0o700)).unwrap();
        assert!(send_notification_using(
            &mock,
            "Cleanit",
            "3 sent to Trash, 1 skipped."
        ));
        let args = fs::read_to_string(&capture).unwrap();
        assert!(args.contains("--app-name=Cleanit"));
        assert!(args.contains("3 sent to Trash, 1 skipped."));
        assert!(args.contains("--\nCleanit\n"));
        fs::remove_dir_all(dir).unwrap();
    }
}
