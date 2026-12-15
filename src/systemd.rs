//! Shared helpers for units installed in the user systemd manager.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::Command;

pub(crate) fn unit_dir() -> Result<PathBuf, String> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .ok_or_else(|| "user_config_unavailable".to_string())?;
    Ok(base.join("systemd/user"))
}

pub(crate) fn systemd_quote(arg: &str) -> String {
    let escaped = arg
        .replace('%', "%%")
        .replace('\\', "\\\\")
        .replace('"', "\\\"");
    format!("\"{escaped}\"")
}

pub(crate) fn systemctl_binary() -> PathBuf {
    ["/usr/bin/systemctl", "/bin/systemctl"]
        .iter()
        .map(PathBuf::from)
        .find(|p| p.is_file())
        .unwrap_or_else(|| PathBuf::from("/usr/bin/systemctl"))
}

pub(crate) fn run_systemctl_using(binary: &std::path::Path, args: &[&str]) -> Result<(), String> {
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

pub(crate) fn atomic_unit(path: &Path, body: &str) -> Result<(), String> {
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

pub(crate) fn ensure_owned_unit(path: &Path, allow_missing: bool) -> Result<(), String> {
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
