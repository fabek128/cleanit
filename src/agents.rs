//! Local cleanup locations for coding agents.

use std::env;
use std::path::{Path, PathBuf};

pub(crate) fn absolute_env(name: &str) -> Option<PathBuf> {
    env::var_os(name)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}

fn home_path(name: &str, fallback: &str) -> Option<PathBuf> {
    absolute_env(name).or_else(|| Some(absolute_env("HOME")?.join(fallback)))
}

pub(crate) fn cache_home() -> Option<PathBuf> {
    home_path("XDG_CACHE_HOME", ".cache")
}

fn opencode_data() -> Option<PathBuf> {
    Some(home_path("XDG_DATA_HOME", ".local/share")?.join("opencode"))
}

pub(crate) fn temporary_roots() -> Vec<(String, PathBuf)> {
    let mut roots = vec![("OpenCode".into(), env::temp_dir().join("opencode"))];
    for (agent, base, directories) in [
        ("OpenCode", opencode_data(), &["log"][..]),
        ("OpenCode", cache_home(), &["opencode"][..]),
        (
            "Codex",
            home_path("CODEX_HOME", ".codex"),
            &["tmp", ".tmp", "cache", "log"][..],
        ),
        (
            "Claude Code",
            home_path("CLAUDE_CONFIG_DIR", ".claude"),
            &["cache", "debug", "child-logs"][..],
        ),
    ] {
        if let Some(base) = base {
            roots.extend(directories.iter().map(|dir| (agent.into(), base.join(dir))));
        }
    }
    roots
}

pub(crate) fn temporary_file_allowed(root: &Path, path: &Path) -> bool {
    if let Some(cache) = cache_home() {
        let opencode_cache = cache.join("opencode");
        if root == opencode_cache && path.starts_with(opencode_cache.join("bin")) {
            return false;
        }
    }
    let opencode_tmp = env::temp_dir().join("opencode");
    root == opencode_tmp || !path.starts_with(opencode_tmp)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum History {
    OpenCode,
    OpenCodeDatabase,
    Codex,
    CodexDatabases,
    Claude,
    Pi,
    PiSessions,
    Gemini,
}

pub(crate) fn history_roots() -> Vec<(History, PathBuf)> {
    let mut roots: Vec<_> = [
        (History::OpenCode, opencode_data()),
        (History::Codex, home_path("CODEX_HOME", ".codex")),
        (History::Claude, home_path("CLAUDE_CONFIG_DIR", ".claude")),
        (History::Pi, home_path("PI_CODING_AGENT_DIR", ".pi/agent")),
        (
            History::PiSessions,
            absolute_env("PI_CODING_AGENT_SESSION_DIR"),
        ),
        (
            History::Gemini,
            home_path("GEMINI_CLI_HOME", "").map(|home| home.join(".gemini/tmp")),
        ),
    ]
    .into_iter()
    .filter_map(|(kind, path)| Some((kind, path?)))
    .collect();
    if let Some(pi_home) = home_path("PI_CODING_AGENT_DIR", ".pi/agent") {
        roots.retain(|(kind, path)| {
            *kind != History::PiSessions || !path.starts_with(pi_home.join("sessions"))
        });
    }
    if let Some(path) = absolute_env("CODEX_SQLITE_HOME") {
        if !roots.contains(&(History::Codex, path.clone())) {
            roots.push((History::CodexDatabases, path));
        }
    }
    if let Some(database) = opencode_database_override() {
        if let Some(parent) = database.parent() {
            if !roots.contains(&(History::OpenCode, parent.to_path_buf())) {
                roots.push((History::OpenCodeDatabase, parent.to_path_buf()));
            }
        }
    }
    roots.retain(|(_, path)| path.parent().is_some() && path.to_str().is_some());
    roots
}

fn opencode_database_override() -> Option<PathBuf> {
    let path = PathBuf::from(env::var_os("OPENCODE_DB")?);
    if path.as_os_str().is_empty() || path == Path::new(":memory:") {
        return None;
    }
    if path.is_absolute() {
        Some(path)
    } else {
        Some(opencode_data()?.join(path))
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Database {
    OpenCode,
    Codex(&'static [&'static str]),
}

impl History {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::OpenCode | Self::OpenCodeDatabase => "OpenCode",
            Self::Codex | Self::CodexDatabases => "Codex",
            Self::Claude => "Claude Code",
            Self::Pi | Self::PiSessions => "Pi",
            Self::Gemini => "Gemini CLI",
        }
    }

    pub(crate) fn database(self, path: &Path, relative: &Path) -> Option<Database> {
        if relative.components().count() != 1 {
            return None;
        }
        let name = relative.to_str()?;
        match self {
            Self::OpenCode | Self::OpenCodeDatabase
                if opencode_database_override().is_some_and(|database| database == path)
                    || (self == Self::OpenCode
                        && (name == "opencode.db"
                            || (name.starts_with("opencode-") && name.ends_with(".db")))) =>
            {
                Some(Database::OpenCode)
            }
            Self::Codex | Self::CodexDatabases => codex_tables(name).map(Database::Codex),
            _ => None,
        }
    }

    pub(crate) fn allows_path(self, path: &Path, directory: bool) -> bool {
        let mut parts = path.iter();
        let first = parts.next().and_then(|part| part.to_str()).unwrap_or("");
        let leaf = path
            .file_name()
            .and_then(|part| part.to_str())
            .unwrap_or("");
        let top_level = path.components().count() == 1;
        match self {
            Self::OpenCode => match first {
                "tool-output" => directory || !top_level,
                "storage" => match parts.next().and_then(|part| part.to_str()) {
                    None => directory,
                    Some(
                        "session" | "message" | "part" | "session_diff" | "session_share" | "todo",
                    ) => true,
                    _ => false,
                },
                _ => false,
            },
            Self::Codex => match first {
                "sessions" | "archived_sessions" | "memories" | "shell_snapshots" => {
                    directory || !top_level
                }
                "history.jsonl" | "session_index.jsonl" => !directory && top_level,
                _ => false,
            },
            Self::Claude => match first {
                "projects" => {
                    let session_data = parts.nth(2).and_then(|part| part.to_str());
                    directory
                        || leaf.ends_with(".jsonl")
                        || leaf.contains(".jsonl.superseded-")
                        || leaf == "sessions-index.json"
                        || matches!(
                            session_data,
                            Some("subagents" | "tool-results" | "mcp-tasks" | "memory")
                        )
                        || path.iter().nth(2).is_some_and(|part| part == "memory")
                }
                "history.jsonl" => !directory && top_level,
                "agent-memory" | "agent-memory-local" | "file-history" | "paste-cache"
                | "plans" | "session-env" | "sessions" | "shell-snapshots" | "tasks" | "todos" => {
                    directory || !top_level
                }
                _ => false,
            },
            Self::Pi => {
                if first == "sessions" {
                    directory || (!top_level && leaf.ends_with(".jsonl"))
                } else {
                    !directory && top_level && leaf.ends_with(".jsonl")
                }
            }
            Self::PiSessions => directory || leaf.ends_with(".jsonl"),
            Self::Gemini => match parts.next().and_then(|part| part.to_str()) {
                None => directory,
                Some("chats") => directory || leaf.ends_with(".json"),
                Some("logs.json") => !directory && path.components().count() == 2,
                _ => false,
            },
            Self::OpenCodeDatabase | Self::CodexDatabases => false,
        }
    }
}

fn codex_tables(name: &str) -> Option<&'static [&'static str]> {
    let (prefix, version) = name.strip_suffix(".sqlite")?.rsplit_once('_')?;
    if version.is_empty() || !version.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    Some(match prefix {
        "state" => &[
            "thread_attachments",
            "thread_dynamic_tools",
            "thread_read_receipts",
            "thread_spawn_edges",
            "session_model_ids",
            "guardian_review_feedback",
            "stage1_outputs",
            "logs",
            "threads",
        ],
        "thread_history" => &[
            "thread_items",
            "thread_realtime_items",
            "thread_turns",
            "thread_history_projection_state",
        ],
        "turn_metadata" => &["facts", "turns"],
        "memories" => &["stage1_outputs", "consolidation_progress", "jobs"],
        "goals" => &["thread_goal_continuation_deferrals", "thread_goals"],
        "queue" => &["queued_items", "queued_thread_revisions"],
        "logs" => &["logs"],
        _ => return None,
    })
}
