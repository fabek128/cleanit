//! Multi-group adapter for cache and temporary scans/cleanup.
//!
//! This module delegates all discovery, eligibility checks, manifests and destructive
//! operations to `rules` and `cleaning`; it does not add filesystem permissions of its own.

use crate::{cleaning, rules};
use serde_json::{json, Value};
use std::collections::HashSet;

const MAX_GROUPS: usize = 24;

pub(crate) fn dispatch(operation: &str, input: &Value) -> Option<Result<Value, String>> {
    let result = match operation {
        "clean.groups.scan" => scan(input),
        "clean.groups.preview" => preview(input),
        "clean.groups.apply" => apply(input),
        "clean.groups.retry" => retry(input),
        _ => return None,
    };
    Some(result)
}

fn err(code: &str) -> String {
    code.into()
}

fn dispatch_clean(operation: &str, input: &Value) -> Result<Value, String> {
    cleaning::dispatch(operation, input).ok_or_else(|| err("unknown_cleaning_operation"))?
}

fn scan(input: &Value) -> Result<Value, String> {
    let category = input
        .get("category")
        .and_then(Value::as_str)
        .ok_or_else(|| err("invalid_category"))?;
    if !matches!(category, "cache" | "temporary") {
        return Err(err("invalid_category"));
    }
    let locations = rules::dispatch("clean.locations", &json!({"category":category}))
        .ok_or_else(|| err("locations_unavailable"))??;
    let items = locations
        .get("items")
        .and_then(Value::as_array)
        .ok_or_else(|| err("locations_unavailable"))?;
    let mut groups = Vec::with_capacity(items.len().min(24));
    let mut partial = false;
    let mut total_estimate = 0u64;
    for item in items.iter().take(24) {
        let name = item.get("name").and_then(Value::as_str).unwrap_or("");
        let path = item.get("path").and_then(Value::as_str).unwrap_or("");
        let request = json!({"root":path,"category":category,"page_size":input.get("page_size").cloned().unwrap_or(json!(100))});
        match dispatch_clean("clean.scan", &request) {
            Ok(scan) => {
                let scan_partial = scan["state"] != "complete";
                partial |= scan_partial;
                let estimate = scan["totals"]["allocated_bytes"]
                    .as_str()
                    .and_then(|s| s.parse::<u64>().ok())
                    .unwrap_or(0);
                total_estimate = total_estimate.saturating_add(estimate);
                groups.push(json!({"name":name,"path":path,"scan":scan,"estimate_bytes":estimate.to_string(),"rule":{"category":category,"group":name}}));
                crate::work::progress(
                    json!({"group":{"name":name,"estimate_bytes":estimate.to_string()}}),
                );
            }
            Err(reason) => {
                partial = true;
                groups.push(json!({"name":name,"path":path,"scan":Value::Null,"estimate_bytes":Value::Null,"rule":{"category":category,"group":name},"error":reason}));
            }
        }
        if crate::work::cancelled() {
            partial = true;
            break;
        }
    }
    if items.len() > 24 {
        partial = true;
    }
    Ok(
        json!({"groups":groups,"totals":{"estimate_bytes":total_estimate.to_string()},"partial":partial}),
    )
}

fn selected_ids(group: &Value) -> Result<(String, Vec<Value>, bool, Vec<Value>), String> {
    let manifest_id = group
        .get("manifest_id")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| err("invalid_manifest"))?
        .to_owned();
    let is_all = group.get("all").and_then(Value::as_bool) == Some(true);
    let excluded = group
        .get("excluded_ids")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let ids = if is_all {
        let all = cleaning::group_entry_ids(&manifest_id)?;
        let excluded_set: HashSet<&str> = excluded.iter().filter_map(Value::as_str).collect();
        if excluded_set.len() != excluded.len() {
            return Err(err("invalid_selection"));
        }
        all.into_iter()
            .filter(|id| !excluded_set.contains(id.as_str().unwrap_or("")))
            .collect()
    } else {
        let ids = group
            .get("selected_ids")
            .and_then(Value::as_array)
            .cloned()
            .ok_or_else(|| err("invalid_selection"))?;
        let valid: HashSet<String> = cleaning::group_entry_ids(&manifest_id)?
            .into_iter()
            .filter_map(|id| id.as_str().map(str::to_owned))
            .collect();
        if ids
            .iter()
            .any(|id| id.as_str().is_none_or(|id| !valid.contains(id)))
        {
            return Err(err("invalid_selection"));
        }
        ids
    };
    Ok((manifest_id, ids, is_all, excluded))
}

fn preview(input: &Value) -> Result<Value, String> {
    let groups = input
        .get("groups")
        .and_then(Value::as_array)
        .ok_or_else(|| err("invalid_groups"))?;
    if groups.len() > 128 {
        return Err(err("too_many_groups"));
    }
    let mut previews = Vec::with_capacity(groups.len());
    let mut total_items = 0usize;
    let mut total_estimate = 0u64;
    let mut available = 0usize;
    let mut unavailable = 0usize;
    let mut partial = false;
    for group in groups {
        let source = group
            .get("manifest_id")
            .and_then(Value::as_str)
            .unwrap_or("");
        match selected_ids(group).and_then(|(manifest_id, ids, is_all, excluded)| {
            let prepared = dispatch_clean(
                "clean.preview",
                &json!({"manifest_id":manifest_id,"selected_ids":ids}),
            )?;
            let mut result = prepared;
            if is_all {
                result
                    .as_object_mut()
                    .ok_or_else(|| err("invalid_preview"))?
                    .remove("selected_ids");
                result["all"] = json!(true);
                result["excluded_ids"] = json!(excluded);
            }
            result["source_manifest"] = json!(source);
            Ok(result)
        }) {
            Ok(prepared) => {
                total_items += prepared["items"].as_u64().unwrap_or(0) as usize;
                total_estimate = total_estimate.saturating_add(
                    prepared["estimate_bytes"]
                        .as_str()
                        .and_then(|s| s.parse().ok())
                        .unwrap_or(0),
                );
                available += prepared["available_count"].as_u64().unwrap_or(0) as usize;
                unavailable += prepared["unavailable_count"].as_u64().unwrap_or(0) as usize;
                previews.push(prepared);
            }
            Err(reason) => {
                partial = true;
                previews.push(json!({"source_manifest":source,"error":reason}));
            }
        }
    }
    Ok(
        json!({"previews":previews,"totals":{"items":total_items,"estimate_bytes":total_estimate.to_string(),"available_count":available,"unavailable_count":unavailable},"partial":partial}),
    )
}

fn apply(input: &Value) -> Result<Value, String> {
    if input.get("confirmed").and_then(Value::as_bool) != Some(true) {
        return Err(err("confirmation_required"));
    }
    let previews = input
        .get("previews")
        .and_then(Value::as_array)
        .ok_or_else(|| err("invalid_previews"))?;
    if previews.len() > 128 {
        return Err(err("too_many_groups"));
    }
    let mut groups = Vec::with_capacity(previews.len());
    let mut trashed = 0usize;
    let mut omitted = 0usize;
    let mut partial = false;
    for prepared in previews {
        let source = prepared
            .get("manifest_id")
            .and_then(Value::as_str)
            .or_else(|| prepared.get("source_manifest").and_then(Value::as_str))
            .unwrap_or("")
            .to_owned();
        let operation = (|| -> Result<(String, Value), String> {
            let manifest_id = prepared
                .get("manifest_id")
                .and_then(Value::as_str)
                .or_else(|| prepared.get("source_manifest").and_then(Value::as_str))
                .ok_or_else(|| err("invalid_manifest"))?;
            let revision = prepared
                .get("revision")
                .and_then(Value::as_u64)
                .ok_or_else(|| err("revision_required"))?;
            let ids = if prepared.get("all").and_then(Value::as_bool) == Some(true) {
                cleaning::group_selection(manifest_id, revision)?
            } else {
                let ids = prepared
                    .get("selected_ids")
                    .and_then(Value::as_array)
                    .cloned()
                    .ok_or_else(|| err("invalid_selection"))?;
                let valid: HashSet<String> = cleaning::group_entry_ids(manifest_id)?
                    .into_iter()
                    .filter_map(|id| id.as_str().map(str::to_owned))
                    .collect();
                if ids
                    .iter()
                    .any(|id| id.as_str().is_none_or(|id| !valid.contains(id)))
                {
                    return Err(err("invalid_selection"));
                }
                ids
            };
            let request = json!({"manifest_id":manifest_id,"revision":revision,"selected_ids":ids,"destination":"trash","confirmation_token":prepared["confirmation_token"],"confirmed":true});
            let receipt = dispatch_clean("clean.apply", &request)?;
            Ok((manifest_id.to_owned(), receipt))
        })();
        match operation {
            Ok((manifest_id, receipt)) => {
                trashed += receipt["trashed"].as_u64().unwrap_or(0) as usize;
                omitted += receipt["omitted"].as_u64().unwrap_or(0) as usize;
                partial |= receipt["omitted"].as_u64().unwrap_or(0) > 0;
                groups.push(json!({"manifest_id":manifest_id,"receipt":receipt}));
            }
            Err(reason) => {
                partial = true;
                groups.push(json!({"manifest_id":source,"error":reason}));
            }
        }
    }
    Ok(json!({"groups":groups,"totals":{"trashed":trashed,"omitted":omitted},"partial":partial}))
}

fn retry(input: &Value) -> Result<Value, String> {
    let manifests = input["manifests"].as_array().ok_or("invalid_groups")?;
    if manifests.len() > MAX_GROUPS {
        return Err(err("too_many_groups"));
    }
    let mut groups = Vec::new();
    let mut failures = Vec::new();
    for manifest_id in manifests.iter().filter_map(Value::as_str) {
        match dispatch_clean("clean.retry", &json!({"manifest_id": manifest_id})) {
            Ok(data)
                if data["retry_ids"]
                    .as_array()
                    .is_some_and(|ids| !ids.is_empty()) =>
            {
                groups.push(json!({"manifest_id": manifest_id, "selected_ids":data["retry_ids"]}));
            }
            Ok(_) => {}
            Err(reason) => failures.push(json!({"manifest_id":manifest_id, "error":reason})),
        }
    }
    Ok(json!({"groups":groups,"errors":failures}))
}
