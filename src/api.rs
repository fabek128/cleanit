use crate::{cleaning, explore, groups, inventory, rules, schedule, service, trash, work};
use serde_json::{json, Value};
use std::io::{self, Read};
use std::process::ExitCode;

pub(crate) fn dispatch(operation: &str, input: &Value) -> Result<Value, String> {
    if matches!(operation, "work.watch" | "inventory.watch") {
        work::exit_with_parent()?;
    }
    match operation {
        "work.status" => return work::status(),
        "work.watch" => return work::watch(),
        "work.cancel" | "clean.cancel" => return work::cancel(input["id"].as_str()),
        _ => {}
    }

    let _lock = matches!(
        operation,
        "clean.scan"
            | "clean.preview"
            | "clean.apply"
            | "clean.retry"
            | "clean.groups.scan"
            | "clean.groups.preview"
            | "clean.groups.apply"
            | "clean.groups.retry"
            | "trash.list"
            | "trash.empty"
            | "explore.scan"
    )
    .then(|| work::lock(operation))
    .transpose()?;

    inventory::dispatch(operation, input)
        .or_else(|| cleaning::dispatch(operation, input))
        .or_else(|| groups::dispatch(operation, input))
        .or_else(|| rules::dispatch(operation, input))
        .or_else(|| trash::dispatch(operation, input))
        .or_else(|| schedule::dispatch(operation, input))
        .or_else(|| service::dispatch(operation, input))
        .or_else(|| explore::dispatch(operation, input))
        .unwrap_or_else(|| Err("unknown-operation".into()))
}

fn read_input(payload: Option<&String>) -> Result<Value, String> {
    const INPUT_LIMIT: usize = 1024 * 1024;
    let payload = match payload.map(String::as_str) {
        Some("-") => {
            let mut payload = String::new();
            io::stdin()
                .take(INPUT_LIMIT as u64 + 1)
                .read_to_string(&mut payload)
                .map_err(|error| error.to_string())?;
            payload
        }
        Some(payload) => payload.into(),
        None => return Ok(json!({})),
    };
    if payload.len() > INPUT_LIMIT {
        return Err("input-too-large".into());
    }
    let input: Value = serde_json::from_str(&payload).map_err(|error| error.to_string())?;
    if !input.is_object() {
        return Err("expected-object".into());
    }
    Ok(input)
}

pub(crate) fn run(args: &[String]) -> ExitCode {
    let operation = args.first().map_or("", String::as_str);
    let result = match args.len() {
        1 | 2 => read_input(args.get(1)).and_then(|input| dispatch(operation, &input)),
        _ => Err("expected-operation-and-optional-json".into()),
    };
    match result {
        Ok(data) => {
            println!(
                "{}",
                json!({ "version": 1, "operation": operation, "ok": true, "data": data })
            );
            ExitCode::SUCCESS
        }
        Err(detail) => {
            let code = match detail.as_str() {
                "work-busy" | "unknown-operation" | "no-active-work" | "work-changed" => &detail,
                _ => "operation-failed",
            };
            println!(
                "{}",
                json!({ "version": 1, "operation": operation, "ok": false,
                                    "error": { "code": code, "detail": detail } })
            );
            ExitCode::FAILURE
        }
    }
}
