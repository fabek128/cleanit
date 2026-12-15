//! Clean conversation rows without moving agent databases or their SQLite sidecars.

use crate::agents::Database;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::fs;
use std::io::{ErrorKind, Write};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub(crate) fn stamp(path: &Path) -> Result<Value, &'static str> {
    if !fs::canonicalize(path).is_ok_and(|canonical| canonical == path) {
        return Err("changed");
    }
    let mut files = Vec::new();
    for suffix in ["", "-wal", "-journal", "-shm"] {
        let mut name = path.as_os_str().to_os_string();
        name.push(suffix);
        let metadata = match fs::symlink_metadata(PathBuf::from(name)) {
            Ok(metadata) => metadata,
            Err(error) if !suffix.is_empty() && error.kind() == ErrorKind::NotFound => {
                if suffix != "-shm" {
                    files.push(Value::Null);
                }
                continue;
            }
            Err(_) => return Err("changed"),
        };
        if !metadata.is_file()
            || metadata.uid() != unsafe { libc::geteuid() }
            || metadata.nlink() != 1
        {
            return Err("selection_not_allowed");
        }
        // A reader can create the shared-memory index and an empty WAL.
        if suffix != "-shm" {
            if suffix == "-wal" && metadata.len() == 0 {
                files.push(Value::Null);
                continue;
            }
            files.push(json!([
                metadata.dev(),
                metadata.ino(),
                metadata.len(),
                metadata.mtime(),
                metadata.mtime_nsec(),
                metadata.ctime(),
                metadata.ctime_nsec()
            ]));
        }
    }
    Ok(json!(files))
}

fn sql(path: &Path, query: &str, read_only: bool) -> Result<String, &'static str> {
    let mut command = Command::new("sqlite3");
    command.args([
        "-batch",
        "-bail",
        "-safe",
        "-init",
        "/dev/null",
        "-noheader",
        "-nofollow",
        "-ifexists",
    ]);
    if read_only {
        command.arg("-readonly");
    }
    let mut child = command
        .arg(path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "agent_database_unavailable")?;
    let written = writeln!(
        child.stdin.take().ok_or("agent_database_unavailable")?,
        ".timeout 1500\nPRAGMA trusted_schema=OFF;\n{query}",
    );
    let output = child
        .wait_with_output()
        .map_err(|_| "agent_database_unavailable")?;
    if written.is_err() || !output.status.success() {
        return Err("agent_database_unavailable");
    }
    String::from_utf8(output.stdout).map_err(|_| "agent_database_unavailable")
}

fn schema(path: &Path) -> Result<String, &'static str> {
    sql(
        path,
        "SELECT name FROM sqlite_schema WHERE type='table';",
        true,
    )
}

fn opencode_tables(schema: &str) -> Vec<&'static str> {
    ["session_v2", "session"]
        .into_iter()
        .filter(|table| schema.lines().any(|line| line == *table))
        .collect()
}

fn codex_tables(schema: &str, candidates: &'static [&'static str]) -> Vec<&'static str> {
    candidates
        .iter()
        .copied()
        .filter(|table| schema.lines().any(|line| line == *table))
        .collect()
}

pub(crate) fn inspect(path: &Path, database: Database) -> Result<Option<Value>, &'static str> {
    let snapshot = stamp(path)?;
    let schema = schema(path)?;
    let tables = match database {
        Database::OpenCode => opencode_tables(&schema),
        Database::Codex(candidates) => codex_tables(&schema, candidates),
    };
    if tables.is_empty() {
        return Err("agent_database_unavailable");
    }
    let query = tables
        .iter()
        .map(|table| format!("SELECT 1 FROM \"{table}\" LIMIT 1;"))
        .collect::<String>();
    let has_history = !sql(path, &query, true)?.is_empty();
    if stamp(path)? != snapshot {
        return Err("changed");
    }
    Ok(has_history.then_some(snapshot))
}

#[derive(Deserialize)]
struct OpenCodeSession {
    id: String,
    parent_id: Option<String>,
}

fn open_code_sessions(path: &Path, tables: &[&str]) -> Result<Vec<OpenCodeSession>, &'static str> {
    let query = tables
        .iter()
        .map(|table| format!("SELECT id, parent_id FROM \"{table}\""))
        .collect::<Vec<_>>()
        .join(" UNION ");
    let json = sql(
        path,
        &format!("SELECT coalesce(json_group_array(json_object('id', id, 'parent_id', parent_id)), '[]') FROM ({query});"),
        true,
    )?;
    serde_json::from_str(&json).map_err(|_| "agent_database_unavailable")
}

fn delete_open_code_sessions(
    path: &Path,
    snapshot: &Value,
    schema: &str,
) -> Result<(), &'static str> {
    let tables = opencode_tables(schema);
    let sessions = open_code_sessions(path, &tables)?;
    let ids: HashSet<_> = sessions.iter().map(|session| session.id.as_str()).collect();
    let roots = sessions.iter().filter(|session| {
        session
            .parent_id
            .as_deref()
            .is_none_or(|parent| !ids.contains(parent))
    });
    let help = Command::new("timeout")
        .args(["10s", "opencode", "session", "delete", "--help"])
        .stdin(Stdio::null())
        .output()
        .map_err(|_| "opencode_delete_failed")?;
    if !help.status.success() || stamp(path)? != *snapshot {
        return Err(if help.status.success() {
            "changed"
        } else {
            "opencode_delete_failed"
        });
    }
    let standalone = String::from_utf8_lossy(&help.stdout).contains("--standalone");
    for session in roots {
        if crate::work::cancelled() {
            return Err("cancelled");
        }
        if !session.id.strip_prefix("ses_").is_some_and(|id| {
            !id.is_empty()
                && id
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
        }) {
            continue;
        }
        let mut command = Command::new("timeout");
        command.args(["30s", "opencode", "session", "delete", &session.id]);
        if standalone {
            command.arg("--standalone");
        }
        command
            .env("OPENCODE_DB", path)
            .env("OPENCODE_DISABLE_AUTOUPDATE", "1")
            .current_dir(path.parent().ok_or("opencode_delete_failed")?)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|_| "opencode_delete_failed")?;
    }
    let remaining_tables = opencode_tables(&self::schema(path)?);
    if remaining_tables.is_empty() || !open_code_sessions(path, &remaining_tables)?.is_empty() {
        return Err("opencode_delete_failed");
    }
    Ok(())
}

pub(crate) fn clear(path: &Path, database: Database, snapshot: &Value) -> Result<(), &'static str> {
    if stamp(path)? != *snapshot {
        return Err("changed");
    }
    let schema = schema(path)?;
    match database {
        Database::OpenCode => delete_open_code_sessions(path, snapshot, &schema),
        Database::Codex(candidates) => {
            let tables = codex_tables(&schema, candidates);
            if tables.is_empty() {
                return Err("agent_database_unavailable");
            }
            let mut query =
                String::from("PRAGMA foreign_keys=ON; PRAGMA secure_delete=ON; BEGIN IMMEDIATE;");
            for table in tables {
                query.push_str(&format!("DELETE FROM \"{table}\";"));
            }
            query.push_str("COMMIT;");
            if stamp(path)? != *snapshot {
                return Err("changed");
            }
            sql(path, &query, false).map(|_| ())
        }
    }
}
