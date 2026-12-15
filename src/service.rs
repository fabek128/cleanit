//! Install and control the user service independently of the Cleanit window.

use crate::{systemd, tray, work};
use serde_json::{json, Value};
use std::fs::{self, File, OpenOptions};
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;

const UNIT: &str = "cleanit.service";
const QUICKSHELL: &str = "quickshell";
const SYSTEMD_RUN: &str = "systemd-run";

#[derive(Default)]
struct State {
    available: bool,
    installed: bool,
    managed: bool,
    enabled: bool,
    active: bool,
}

impl State {
    fn value(&self) -> Value {
        json!({
            "available": self.available, "installed": self.installed,
            "managed": self.managed, "enabled": self.enabled, "active": self.active,
        })
    }
}

pub(crate) fn dispatch(operation: &str, input: &Value) -> Option<Result<Value, String>> {
    match operation {
        "service.status" => {
            Some(unit_path().map(|unit| status(&systemd::systemctl_binary(), &unit).value()))
        }
        "service.set" => Some(configure(input)),
        _ => None,
    }
}

fn unit_path() -> Result<PathBuf, String> {
    Ok(systemd::unit_dir()?.join(UNIT))
}

fn status(ctl: &Path, unit: &Path) -> State {
    let output = Command::new(ctl)
        .args(["--user", "--no-pager", "show"])
        .arg("--property=LoadState,FragmentPath,UnitFileState,ActiveState")
        .arg(UNIT)
        .output();
    let Ok(output) = output else {
        return State::default();
    };
    let output = String::from_utf8_lossy(&output.stdout);
    let property = |name| {
        output
            .lines()
            .filter_map(|line| line.split_once('='))
            .find_map(|(key, value)| (key == name).then_some(value))
            .unwrap_or("")
    };
    let load = property("LoadState");
    let managed = systemd::ensure_owned_unit(unit, false).is_ok()
        && (load == "not-found"
            || fs::canonicalize(unit)
                .is_ok_and(|path| path == Path::new(property("FragmentPath"))));
    State {
        available: !load.is_empty(),
        installed: managed || (!load.is_empty() && load != "not-found"),
        managed,
        enabled: matches!(property("UnitFileState"), "enabled" | "enabled-runtime"),
        active: property("ActiveState") == "active",
    }
}

fn service_lock() -> Result<File, String> {
    let path = work::directory()?.join("service.lock");
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
        .map_err(|_| "service_lock_failed")?;
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        return Err("service_lock_failed".into());
    }
    Ok(file)
}

fn configure(input: &Value) -> Result<Value, String> {
    let enabled = input["enabled"].as_bool().ok_or("invalid_parameter")?;
    let _lock = service_lock()?;
    let unit = unit_path()?;
    let ctl = systemd::systemctl_binary();
    let executable = std::env::current_exe().map_err(|_| "cleanit_executable_unavailable")?;
    let shell = input["shell"].as_str().map(Path::new);
    configure_using(&ctl, &unit, &executable, shell, enabled).map(|state| state.value())
}

fn configure_using(
    ctl: &Path,
    unit: &Path,
    executable: &Path,
    shell: Option<&Path>,
    enabled: bool,
) -> Result<State, String> {
    let before = status(ctl, unit);
    if !before.available {
        return Err("user_systemd_unavailable".into());
    }
    systemd::ensure_owned_unit(unit, true)?;
    if before.installed && !before.managed {
        return Err("unit_not_owned".into());
    }
    let run = |args: &[&str]| systemd::run_systemctl_using(ctl, args);
    if !enabled {
        if before.installed && (before.enabled || before.active) {
            run(&["disable", "--now", UNIT])?;
        }
        let after = status(ctl, unit);
        return if after.available && !after.enabled && !after.active {
            Ok(after)
        } else {
            Err("user_systemd_operation_failed".into())
        };
    }

    if !before.installed {
        let shell = shell_path(shell.ok_or("service_shell_unavailable")?)?;
        let body = render_unit(executable, &shell)?;
        systemd::atomic_unit(unit, &body)?;
    }
    // Reload also recovers a previously written unit that the manager has not loaded yet.
    run(&["daemon-reload"])?;
    let result = run(&["enable", "--now", UNIT]).and_then(|()| {
        let after = status(ctl, unit);
        if after.enabled && after.active && after.managed {
            Ok(after)
        } else {
            Err("user_systemd_operation_failed".into())
        }
    });
    if result.is_err() && !before.enabled {
        let mut rollback = vec!["disable"];
        if !before.active {
            rollback.push("--now");
        }
        rollback.push(UNIT);
        let _ = run(&rollback);
    }
    result
}

fn shell_path(path: &Path) -> Result<PathBuf, String> {
    if !path.is_absolute() || !path.is_file() {
        return Err("service_shell_unavailable".into());
    }
    path.canonicalize()
        .map_err(|_| "service_shell_unavailable".into())
}

fn render_unit(executable: &Path, shell: &Path) -> Result<String, String> {
    let quote = |path: &Path| {
        path.to_str()
            .filter(|path| !path.chars().any(char::is_control))
            .map(systemd::systemd_quote)
            .ok_or("invalid_unit_input")
    };
    Ok(format!(
        "# Managed by Cleanit\n\
         [Unit]\nDescription=Cleanit background service\n\n\
         [Service]\nType=exec\nExecStart=:{} service-run {}\n\
         Restart=on-failure\nRestartSec=3s\n\n\
         [Install]\nWantedBy=default.target\n",
        quote(executable)?,
        quote(shell)?,
    ))
}

fn window_call(shell: &Path, method: &str) -> bool {
    Command::new(QUICKSHELL)
        .args(["ipc", "--any-display", "-p"])
        .arg(shell)
        .args(["call", "cleanit", method])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

fn toggle_window(shell: &Path, executable: &Path) -> Result<(), String> {
    if window_call(shell, "toggle") {
        return Ok(());
    }
    // Put the window outside cleanit.service's cgroup so stopping the service
    // cannot end a cleanup or close the window that requested the change.
    let mut binary_env = std::ffi::OsString::from("CLEANIT_BIN=");
    binary_env.push(executable);
    let output = Command::new(SYSTEMD_RUN)
        .args([
            "--user",
            "--quiet",
            "--collect",
            "--service-type=exec",
            "--property=PartOf=graphical-session.target",
            "--setenv",
        ])
        .arg(binary_env)
        .args([QUICKSHELL, "--no-duplicate", "-p"])
        .arg(shell)
        .output()
        .map_err(|error| error.to_string())?;
    if output.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_owned())
    }
}

pub(crate) fn run(path: &Path) -> Result<(), String> {
    let shell = shell_path(path)?;
    let executable = std::env::current_exe().map_err(|error| error.to_string())?;
    let (send, receive) = mpsc::channel();
    std::thread::spawn(move || {
        for event in receive {
            match event {
                tray::Event::Activate => {
                    if let Err(error) = toggle_window(&shell, &executable) {
                        eprintln!("cleanit.service: {error}");
                    }
                }
                tray::Event::Quit => {
                    window_call(&shell, "quit");
                    std::process::exit(0);
                }
                _ => {}
            }
        }
    });
    tray::run(move |event| {
        let _ = send.send(event);
    })
    .map_err(|error| error.to_string())?;
    Err("Tray session ended".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    struct Fixture(PathBuf);

    impl Fixture {
        fn new() -> Self {
            let root = std::env::temp_dir()
                .join(format!("cleanit-service-{}", crate::cleaning::random_id()));
            fs::create_dir(&root).unwrap();
            let ctl = root.join("systemctl");
            fs::write(
                &ctl,
                r#"#!/bin/sh
dir=${0%/*}
case "$2" in
  --no-pager)
    if [ -f "$dir/cleanit.service" ]; then
      printf '%s\n' LoadState=loaded "FragmentPath=$dir/cleanit.service"
    else
      printf '%s\n' LoadState=not-found FragmentPath=
    fi
    if [ -e "$dir/enabled" ]; then state=enabled; else state=disabled; fi
    if [ -e "$dir/active" ]; then active=active; else active=inactive; fi
    printf 'UnitFileState=%s\nActiveState=%s\n' "$state" "$active"
    ;;
  daemon-reload) ;;
  enable)
    touch "$dir/enabled"
    if [ -f "$dir/start-fails" ]; then exit 1; fi
    touch "$dir/active"
    ;;
  disable)
    rm -f "$dir/enabled"
    if [ "$3" = "--now" ]; then rm -f "$dir/active"; fi
    ;;
  *) exit 2 ;;
esac
"#,
            )
            .unwrap();
            fs::set_permissions(&ctl, fs::Permissions::from_mode(0o700)).unwrap();
            fs::write(root.join("shell.qml"), "").unwrap();
            Self(root)
        }

        fn set(&self, enabled: bool) -> Result<State, String> {
            configure_using(
                &self.0.join("systemctl"),
                &self.0.join(UNIT),
                Path::new("/opt/Cleanit with spaces/%test/$build/cleanit"),
                Some(&self.0.join("shell.qml")),
                enabled,
            )
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn installs_enables_and_stops_the_managed_user_service() {
        let fixture = Fixture::new();
        let absent = fixture.set(false).unwrap();
        assert!(absent.available && !absent.installed && !absent.active);

        let running = fixture.set(true).unwrap();
        assert!(running.managed && running.enabled && running.active);
        let unit = fs::read_to_string(fixture.0.join(UNIT)).unwrap();
        assert!(unit.contains(
            "ExecStart=:\"/opt/Cleanit with spaces/%%test/$build/cleanit\" service-run "
        ));
        assert!(unit.contains("WantedBy=default.target"));

        let disabled = fixture.set(false).unwrap();
        assert!(disabled.installed && disabled.managed && !disabled.enabled && !disabled.active);
        assert!(fixture.set(true).unwrap().active);
    }

    #[test]
    fn leaves_foreign_units_alone_and_rolls_back_a_failed_start() {
        let fixture = Fixture::new();
        let foreign = "[Service]\nExecStart=/usr/bin/true\n";
        fs::write(fixture.0.join(UNIT), foreign).unwrap();
        assert_eq!(fixture.set(true).err().as_deref(), Some("unit_not_owned"));
        assert_eq!(fixture.set(false).err().as_deref(), Some("unit_not_owned"));
        assert_eq!(fs::read_to_string(fixture.0.join(UNIT)).unwrap(), foreign);

        fs::remove_file(fixture.0.join(UNIT)).unwrap();
        fs::write(fixture.0.join("start-fails"), "").unwrap();
        assert_eq!(
            fixture.set(true).err().as_deref(),
            Some("user_systemd_operation_failed")
        );
        let state = status(&fixture.0.join("systemctl"), &fixture.0.join(UNIT));
        assert!(state.installed && state.managed && !state.enabled && !state.active);
    }
}
