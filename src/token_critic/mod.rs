//! Read-only usage critique. Scenarios are conditional estimates, never billing or approval.
pub mod telemetry;
pub use telemetry::Request;

use chrono::Utc;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::io::Write;
use std::path::Path;

use crate::config::Config;

fn n(row: &Value, key: &str) -> u64 {
    row[key].as_u64().unwrap_or(0)
}

pub fn schema() -> Value {
    // The parser has defaults for bounds; the project itself must be supplied.
    let mut input_schema = json!(schemars::schema_for!(Request));
    input_schema["required"] = json!(["base_dir"]);
    json!({"tool":"token_critic","input_schema":input_schema,
        "contract":"Deterministic, read-only transcript critique; no GPU/model/API call. Explicit user enrollment permits periodic reviews during work. Output contains observed usage, heuristic recommendations and conditional non-additive savings scenarios; never exact subscription charges or automatic changes."})
}

fn reference_unit(session: &Value) -> Value {
    let calls = n(session, "calls");
    if calls == 0 {
        return Value::Null;
    }
    json!({"kind":"conditional_scenario","responses_avoided":1,
        "processed_input_tokens":n(session,"input_tokens")/calls,
        "uncached_input_tokens":n(session,"uncached_input_tokens")/calls,
        "output_tokens":n(session,"output_tokens")/calls,
        "assumptions":["One future model response is genuinely unnecessary and can be eliminated without losing required work.","Its usage resembles this session/model bucket's observed mean."],
        "not_measured_savings":true,"additive_with_other_scenarios":false,
        "billing_cost":null,"subscription_percentage":null})
}

pub fn recommendations(snapshot: &Value) -> Vec<Value> {
    let mut findings: Vec<(u64, Value)> = Vec::new();
    for session in snapshot["sessions"].as_array().into_iter().flatten() {
        let calls = n(session, "calls");
        let tool_calls = n(session, "tool_calls");
        let singles = n(session, "single_wrappers");
        let wrappers = n(session, "wrappers");
        let repeated = if session.get("repeated_work_candidates").is_some() {
            n(session, "repeated_work_candidates")
        } else {
            n(session, "repeated_inputs")
        };
        let large = n(session, "large_outputs");
        let polls = n(session, "polls");
        let context_sum = session
            .get("context_sum")
            .and_then(Value::as_u64)
            .unwrap_or_else(|| n(session, "input_tokens"));
        let mean = context_sum.checked_div(calls).unwrap_or(0);
        let output_mean = n(session, "output_tokens").checked_div(calls).unwrap_or(0);
        let mut add = |kind: &str, priority: &str, score: u64, observation: Value, action: &str| {
            findings.push((
                score,
                json!({"kind":kind,"priority":priority,"session_id":session["session_id"],
                "source":session["source"],"model":session["model"],"evidence":observation,
                "recommendation":action,"evidence_refs":session["evidence"],
                "savings_reference":reference_unit(session),
                "advisory":true,"automatically_applied":false}),
            ));
        };
        if singles >= 5 && singles * 2 >= wrappers {
            add(
                "singleton_code_mode",
                "high",
                singles * 10,
                json!({"single_literal_wrappers":singles,"wrappers":wrappers,"promise_batches":n(session,"promise_batches"),"basis":"source-pattern heuristic; dynamic inner calls are not observable here"}),
                "Combine known independent operations in one Code Mode execution and project their results before returning. For dependent reads/searches, use an advertised, configured cli_run.task. A wrapper count is not a model-step count; verify equivalent evidence before claiming savings.",
            );
        }
        if repeated >= 3 {
            add(
                "repeated_inputs",
                "high",
                repeated * 12,
                json!({"repeated_argument_candidates":repeated,"basis":"identical tool name and argument hashes; source revisions or task intent may justify repetition"}),
                "Inspect repeated candidates against source revisions and intent. Reuse still-current evidence; batch related lookups. Do not remove a necessary recheck or assume every repeated call was waste.",
            );
        }
        if large >= 3 {
            add(
                "large_outputs",
                "medium",
                large * 8,
                json!({"outputs_at_least_20000_characters":large,"tool_output_chars":n(session,"tool_output_chars"),"characters_are_not_tokens":true}),
                "Keep raw output in permanent evidence and return statuses plus the needed excerpts or structured projection. Use existing digest/trim or local evidence tools for bulk reading; retain failures and evidence paths.",
            );
        }
        if polls >= 5 && polls * 5 >= tool_calls {
            add(
                "polling",
                "medium",
                polls * 6,
                json!({"poll_or_wait_references":polls,"tool_calls":tool_calls,"basis":"heuristic; a legitimate bounded wait is not waste"}),
                "Use a bounded completion wait or event stream instead of short repeated status checks. Keep cancellation and required user-input handling available; compare actual model steps after changing the workflow.",
            );
        }
        if calls >= 5 && mean >= 64000 {
            add(
                "large_response_context",
                "medium",
                mean / 1000,
                json!({"mean_context_input_tokens":mean,"context_peak":n(session,"context_peak"),"cache_read_tokens":n(session,"cache_read_tokens"),"uncached_input_tokens":n(session,"uncached_input_tokens")}),
                "Give each next decision a precise goal and bounded evidence corpus. Keep bulky reusable evidence in permanent artifacts and send compact references/results. Inspect reviewer scope and avoid forwarding full histories; preserve the user's session and handoff policy.",
            );
        }
        if calls >= 5 && output_mean >= 2048 {
            add(
                "large_model_output",
                "medium",
                output_mean / 64,
                json!({"mean_output_tokens":output_mean,"reasoning_output_tokens":n(session,"reasoning_output_tokens"),"reasoning_already_in_output":true}),
                "Use a compact result contract with evidence paths and a stopping condition. Separate necessary reasoning from repetitive narration; do not suppress uncertainty, exact errors or required validation.",
            );
        }
    }
    findings.sort_by_key(|finding| std::cmp::Reverse(finding.0));
    let mut seen = std::collections::BTreeSet::new();
    findings
        .into_iter()
        .map(|(_, finding)| finding)
        .filter(|finding| seen.insert(finding["kind"].as_str().unwrap_or_default().to_owned()))
        .take(3)
        .collect()
}

fn comparison(previous: Option<&Value>, current: &Value) -> Value {
    let Some(old) = previous else {
        return json!({"status":"baseline","verified_savings":null});
    };
    let mut changes = serde_json::Map::new();
    for key in [
        "calls",
        "input_tokens",
        "uncached_input_tokens",
        "output_tokens",
        "tool_calls",
    ] {
        changes.insert(
            key.into(),
            json!({"previous":old["telemetry"]["totals"][key],"current":current["totals"][key]}),
        );
    }
    json!({"status":"observed_window_comparison","previous_generated_at":old["generated_at"],"changes":changes,
        "verified_savings":null,"causal_claim":false,
        "limitations":["Rolling windows may overlap; do not add their totals.","Workload, model mix, session activity and coverage can explain changes. A matched before/after experiment is required for verified savings."]})
}

/// Persist complete normalized metrics, returning a bounded summary suitable for repeated use.
pub fn run(cfg: &Config, request: Request) -> Result<Value, String> {
    if request.base_dir.trim().is_empty() {
        return Err("base_dir is required: supply the actual project directory, or use the CLI from that directory".into());
    }
    if !cfg.tool_enabled("token_critic") {
        return Err("token_critic is explicitly disabled in tools.disabled".into());
    }
    let telemetry = telemetry::collect(&request)?;
    let normalized = serde_json::to_vec(&request).map_err(|e| e.to_string())?;
    let key: String = Sha256::digest(&normalized)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let folder = cfg.runs_dir.join("token-critic").join(&key[..20]);
    std::fs::create_dir_all(&folder).map_err(|e| format!("create token report directory: {e}"))?;
    let latest = folder.join("latest.json");
    let previous = if latest.metadata().is_ok_and(|m| m.len() <= 16_777_216) {
        std::fs::read(&latest)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
    } else {
        None
    };
    let advice = recommendations(&telemetry);
    let generated = Utc::now().to_rfc3339();
    let comparison = comparison(previous.as_ref(), &telemetry);
    let report = json!({"tool":"token_critic","schema_version":1,"advisory":true,"approval":null,
        "generated_at":generated,"request":request,"telemetry":telemetry,"recommendations":advice,
        "comparison":comparison,"verified_savings":null,
        "accounting":"Provider-reported usage for observed responses. Cache semantics are provider-specific; reasoning is not added to output again. No exact dollars, subscription percentage or causal savings are inferred."});
    let mut file = tempfile::Builder::new()
        .prefix("report-")
        .suffix(".json")
        .tempfile_in(&folder)
        .map_err(|e| e.to_string())?;
    serde_json::to_writer_pretty(file.as_file_mut(), &report).map_err(|e| e.to_string())?;
    file.as_file_mut().flush().map_err(|e| e.to_string())?;
    let (_, path) = file.keep().map_err(|e| e.to_string())?;
    atomic_json(&latest, &report)?;
    let mut sessions = report["telemetry"]["sessions"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    sessions.sort_by_key(|s| {
        std::cmp::Reverse(n(s, "uncached_input_tokens").saturating_add(n(s, "output_tokens")))
    });
    sessions.truncate(3);
    let scenarios: Vec<Value> = sessions
        .iter()
        .map(|s| {
            json!({"session_id":s["session_id"],"model":s["model"],
        "one_response_processed_input":reference_unit(s)["processed_input_tokens"],
        "one_response_uncached_input":reference_unit(s)["uncached_input_tokens"],
        "one_response_output":reference_unit(s)["output_tokens"]})
        })
        .collect();
    let sessions: Vec<Value> = sessions
        .iter()
        .map(|s| {
            let mut row = serde_json::Map::new();
            for key in [
                "source",
                "session_id",
                "agent",
                "model",
                "calls",
                "input_tokens",
                "uncached_input_tokens",
                "cache_read_tokens",
                "output_tokens",
                "tool_calls",
                "context_peak",
            ] {
                row.insert(key.into(), s[key].clone());
            }
            Value::Object(row)
        })
        .collect();
    let compact_advice:Vec<Value>=report["recommendations"].as_array().into_iter().flatten().map(|f|{
        json!({"kind":f["kind"],"priority":f["priority"],"session_id":f["session_id"],"model":f["model"],
            "evidence":f["evidence"],"recommendation":f["recommendation"],
            "evidence_refs":f["evidence_refs"].as_array().map(|a|a.iter().take(1).cloned().collect::<Vec<_>>())})
    }).collect();
    let mut coverage = serde_json::Map::new();
    if let Some(values) = report["telemetry"]["coverage"].as_object() {
        for (key, value) in values {
            if value.is_boolean() || value.is_number() || value.is_string() {
                coverage.insert(key.clone(), value.clone());
            } else if matches!(key.as_str(), "gaps" | "errors" | "sources") {
                coverage.insert(
                    key.clone(),
                    json!(
                        value
                            .as_array()
                            .map(|a| a.iter().take(6).cloned().collect::<Vec<_>>())
                    ),
                );
            }
        }
    }
    Ok(
        json!({"tool":"token_critic","advisory":true,"approval":null,"generated_at":generated,
        "totals":report["telemetry"]["totals"],"coverage":coverage,
        "window_start":report["telemetry"]["window_start"],"window_end":report["telemetry"]["window_end"],
        "last_activity":report["telemetry"]["last_activity"],
        "top_sessions":sessions,"recommendations":compact_advice,"comparison":comparison,
        "savings_reference_units":scenarios,"scenario_assumptions":"Avoid one genuinely unnecessary response at that bucket's observed mean; hypothetical, non-additive, not subscription billing.",
        "verified_savings":null,"report_path":path,"latest_report":latest,
        "accounting":report["accounting"]}),
    )
}

fn atomic_json(path: &Path, value: &Value) -> Result<(), String> {
    let parent = path.parent().ok_or("report has no parent")?;
    let mut file = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
    serde_json::to_writer_pretty(file.as_file_mut(), value).map_err(|e| e.to_string())?;
    file.as_file_mut().flush().map_err(|e| e.to_string())?;
    file.persist(path).map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod recommend_tests;
