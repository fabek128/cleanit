//! Command-line interface for people and agents.
//!
//! Every command is a thin layer over the engine operations in `api::dispatch`.
//! Commands that move files require two explicit steps: a preview that returns
//! a plan identifier, and an apply/run that receives that plan plus `--yes`.
//! Permanent deletion (emptying the Trash) is intentionally not exposed here.

use crate::{api, cleaning, i18n, work};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

const PLAN_TTL_SECONDS: u64 = 86_400;
const DEFAULT_LIMIT: usize = 10;

pub(crate) const HELP: &str = "\
Cleanit command-line interface

Usage: cleanit COMMAND [SUBCOMMAND] [ARGS] [--json] [--progress]

Global options:
  --json        Print one JSON object on stdout: {\"ok\":true,\"command\":...,\"data\":...}
                or {\"ok\":false,\"command\":...,\"error\":{\"code\":...,\"message\":...}}.
  --progress    Stream progress events as NDJSON on stderr.
  -h, --help    Show help for a command.

Read-only commands:
  cleanit status                         Engine state and version.
  cleanit storage                        Disks and usage.
  cleanit folders                        Personal folders and their sizes.
  cleanit trash list                     Items currently in the Trash.
  cleanit work status                    Operation currently running, if any.
  cleanit history [--limit N]            Recent scheduled task executions.

Scheduled tasks (TASK is an id or an exact name):
  cleanit schedule list
  cleanit schedule show TASK
  cleanit schedule simulate TASK [--limit N]
        Dry run. Prints a PLAN that stays valid for 24 hours or until the task changes.
  cleanit schedule run TASK [--plan PLAN] [--yes]
        Scans run directly. Active rules need --yes. Inactive folder rules need
        --plan PLAN --yes. Eligible files go to the Trash.
  cleanit schedule activate TASK --plan PLAN [--yes]   Rules need --yes.
  cleanit schedule pause|resume|deactivate|cancel TASK
  cleanit schedule delete TASK --yes                   Only inactive tasks.
  cleanit schedule create --kind scan|rule --folder PATH [--name NAME]
        [--frequency daily|weekly|monthly] [--time HH:MM] [--weekday Mon..Sun]
        [--day 1-28] [--min-age-days N] [--exclude RELATIVE_PATH]...
        [--notify-execution] [--notify-result]
        New tasks start inactive. Rules require --min-age-days.
  cleanit schedule notify TASK [--execution on|off] [--result on|off]

Manual cleanup (files always go to the Trash):
  cleanit clean scan cache|temporary|personal [--folder PATH]... [--limit N]
        Analyzes and prepares a PLAN that selects every file found.
        personal requires at least one --folder.
  cleanit clean files PLAN [--group NAME] [--limit N] [--cursor N]
        Lists the files in a plan with their ids.
  cleanit clean preview PLAN [--exclude FILE_ID]... [--exclude-group NAME]...
        Recomputes the plan without the excluded files or groups.
  cleanit clean apply PLAN --yes
        Moves the planned files to the Trash.

Exit codes: 0 success, 1 operation failed, 2 invalid usage,
            3 confirmation or a current plan is required.
";

#[derive(Debug)]
enum Failure {
    Usage(String),
    Confirm(String, String),
    Engine(String),
}

impl Failure {
    fn code(&self) -> &str {
        match self {
            Failure::Usage(_) => "invalid_usage",
            Failure::Confirm(code, _) => code,
            Failure::Engine(code) => code,
        }
    }
    fn exit(&self) -> u8 {
        match self {
            Failure::Engine(_) => 1,
            Failure::Usage(_) => 2,
            Failure::Confirm(..) => 3,
        }
    }
}

impl From<String> for Failure {
    fn from(code: String) -> Self {
        Failure::Engine(code)
    }
}

type CliResult = Result<(Value, String), Failure>;

#[derive(Default)]
struct Args {
    positionals: Vec<String>,
    values: BTreeMap<String, Vec<String>>,
    flags: Vec<String>,
}

const VALUE_OPTIONS: &[&str] = &[
    "--plan",
    "--folder",
    "--exclude",
    "--exclude-group",
    "--name",
    "--kind",
    "--frequency",
    "--time",
    "--weekday",
    "--day",
    "--min-age-days",
    "--execution",
    "--result",
    "--limit",
    "--group",
    "--cursor",
];
const FLAG_OPTIONS: &[&str] = &[
    "--json",
    "--yes",
    "--progress",
    "--notify-execution",
    "--notify-result",
    "--help",
    "-h",
];

impl Args {
    fn parse(raw: &[String]) -> Result<Self, Failure> {
        let mut args = Args::default();
        let mut iter = raw.iter();
        while let Some(arg) = iter.next() {
            if let Some((name, value)) = arg.split_once('=').filter(|(n, _)| n.starts_with("--")) {
                if !VALUE_OPTIONS.contains(&name) {
                    return Err(Failure::Usage(format!("unknown option `{name}`")));
                }
                args.values
                    .entry(name.into())
                    .or_default()
                    .push(value.into());
            } else if VALUE_OPTIONS.contains(&arg.as_str()) {
                let value = iter
                    .next()
                    .ok_or_else(|| Failure::Usage(format!("`{arg}` needs a value")))?;
                args.values
                    .entry(arg.clone())
                    .or_default()
                    .push(value.clone());
            } else if FLAG_OPTIONS.contains(&arg.as_str()) {
                args.flags.push(arg.clone());
            } else if arg.starts_with('-') && arg.len() > 1 {
                return Err(Failure::Usage(format!("unknown option `{arg}`")));
            } else {
                args.positionals.push(arg.clone());
            }
        }
        Ok(args)
    }
    fn flag(&self, name: &str) -> bool {
        self.flags.iter().any(|f| f == name)
    }
    fn value(&self, name: &str) -> Option<&str> {
        self.values
            .get(name)
            .and_then(|v| v.last())
            .map(String::as_str)
    }
    fn all(&self, name: &str) -> Vec<String> {
        self.values.get(name).cloned().unwrap_or_default()
    }
    fn number(&self, name: &str, default: usize) -> Result<usize, Failure> {
        self.value(name).map_or(Ok(default), |v| {
            v.parse()
                .map_err(|_| Failure::Usage(format!("`{name}` must be a number")))
        })
    }
    fn positional(&self, index: usize, what: &str) -> Result<&str, Failure> {
        self.positionals
            .get(index)
            .map(String::as_str)
            .ok_or_else(|| Failure::Usage(format!("missing {what}")))
    }
    fn expect_positionals(&self, count: usize) -> Result<(), Failure> {
        match self.positionals.get(count) {
            Some(extra) => Err(Failure::Usage(format!("unexpected argument `{extra}`"))),
            None => Ok(()),
        }
    }
    fn allow(&self, allowed: &[&str]) -> Result<(), Failure> {
        let global = ["--json", "--progress", "--help", "-h"];
        for name in self.values.keys().chain(self.flags.iter()) {
            if !allowed.contains(&name.as_str()) && !global.contains(&name.as_str()) {
                return Err(Failure::Usage(format!(
                    "`{name}` is not valid for this command"
                )));
            }
        }
        Ok(())
    }
}

/// Whether the first argument names a CLI command handled by this module.
pub(crate) fn handles(command: &str) -> bool {
    matches!(
        command,
        "help" | "storage" | "folders" | "trash" | "work" | "history" | "schedule" | "clean"
    )
}

pub(crate) fn run(raw: &[String]) -> ExitCode {
    let json_mode = raw.iter().any(|a| a == "--json");
    let command_name = raw
        .iter()
        .take_while(|a| !a.starts_with('-'))
        .take(2)
        .cloned()
        .collect::<Vec<_>>()
        .join(" ");
    let outcome = Args::parse(raw).and_then(|args| {
        work::set_progress_output(if args.flag("--progress") {
            work::ProgressOutput::Stderr
        } else {
            work::ProgressOutput::Silent
        });
        if args.flag("--help")
            || args.flag("-h")
            || args.positionals.first().map(String::as_str) == Some("help")
        {
            return Ok((json!({"help": HELP}), HELP.trim_end().to_string()));
        }
        dispatch(&args)
    });
    match outcome {
        Ok((data, text)) => {
            if json_mode {
                println!("{}", json!({"ok":true,"command":command_name,"data":data}));
            } else if !text.is_empty() {
                println!("{text}");
            }
            ExitCode::SUCCESS
        }
        Err(failure) => {
            let message = failure_message(&failure);
            if json_mode {
                println!(
                    "{}",
                    json!({"ok":false,"command":command_name,
                           "error":{"code":failure.code(),"message":message}})
                );
            } else {
                eprintln!("cleanit: {message}");
                if matches!(failure, Failure::Usage(_)) {
                    eprintln!("Run `cleanit help` for usage.");
                }
            }
            ExitCode::from(failure.exit())
        }
    }
}

fn failure_message(failure: &Failure) -> String {
    match failure {
        Failure::Usage(message) | Failure::Confirm(_, message) => message.clone(),
        Failure::Engine(code) => match code.as_str() {
            "work-busy" => {
                "another Cleanit operation is running; check `cleanit work status`".into()
            }
            "schedule_not_found" | "task_not_found" => {
                "task not found; see `cleanit schedule list`".into()
            }
            "plan_not_found" => "plan not found or expired; create a new one".into(),
            "stale_revision" | "selection_changed" | "confirmation_mismatch" => {
                "the plan changed since it was previewed; run `cleanit clean preview PLAN` again"
                    .into()
            }
            "manual_simulation_required" => {
                "the simulation is missing or stale; run `cleanit schedule simulate TASK` again"
                    .into()
            }
            "schedule_must_be_deactivated" => "deactivate the task before deleting it".into(),
            other => other.replace(['_', '-'], " "),
        },
    }
}

fn dispatch(args: &Args) -> CliResult {
    let command = args.positional(0, "command")?;
    let sub = args.positionals.get(1).map(String::as_str);
    match (command, sub) {
        ("storage", None) => simple(args, "inventory", json!({})),
        ("folders", None) => simple(args, "folders", json!({})),
        ("trash", Some("list")) => trash_list(args),
        ("work", Some("status")) => simple(args, "work.status", json!({})),
        ("history", None) => history(args),
        ("schedule", Some(sub)) => schedule(args, sub),
        ("clean", Some(sub)) => clean(args, sub),
        ("trash", Some("empty")) => Err(Failure::Usage(
            "emptying the Trash deletes files permanently and is only available in the Cleanit window".into(),
        )),
        _ => Err(Failure::Usage(format!(
            "unknown command `{}`",
            args.positionals.join(" ")
        ))),
    }
}

fn engine(operation: &str, input: Value) -> Result<Value, Failure> {
    api::dispatch(operation, &input).map_err(Failure::Engine)
}

fn spanish() -> bool {
    i18n::from_environment().code == "es"
}

fn t(en: &str, es: &str) -> String {
    if spanish() { es } else { en }.to_string()
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn simple(args: &Args, operation: &str, input: Value) -> CliResult {
    args.allow(&[])?;
    args.expect_positionals(if operation == "work.status" { 2 } else { 1 })?;
    let data = engine(operation, input)?;
    let text = serde_json::to_string_pretty(&data).unwrap_or_default();
    Ok((data, text))
}

// ---------------------------------------------------------------- formatting

fn number(value: &Value) -> u64 {
    value
        .as_u64()
        .or_else(|| value.as_str().and_then(|s| s.parse().ok()))
        .unwrap_or(0)
}

pub(crate) fn human_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1000.0 && unit < UNITS.len() - 1 {
        value /= 1000.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

fn local_time(unix: u64) -> String {
    let seconds = unix as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    if unsafe { libc::localtime_r(&seconds, &mut tm) }.is_null() {
        return unix.to_string();
    }
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}",
        tm.tm_year + 1900,
        tm.tm_mon + 1,
        tm.tm_mday,
        tm.tm_hour,
        tm.tm_min
    )
}

fn optional_time(value: &Value) -> String {
    value.as_u64().map_or_else(|| "-".into(), local_time)
}

// ----------------------------------------------------------- read-only views

fn trash_list(args: &Args) -> CliResult {
    args.allow(&["--limit"])?;
    args.expect_positionals(2)?;
    let limit = args.number("--limit", 50)?;
    let data = engine("trash.list", json!({}))?;
    let items = data["items"].as_array().cloned().unwrap_or_default();
    let mut text = format!(
        "{}: {} ({})",
        t("Items in Trash", "Elementos en la Papelera"),
        items.len(),
        human_bytes(number(&data["total_bytes"]))
    );
    for item in items.iter().take(limit) {
        text.push_str(&format!(
            "\n  {}  {}",
            human_bytes(number(&item["bytes"])),
            item["name"].as_str().unwrap_or("?")
        ));
    }
    Ok((data, text))
}

fn history(args: &Args) -> CliResult {
    args.allow(&["--limit"])?;
    args.expect_positionals(1)?;
    let limit = args.number("--limit", 10)?;
    let mut data = engine("history.list", json!({}))?;
    let names = schedule_names()?;
    let entries: Vec<Value> = data["entries"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .take(limit)
        .collect();
    let mut text = t("Recent executions:", "Ejecuciones recientes:");
    if entries.is_empty() {
        text.push_str(&format!("\n  {}", t("(none)", "(ninguna)")));
    }
    for entry in &entries {
        let id = entry["id"].as_str().unwrap_or("");
        text.push_str(&format!(
            "\n  {}  {:<9} {}{}",
            optional_time(&entry["started_at"]),
            entry["status"].as_str().unwrap_or("?"),
            names.get(id).map_or(id, String::as_str),
            entry["reason"]
                .as_str()
                .map(|r| format!(" ({r})"))
                .unwrap_or_default()
        ));
    }
    data["entries"] = json!(entries);
    Ok((data, text))
}

// --------------------------------------------------------------- schedules

fn schedule_names() -> Result<BTreeMap<String, String>, Failure> {
    let list = engine("schedule.list", json!({}))?;
    Ok(list["schedules"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| Some((s["id"].as_str()?.to_string(), display_name(s))))
        .collect())
}

fn display_name(task: &Value) -> String {
    task["name"]
        .as_str()
        .filter(|n| !n.trim().is_empty())
        .map(str::to_owned)
        .or_else(|| task_folder(task).map(str::to_owned))
        .unwrap_or_else(|| task["id"].as_str().unwrap_or("?").to_string())
}

fn task_folder(task: &Value) -> Option<&str> {
    task["scope"]
        .as_str()
        .or_else(|| task["locations"].as_array()?.first()?.as_str())
}

/// Resolve a task by exact id, or by a case-insensitive exact name.
fn resolve_task(reference: &str) -> Result<Value, Failure> {
    let list = engine("schedule.list", json!({}))?;
    let tasks = list["schedules"].as_array().cloned().unwrap_or_default();
    if let Some(task) = tasks.iter().find(|t| t["id"].as_str() == Some(reference)) {
        return Ok(task.clone());
    }
    let wanted = reference.to_lowercase();
    let matches: Vec<&Value> = tasks
        .iter()
        .filter(|t| {
            t["name"]
                .as_str()
                .is_some_and(|n| n.to_lowercase() == wanted)
        })
        .collect();
    match matches.as_slice() {
        [task] => Ok((*task).clone()),
        [] => Err(Failure::Engine("task_not_found".into())),
        many => Err(Failure::Usage(format!(
            "`{reference}` matches several tasks; use an id: {}",
            many.iter()
                .filter_map(|t| t["id"].as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ))),
    }
}

fn task_state(task: &Value) -> &'static str {
    match (task["enabled"] == true, task["paused"] == true) {
        (true, true) => "paused",
        (true, false) => "active",
        _ => "inactive",
    }
}

fn is_cleanup_rule(task: &Value) -> bool {
    task["kind"] == "rule"
}

/// The plan of a task is its revision while the stored simulation is current.
fn current_plan(task: &Value) -> Option<String> {
    let sim = &task["simulation"];
    let fresh = sim["revision"] == task["revision"]
        && sim["created_at"]
            .as_u64()
            .is_some_and(|created| created.saturating_add(PLAN_TTL_SECONDS) >= now())
        && sim["state"] != "cancelled";
    fresh
        .then(|| task["revision"].as_str().map(str::to_owned))
        .flatten()
}

fn task_line(task: &Value) -> String {
    format!(
        "{:<22} {:<5} {:<8} {:<16} {:<17} {}",
        task["id"].as_str().unwrap_or("?"),
        task["kind"].as_str().unwrap_or("?"),
        task_state(task),
        optional_time(&task["timer"]["next_run_unix_seconds"]),
        current_plan(task).unwrap_or_else(|| "-".into()),
        display_name(task),
    )
}

fn schedule(args: &Args, sub: &str) -> CliResult {
    match sub {
        "list" => {
            args.allow(&[])?;
            args.expect_positionals(2)?;
            let data = engine("schedule.list", json!({}))?;
            let tasks = data["schedules"].as_array().cloned().unwrap_or_default();
            let mut text = format!(
                "{:<22} {:<5} {:<8} {:<16} {:<17} {}",
                "ID", "KIND", "STATE", "NEXT RUN", "PLAN", "NAME"
            );
            if tasks.is_empty() {
                text = t("No scheduled tasks.", "No hay tareas programadas.");
            }
            for task in &tasks {
                text.push('\n');
                text.push_str(&task_line(task));
            }
            Ok((data, text))
        }
        "show" => {
            args.allow(&[])?;
            args.expect_positionals(3)?;
            let task = resolve_task(args.positional(2, "TASK")?)?;
            Ok((task.clone(), describe_task(&task)))
        }
        "simulate" => simulate(args),
        "run" => run_task(args),
        "activate" => activate(args),
        "pause" | "resume" | "deactivate" | "cancel" => {
            args.allow(&[])?;
            args.expect_positionals(3)?;
            let task = resolve_task(args.positional(2, "TASK")?)?;
            let data = engine(&format!("schedule.{sub}"), json!({"id":task["id"]}))?;
            let text = format!("{}: {sub}", display_name(&task));
            Ok((data, text))
        }
        "delete" => {
            args.allow(&["--yes"])?;
            args.expect_positionals(3)?;
            let task = resolve_task(args.positional(2, "TASK")?)?;
            require_yes(args, &format!("delete task `{}`", display_name(&task)))?;
            let data = engine("schedule.delete", json!({"id":task["id"]}))?;
            Ok((
                data,
                format!("{}: {}", display_name(&task), t("deleted", "eliminada")),
            ))
        }
        "create" => create(args),
        "notify" => notify(args),
        other => Err(Failure::Usage(format!(
            "unknown schedule command `{other}`"
        ))),
    }
}

fn describe_task(task: &Value) -> String {
    let mut lines = vec![
        format!("id: {}", task["id"].as_str().unwrap_or("?")),
        format!("name: {}", display_name(task)),
        format!("kind: {}", task["kind"].as_str().unwrap_or("?")),
        format!("folder: {}", task_folder(task).unwrap_or("-")),
        format!("state: {}", task_state(task)),
        format!(
            "schedule: {} {}{}",
            task["frequency"].as_str().unwrap_or("?"),
            task["time"].as_str().unwrap_or("?"),
            match task["frequency"].as_str() {
                Some("weekly") => format!(" {}", task["weekday"].as_str().unwrap_or("Mon")),
                Some("monthly") => format!(" day {}", number(&task["day_of_month"]).max(1)),
                _ => String::new(),
            }
        ),
        format!(
            "next run: {}",
            optional_time(&task["timer"]["next_run_unix_seconds"])
        ),
    ];
    if is_cleanup_rule(task) {
        lines.push(format!(
            "minimum age: {} days",
            number(&task["minimum_age_days"])
        ));
        let exclusions: Vec<&str> = task["exclusions"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        if !exclusions.is_empty() {
            lines.push(format!("exclusions: {}", exclusions.join(", ")));
        }
    }
    lines.push(format!(
        "notify execution: {}",
        on_off(task["notify_execution"] == true)
    ));
    lines.push(format!(
        "notify result: {}",
        on_off(task["notify_result"] == true)
    ));
    lines.push(format!(
        "plan: {}",
        current_plan(task).unwrap_or_else(|| "none (run `cleanit schedule simulate`)".into())
    ));
    let last = &task["last_result"];
    if !last.is_null() {
        lines.push(format!(
            "last run: {} {}",
            optional_time(&last["started_at"]),
            last["status"].as_str().unwrap_or("?")
        ));
    }
    lines.join("\n")
}

fn on_off(value: bool) -> &'static str {
    if value {
        "on"
    } else {
        "off"
    }
}

fn require_yes(args: &Args, action: &str) -> Result<(), Failure> {
    if args.flag("--yes") {
        Ok(())
    } else {
        Err(Failure::Confirm(
            "confirmation_required".into(),
            format!("add --yes to {action}"),
        ))
    }
}

fn require_plan(args: &Args, task: &Value) -> Result<String, Failure> {
    let id = task["id"].as_str().unwrap_or("TASK");
    let Some(current) = current_plan(task) else {
        return Err(Failure::Confirm(
            "simulation_required".into(),
            format!("no current simulation; run `cleanit schedule simulate {id}` first"),
        ));
    };
    match args.value("--plan") {
        None => Err(Failure::Confirm(
            "plan_required".into(),
            format!("add --plan {current} after reviewing `cleanit schedule simulate {id}`"),
        )),
        Some(plan) if plan == current => Ok(current),
        Some(_) => Err(Failure::Confirm(
            "plan_stale".into(),
            format!("the plan does not match the current simulation; run `cleanit schedule simulate {id}` again"),
        )),
    }
}

fn simulate(args: &Args) -> CliResult {
    args.allow(&["--limit"])?;
    args.expect_positionals(3)?;
    let limit = args.number("--limit", DEFAULT_LIMIT)?;
    let task = resolve_task(args.positional(2, "TASK")?)?;
    let id = task["id"].as_str().unwrap_or("").to_string();
    let mut data = engine("schedule.simulate", json!({"id":id}))?;
    if let Some(object) = data.as_object_mut() {
        // Full candidate lists can be large; keep the sample and counts.
        object.remove("entries");
        object.remove("candidates");
    }
    let plan = data["revision"].as_str().unwrap_or("").to_string();
    data["plan"] = json!(plan);
    let count = number(&data["candidate_count"]);
    let bytes = human_bytes(number(&data["estimated_bytes"]));
    let mut text = if is_cleanup_rule(&task) {
        format!(
            "{}: {count} {} ({bytes}) {}",
            display_name(&task),
            t("files", "archivos"),
            t("would be moved to Trash", "se enviarían a la Papelera")
        )
    } else {
        format!(
            "{}: {count} {} ({bytes})",
            display_name(&task),
            t("files would be analyzed", "archivos se analizarían")
        )
    };
    for item in data["sample"].as_array().into_iter().flatten().take(limit) {
        text.push_str(&format!(
            "\n  {:>9}  {}",
            human_bytes(number(&item["logical_bytes"])),
            item["relative_path"].as_str().unwrap_or("?")
        ));
    }
    if let Some(reasons) = data["partial_reasons"].as_array().filter(|r| !r.is_empty()) {
        text.push_str(&format!(
            "\n{}: {}",
            t("Partial result", "Resultado parcial"),
            reasons
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    text.push_str(&format!("\nplan: {plan}"));
    if is_cleanup_rule(&task) {
        let next = if task["enabled"] == true && task["paused"] != true {
            format!("cleanit schedule run {id} --yes")
        } else {
            format!("cleanit schedule run {id} --plan {plan} --yes")
        };
        text.push_str(&format!("\n{}: {next}", t("Next", "Siguiente")));
    }
    Ok((data, text))
}

fn run_task(args: &Args) -> CliResult {
    args.allow(&["--plan", "--yes"])?;
    args.expect_positionals(3)?;
    let task = resolve_task(args.positional(2, "TASK")?)?;
    let id = task["id"].clone();
    let active = task["enabled"] == true && task["paused"] != true;
    let mut input = json!({"id":id});
    if is_cleanup_rule(&task) {
        if !active {
            let plan = require_plan(args, &task)?;
            input["confirmed"] = json!(true);
            input["revision"] = json!(plan);
        }
        require_yes(
            args,
            &format!(
                "move the eligible files of `{}` to the Trash",
                display_name(&task)
            ),
        )?;
    }
    let data = engine("schedule.run", input)?;
    let result = &data["last_result"];
    let mut text = format!(
        "{}: {}",
        display_name(&task),
        result["status"].as_str().unwrap_or("?")
    );
    let outcome = &result["result"];
    if is_cleanup_rule(&task) {
        text.push_str(&format!(
            " — {} {}, {} {}",
            number(&outcome["trashed"]),
            t("sent to Trash", "enviados a la Papelera"),
            number(&outcome["omitted"]),
            t("skipped", "omitidos")
        ));
    } else if !outcome["totals"].is_null() {
        text.push_str(&format!(
            " — {} {}, {}",
            number(&outcome["totals"]["files"]),
            t("files", "archivos"),
            human_bytes(number(&outcome["totals"]["logical_bytes"]))
        ));
    }
    Ok((data, text))
}

fn activate(args: &Args) -> CliResult {
    args.allow(&["--plan", "--yes"])?;
    args.expect_positionals(3)?;
    let task = resolve_task(args.positional(2, "TASK")?)?;
    let plan = require_plan(args, &task)?;
    if is_cleanup_rule(&task) {
        require_yes(
            args,
            &format!(
                "let `{}` move files to the Trash on its schedule",
                display_name(&task)
            ),
        )?;
    }
    let data = engine(
        "schedule.activate",
        json!({"id":task["id"],"revision":plan}),
    )?;
    let text = format!(
        "{}: {} ({} {})",
        display_name(&task),
        t("active", "activa"),
        t("next run", "próxima ejecución"),
        optional_time(
            &resolve_task(task["id"].as_str().unwrap_or(""))?["timer"]["next_run_unix_seconds"]
        )
    );
    Ok((data, text))
}

fn on_off_value(args: &Args, name: &str) -> Result<Option<bool>, Failure> {
    match args.value(name) {
        None => Ok(None),
        Some("on" | "true" | "yes") => Ok(Some(true)),
        Some("off" | "false" | "no") => Ok(Some(false)),
        Some(other) => Err(Failure::Usage(format!(
            "`{name}` must be on or off, not `{other}`"
        ))),
    }
}

fn notify(args: &Args) -> CliResult {
    args.allow(&["--execution", "--result"])?;
    args.expect_positionals(3)?;
    let task = resolve_task(args.positional(2, "TASK")?)?;
    let mut input = json!({"id":task["id"]});
    let execution = on_off_value(args, "--execution")?;
    let result = on_off_value(args, "--result")?;
    if execution.is_none() && result.is_none() {
        return Err(Failure::Usage(
            "pass --execution on|off and/or --result on|off".into(),
        ));
    }
    if let Some(value) = execution {
        input["notify_execution"] = json!(value);
    }
    if let Some(value) = result {
        input["notify_result"] = json!(value);
    }
    let data = engine("schedule.notifications", input)?;
    let text = format!(
        "{}: notify execution {}, notify result {}",
        display_name(&task),
        on_off(data["notify_execution"] == true),
        on_off(data["notify_result"] == true)
    );
    Ok((data, text))
}

fn create(args: &Args) -> CliResult {
    args.allow(&[
        "--kind",
        "--folder",
        "--name",
        "--frequency",
        "--time",
        "--weekday",
        "--day",
        "--min-age-days",
        "--exclude",
        "--notify-execution",
        "--notify-result",
    ])?;
    args.expect_positionals(2)?;
    let kind = args
        .value("--kind")
        .ok_or_else(|| Failure::Usage("missing --kind scan|rule".into()))?;
    let folder = args
        .value("--folder")
        .ok_or_else(|| Failure::Usage("missing --folder PATH".into()))?;
    let folder = absolute(folder)?;
    let mut input = json!({
        "kind": kind,
        "name": args.value("--name").unwrap_or(""),
        "frequency": args.value("--frequency").unwrap_or("weekly"),
        "time": args.value("--time").unwrap_or("09:00"),
        "timezone": "local",
        "weekday": args.value("--weekday").unwrap_or("Mon"),
        "day_of_month": args.number("--day", 1)?,
        "notify_execution": args.flag("--notify-execution"),
        "notify_result": args.flag("--notify-result"),
    });
    match kind {
        "scan" => {
            if args.value("--min-age-days").is_some() || !args.all("--exclude").is_empty() {
                return Err(Failure::Usage(
                    "--min-age-days and --exclude only apply to rules".into(),
                ));
            }
            input["scope"] = json!(folder);
        }
        "rule" => {
            let age = args
                .value("--min-age-days")
                .ok_or_else(|| Failure::Usage("rules need --min-age-days N".into()))?;
            input["category"] = json!("folder");
            input["locations"] = json!([folder]);
            input["minimum_age_days"] = json!(age
                .parse::<u64>()
                .map_err(|_| Failure::Usage("`--min-age-days` must be a number".into()))?);
            input["exclusions"] = json!(args.all("--exclude"));
        }
        other => return Err(Failure::Usage(format!("unknown kind `{other}`"))),
    }
    let data = engine("schedule.create", input)?;
    let id = data["id"].as_str().unwrap_or("?");
    let text = format!(
        "{}: {id} ({})\n{}: cleanit schedule simulate {id}",
        t("Created", "Creada"),
        t("inactive", "inactiva"),
        t("Next", "Siguiente")
    );
    Ok((data, text))
}

fn absolute(path: &str) -> Result<String, Failure> {
    let path = PathBuf::from(path);
    let path = if path.is_absolute() {
        path
    } else {
        std::env::current_dir()
            .map_err(|_| Failure::Usage("cannot resolve the current folder".into()))?
            .join(path)
    };
    let path = path.canonicalize().unwrap_or(path);
    path.to_str()
        .map(str::to_owned)
        .ok_or_else(|| Failure::Usage("the folder path must be valid UTF-8".into()))
}

// ------------------------------------------------------------ manual cleanup

fn plans_dir() -> Result<PathBuf, Failure> {
    let base = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")))
        .ok_or_else(|| Failure::Engine("state_unavailable".into()))?;
    let dir = base.join("cleanit").join("cli-plans");
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dir)
        .map_err(|_| Failure::Engine("state_unavailable".into()))?;
    let meta =
        fs::symlink_metadata(&dir).map_err(|_| Failure::Engine("state_unavailable".into()))?;
    if !meta.is_dir() || meta.uid() != unsafe { libc::geteuid() } || meta.mode() & 0o077 != 0 {
        return Err(Failure::Engine("state_unavailable".into()));
    }
    Ok(dir)
}

fn plan_path(id: &str) -> Result<PathBuf, Failure> {
    if id.len() != 32 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(Failure::Engine("plan_not_found".into()));
    }
    Ok(plans_dir()?.join(format!("{id}.json")))
}

fn prune_plans() {
    let Ok(dir) = plans_dir() else { return };
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let expired = fs::read(entry.path())
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
            .and_then(|plan| plan["created_at"].as_u64())
            .is_none_or(|created| created.saturating_add(PLAN_TTL_SECONDS) < now());
        if expired {
            let _ = fs::remove_file(entry.path());
        }
    }
}

fn save_plan(plan: &Value) -> Result<(), Failure> {
    let id = plan["plan"].as_str().unwrap_or("");
    let path = plan_path(id)?;
    let tmp = path.with_extension("tmp");
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(&tmp)
        .map_err(|_| Failure::Engine("state_unavailable".into()))?;
    file.write_all(plan.to_string().as_bytes())
        .and_then(|()| file.sync_all())
        .map_err(|_| Failure::Engine("state_unavailable".into()))?;
    fs::rename(&tmp, &path).map_err(|_| Failure::Engine("state_unavailable".into()))
}

fn load_plan(id: &str) -> Result<Value, Failure> {
    let bytes = fs::read(plan_path(id)?).map_err(|_| Failure::Engine("plan_not_found".into()))?;
    let plan: Value =
        serde_json::from_slice(&bytes).map_err(|_| Failure::Engine("plan_not_found".into()))?;
    if plan["created_at"]
        .as_u64()
        .is_none_or(|created| created.saturating_add(PLAN_TTL_SECONDS) < now())
    {
        return Err(Failure::Engine("plan_not_found".into()));
    }
    Ok(plan)
}

fn clean(args: &Args, sub: &str) -> CliResult {
    prune_plans();
    match sub {
        "scan" => clean_scan(args),
        "files" => clean_files(args),
        "preview" => clean_preview(args),
        "apply" => clean_apply(args),
        other => Err(Failure::Usage(format!("unknown clean command `{other}`"))),
    }
}

/// Selection sent to `clean.groups.preview`: every group not excluded, with
/// every file except the excluded ids.
fn selection(plan: &Value) -> Vec<Value> {
    let excluded: Vec<Value> = plan["excluded_ids"].as_array().cloned().unwrap_or_default();
    let excluded_groups: Vec<&str> = plan["excluded_groups"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    plan["groups"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|g| {
            g["manifest_id"].is_string()
                && !excluded_groups.contains(&g["name"].as_str().unwrap_or(""))
        })
        .map(|g| {
            let prefix = format!("{}:", g["manifest_id"].as_str().unwrap_or(""));
            let mine: Vec<&Value> = excluded
                .iter()
                .filter(|id| id.as_str().is_some_and(|id| id.starts_with(&prefix)))
                .collect();
            json!({"manifest_id":g["manifest_id"],"all":true,"excluded_ids":mine})
        })
        .collect()
}

fn preview_plan(plan: &mut Value) -> Result<(), Failure> {
    let groups = selection(plan);
    plan["preview"] = if groups.is_empty() {
        json!({"previews":[],"totals":{"items":0,"estimate_bytes":"0"},"partial":false})
    } else {
        engine("clean.groups.preview", json!({"groups":groups}))?
    };
    save_plan(plan)
}

fn plan_summary(plan: &Value, limit: usize) -> String {
    let id = plan["plan"].as_str().unwrap_or("?");
    let totals = &plan["preview"]["totals"];
    let mut text = format!(
        "{} {} ({}) {}",
        number(&totals["items"]),
        t("files", "archivos"),
        human_bytes(number(&totals["estimate_bytes"])),
        t("would be moved to Trash", "se enviarían a la Papelera")
    );
    let excluded_groups: Vec<&str> = plan["excluded_groups"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    for group in plan["groups"].as_array().into_iter().flatten() {
        let name = group["name"].as_str().unwrap_or("?");
        let note = if let Some(error) = group["error"].as_str() {
            format!("error: {error}")
        } else if excluded_groups.contains(&name) {
            t("excluded", "excluido")
        } else {
            format!(
                "{} {}, {}",
                number(&group["files"]),
                t("files", "archivos"),
                human_bytes(number(&group["estimate_bytes"]))
            )
        };
        text.push_str(&format!(
            "\n  [{name}] {note}  {}",
            group["path"].as_str().unwrap_or("")
        ));
        if excluded_groups.contains(&name) {
            continue;
        }
        for entry in group["sample"].as_array().into_iter().flatten().take(limit) {
            let skipped = plan["excluded_ids"]
                .as_array()
                .is_some_and(|ids| ids.contains(&entry["id"]));
            text.push_str(&format!(
                "\n    {}{:>9}  {}  ({})",
                if skipped { "x " } else { "  " },
                human_bytes(number(&entry["logical_bytes"])),
                entry["relative_path"].as_str().unwrap_or("?"),
                entry["id"].as_str().unwrap_or("?")
            ));
        }
    }
    let excluded = plan["excluded_ids"].as_array().map_or(0, Vec::len);
    if excluded > 0 {
        text.push_str(&format!(
            "\n{}: {excluded}",
            t("Excluded files", "Archivos excluidos")
        ));
    }
    if plan["preview"]["partial"] == true {
        text.push_str(&format!(
            "\n{}",
            t(
                "Some groups could not be prepared.",
                "Algunos grupos no se pudieron preparar."
            )
        ));
    }
    text.push_str(&format!(
        "\nplan: {id}\n{}: cleanit clean files {id} | cleanit clean apply {id} --yes",
        t("Next", "Siguiente")
    ));
    text
}

fn public_plan(plan: &Value) -> Value {
    let mut public = plan.clone();
    if let Some(object) = public.as_object_mut() {
        // The engine previews carry internal tokens; agents only need totals.
        object.remove("preview");
    }
    public["totals"] = plan["preview"]["totals"].clone();
    public["partial"] = plan["preview"]["partial"].clone();
    public
}

fn clean_scan(args: &Args) -> CliResult {
    args.allow(&["--folder", "--limit"])?;
    args.expect_positionals(3)?;
    let category = args.positional(2, "category (cache, temporary or personal)")?;
    let limit = args.number("--limit", DEFAULT_LIMIT)?;
    let folders = args.all("--folder");
    let input = match category {
        "personal" => {
            if folders.is_empty() {
                return Err(Failure::Usage(
                    "personal cleanup needs at least one --folder".into(),
                ));
            }
            let roots = folders
                .iter()
                .map(|f| absolute(f))
                .collect::<Result<Vec<_>, _>>()?;
            json!({"category":"personal","roots":roots})
        }
        "cache" | "temporary" => {
            if !folders.is_empty() {
                return Err(Failure::Usage(format!(
                    "{category} uses fixed locations; remove --folder"
                )));
            }
            json!({"category":category})
        }
        other => return Err(Failure::Usage(format!("unknown category `{other}`"))),
    };
    let scan = engine("clean.groups.scan", input)?;
    let groups: Vec<Value> = scan["groups"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|g| {
            let entries = g["scan"]["entries"].as_array().cloned().unwrap_or_default();
            json!({
                "name": g["name"], "path": g["path"],
                "manifest_id": g["scan"]["manifest_id"],
                "files": g["scan"]["totals"]["files"],
                "estimate_bytes": g["estimate_bytes"],
                "error": g["error"],
                "sample": entries.iter().take(DEFAULT_LIMIT.max(limit)).map(|e| json!({
                    "id": e["id"], "relative_path": e["relative_path"],
                    "logical_bytes": e["logical_bytes"], "modified_unix": e["modified_unix"]
                })).collect::<Vec<_>>(),
            })
        })
        .collect();
    let mut plan = json!({
        "plan": cleaning::random_id(),
        "created_at": now(),
        "category": category,
        "groups": groups,
        "excluded_ids": [],
        "excluded_groups": [],
        "scan_partial": scan["partial"],
    });
    preview_plan(&mut plan)?;
    let text = plan_summary(&plan, limit);
    Ok((public_plan(&plan), text))
}

fn clean_files(args: &Args) -> CliResult {
    args.allow(&["--group", "--limit", "--cursor"])?;
    args.expect_positionals(3)?;
    let plan = load_plan(args.positional(2, "PLAN")?)?;
    let limit = args.number("--limit", 50)?.clamp(1, 500);
    let cursor = args.number("--cursor", 0)?;
    let groups: Vec<&Value> = plan["groups"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|g| g["manifest_id"].is_string())
        .collect();
    let group = match args.value("--group") {
        Some(name) => groups
            .iter()
            .find(|g| g["name"].as_str() == Some(name))
            .ok_or_else(|| Failure::Usage(format!("no group named `{name}` in this plan")))?,
        None => match groups.as_slice() {
            [only] => only,
            [] => return Err(Failure::Engine("plan_has_no_files".into())),
            many => {
                return Err(Failure::Usage(format!(
                    "this plan has several groups; add --group with one of: {}",
                    many.iter()
                        .filter_map(|g| g["name"].as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                )))
            }
        },
    };
    let mut data = engine(
        "clean.page",
        json!({"manifest_id":group["manifest_id"],"cursor":cursor,"page_size":limit}),
    )?;
    let entries: Vec<Value> = data["entries"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|e| {
            json!({"id":e["id"],"relative_path":e["relative_path"],"path":e["path"],
                   "logical_bytes":e["logical_bytes"],"modified_unix":e["modified_unix"]})
        })
        .collect();
    let excluded: Vec<&str> = plan["excluded_ids"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let mut text = format!(
        "[{}] {}",
        group["name"].as_str().unwrap_or("?"),
        group["path"].as_str().unwrap_or("")
    );
    for entry in &entries {
        let id = entry["id"].as_str().unwrap_or("?");
        text.push_str(&format!(
            "\n  {}{:>9}  {}  {}  ({id})",
            if excluded.contains(&id) { "x " } else { "  " },
            human_bytes(number(&entry["logical_bytes"])),
            optional_time(&entry["modified_unix"]),
            entry["relative_path"].as_str().unwrap_or("?"),
        ));
    }
    if let Some(next) = data["next_cursor"].as_u64() {
        text.push_str(&format!("\n{}: --cursor {next}", t("More", "Más")));
    }
    data["entries"] = json!(entries);
    data["group"] = group["name"].clone();
    Ok((data, text))
}

fn clean_preview(args: &Args) -> CliResult {
    args.allow(&["--exclude", "--exclude-group", "--limit"])?;
    args.expect_positionals(3)?;
    let mut plan = load_plan(args.positional(2, "PLAN")?)?;
    let limit = args.number("--limit", DEFAULT_LIMIT)?;
    let names: Vec<&str> = plan["groups"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|g| g["name"].as_str())
        .collect();
    let excluded_groups = args.all("--exclude-group");
    if let Some(unknown) = excluded_groups
        .iter()
        .find(|g| !names.contains(&g.as_str()))
    {
        return Err(Failure::Usage(format!(
            "no group named `{unknown}` in this plan"
        )));
    }
    let manifests: Vec<String> = plan["groups"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|g| g["manifest_id"].as_str().map(|m| format!("{m}:")))
        .collect();
    let excluded = args.all("--exclude");
    if let Some(unknown) = excluded
        .iter()
        .find(|id| !manifests.iter().any(|m| id.starts_with(m.as_str())))
    {
        return Err(Failure::Usage(format!(
            "file id `{unknown}` is not part of this plan"
        )));
    }
    plan["excluded_ids"] = json!(excluded);
    plan["excluded_groups"] = json!(excluded_groups);
    preview_plan(&mut plan)?;
    let text = plan_summary(&plan, limit);
    Ok((public_plan(&plan), text))
}

fn clean_apply(args: &Args) -> CliResult {
    args.allow(&["--yes"])?;
    args.expect_positionals(3)?;
    let id = args.positional(2, "PLAN")?.to_string();
    let plan = load_plan(&id)?;
    let previews: Vec<Value> = plan["preview"]["previews"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|p| p["error"].is_null())
        .cloned()
        .collect();
    if previews.is_empty() {
        return Err(Failure::Engine("plan_has_no_files".into()));
    }
    require_yes(
        args,
        &format!(
            "move {} files to the Trash",
            number(&plan["preview"]["totals"]["items"])
        ),
    )?;
    let data = engine(
        "clean.groups.apply",
        json!({"previews":previews,"confirmed":true}),
    )?;
    let _ = fs::remove_file(plan_path(&id)?);
    let text = format!(
        "{} {}, {} {}",
        number(&data["totals"]["trashed"]),
        t("sent to Trash", "enviados a la Papelera"),
        number(&data["totals"]["omitted"]),
        t("skipped", "omitidos")
    );
    Ok((data, text))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(values: &[&str]) -> Vec<String> {
        values.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn parses_values_flags_and_positionals() {
        let args = Args::parse(&strings(&[
            "clean",
            "scan",
            "personal",
            "--folder",
            "/a",
            "--folder=/b",
            "--json",
        ]))
        .unwrap();
        assert_eq!(args.positionals, ["clean", "scan", "personal"]);
        assert_eq!(args.all("--folder"), ["/a", "/b"]);
        assert!(args.flag("--json"));
        assert!(Args::parse(&strings(&["schedule", "--bogus"])).is_err());
        assert!(Args::parse(&strings(&["schedule", "run", "x", "--plan"])).is_err());
    }

    #[test]
    fn options_are_checked_per_command() {
        let args = Args::parse(&strings(&["schedule", "list", "--yes"])).unwrap();
        assert!(matches!(args.allow(&[]), Err(Failure::Usage(_))));
        assert!(args.allow(&["--yes"]).is_ok());
    }

    #[test]
    fn plans_follow_the_current_simulation() {
        let fresh = json!({"revision":"r1","simulation":{"revision":"r1","created_at":now()}});
        assert_eq!(current_plan(&fresh).as_deref(), Some("r1"));
        let changed = json!({"revision":"r2","simulation":{"revision":"r1","created_at":now()}});
        assert_eq!(current_plan(&changed), None);
        let old = json!({"revision":"r1","simulation":{"revision":"r1","created_at":1}});
        assert_eq!(current_plan(&old), None);
        let cancelled = json!({"revision":"r1","simulation":{"revision":"r1","created_at":now(),"state":"cancelled"}});
        assert_eq!(current_plan(&cancelled), None);
    }

    #[test]
    fn selection_excludes_groups_and_files_by_manifest() {
        let plan = json!({
            "groups":[{"name":"A","manifest_id":"m1"},{"name":"B","manifest_id":"m2"},{"name":"C","manifest_id":null}],
            "excluded_ids":["m1:3","m2:1"], "excluded_groups":["B"]
        });
        assert_eq!(
            selection(&plan),
            vec![json!({"manifest_id":"m1","all":true,"excluded_ids":["m1:3"]})]
        );
    }

    #[test]
    fn formats_bytes_in_decimal_units() {
        assert_eq!(human_bytes(512), "512 B");
        assert_eq!(human_bytes(1_500_000), "1.5 MB");
    }
}
