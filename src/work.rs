use serde_json::{json, Value};
use std::cell::RefCell;
use std::ffi::CString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

thread_local! {
    static ACTIVE: RefCell<Option<ActiveWork>> = const { RefCell::new(None) };
}

struct ActiveWork {
    id: String,
    operation: String,
    directory: PathBuf,
    sequence: u64,
}

pub(crate) struct WorkLock {
    _file: File,
}

pub(crate) fn directory() -> Result<PathBuf, String> {
    let uid = unsafe { libc::geteuid() };
    let base = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(std::env::temp_dir);
    let directory = base.join(format!("cleanit-work-{uid}"));
    match fs::DirBuilder::new().mode(0o700).create(&directory) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(error.to_string()),
    }
    let info = fs::symlink_metadata(&directory).map_err(|error| error.to_string())?;
    if !info.is_dir() || info.uid() != uid || info.mode() & 0o077 != 0 {
        return Err("unsafe runtime directory".into());
    }
    Ok(directory)
}

pub(crate) fn lock(operation: &str) -> Result<WorkLock, String> {
    let directory = directory()?;
    let file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(directory.join("lock"))
        .map_err(|error| error.to_string())?;
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        let error = io::Error::last_os_error();
        return Err(if error.kind() == io::ErrorKind::WouldBlock {
            "work-busy".into()
        } else {
            error.to_string()
        });
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let id = format!("{}-{now}", std::process::id());
    let state = json!({ "id": id, "operation": operation });
    fs::write(directory.join("current.new"), state.to_string())
        .and_then(|()| {
            fs::rename(
                directory.join("current.new"),
                directory.join("current.json"),
            )
        })
        .map_err(|error| error.to_string())?;
    ACTIVE.with(|active| {
        *active.borrow_mut() = Some(ActiveWork {
            id,
            operation: operation.into(),
            directory,
            sequence: 0,
        });
    });
    Ok(WorkLock { _file: file })
}

impl Drop for WorkLock {
    fn drop(&mut self) {
        ACTIVE.with(|active| {
            if let Some(work) = active.borrow_mut().take() {
                let _ = fs::remove_file(work.directory.join("current.json"));
                let _ = fs::remove_file(work.directory.join("cancel"));
            }
        });
    }
}

pub(crate) fn status() -> Result<Value, String> {
    let directory = directory()?;
    let file = match File::open(directory.join("lock")) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Value::Null),
        Err(error) => return Err(error.to_string()),
    };
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_SH | libc::LOCK_NB) } == 0 {
        return Ok(Value::Null);
    }
    match fs::read(directory.join("current.json")) {
        Ok(data) => serde_json::from_slice(&data).map_err(|error| error.to_string()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Value::Null),
        Err(error) => Err(error.to_string()),
    }
}

pub(crate) fn watch() -> Result<Value, String> {
    let directory = directory()?;
    let path = CString::new(directory.as_os_str().as_bytes()).map_err(|error| error.to_string())?;
    let descriptor = unsafe { libc::inotify_init1(libc::IN_CLOEXEC) };
    if descriptor < 0 {
        return Err(io::Error::last_os_error().to_string());
    }
    let file = unsafe { File::from_raw_fd(descriptor) };
    let mask = libc::IN_MOVED_TO | libc::IN_DELETE;
    if unsafe { libc::inotify_add_watch(file.as_raw_fd(), path.as_ptr(), mask) } < 0 {
        return Err(io::Error::last_os_error().to_string());
    }
    let mut buffer = [0; 4096];
    let size = unsafe { libc::read(file.as_raw_fd(), buffer.as_mut_ptr().cast(), buffer.len()) };
    if size < 0 {
        return Err(io::Error::last_os_error().to_string());
    }
    status()
}

pub(crate) fn cancel(id: Option<&str>) -> Result<Value, String> {
    let status = status()?;
    let current = status["id"].as_str().ok_or("no-active-work")?;
    if id.is_some_and(|id| id != current) {
        return Err("work-changed".into());
    }
    fs::write(directory()?.join("cancel"), current).map_err(|error| error.to_string())?;
    Ok(json!({ "id": current, "cancelling": true }))
}

pub(crate) fn cancelled() -> bool {
    ACTIVE.with(|active| {
        active.borrow().as_ref().is_some_and(|work| {
            fs::read_to_string(work.directory.join("cancel")).is_ok_and(|id| id == work.id)
        })
    })
}

/// Where progress events go: the API streams them on stdout; the CLI keeps
/// stdout for its final result and either drops them or writes them to stderr.
#[derive(Clone, Copy)]
pub(crate) enum ProgressOutput {
    Stdout = 0,
    Silent = 1,
    Stderr = 2,
}

static PROGRESS_OUTPUT: AtomicU8 = AtomicU8::new(ProgressOutput::Stdout as u8);

pub(crate) fn set_progress_output(output: ProgressOutput) {
    PROGRESS_OUTPUT.store(output as u8, Ordering::Relaxed);
}

pub(crate) fn progress(data: Value) {
    let output = PROGRESS_OUTPUT.load(Ordering::Relaxed);
    if output == ProgressOutput::Silent as u8 {
        return;
    }
    ACTIVE.with(|active| {
        if let Some(work) = active.borrow_mut().as_mut() {
            work.sequence += 1;
            let event = json!({
                "version": 1, "operation": work.operation, "work_id": work.id,
                "event": "progress", "sequence": work.sequence, "data": data
            });
            let _ = if output == ProgressOutput::Stderr as u8 {
                writeln!(io::stderr().lock(), "{event}")
            } else {
                writeln!(io::stdout().lock(), "{event}")
            };
        }
    });
}

/// Stop a desktop helper if its Quickshell parent exits unexpectedly.
pub(crate) fn exit_with_parent() -> Result<(), String> {
    let parent = unsafe { libc::getppid() };
    if parent <= 1
        || unsafe { libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM) } != 0
        || unsafe { libc::getppid() } != parent
    {
        return Err("watch-parent-unavailable".into());
    }
    Ok(())
}
