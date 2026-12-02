//! Source-specific response accounting. Unknown provider usage stays unknown.
use crate::CaptureFormat;
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeSet;

#[derive(Debug, Default, Serialize)]
pub struct Usage {
    pub model_responses: Option<u64>,
    pub tool_calls: Option<u64>,
    pub output_tokens: Option<u64>,
    pub mean_context_tokens: Option<u64>,
}

/// Counts provider records once. Reasoning is included in output, never added twice.
pub fn measure(format: CaptureFormat, bytes: &[u8]) -> Result<Usage, String> {
    let mut result = Usage::default();
    let mut seen = BTreeSet::new();
    let mut contexts = Vec::new();
    let mut outputs = Vec::new();
    if matches!(
        format,
        CaptureFormat::HermesExport | CaptureFormat::CodexHookPrompt
    ) {
        return Ok(result);
    }
    if matches!(
        format,
        CaptureFormat::CodexJsonl | CaptureFormat::ClaudeJsonl
    ) {
        result.tool_calls = Some(0);
    }
    let mut tools = BTreeSet::new();
    let mut response_payloads = std::collections::BTreeMap::new();
    for line in std::str::from_utf8(bytes)
        .map_err(|e| e.to_string())?
        .lines()
    {
        if line.trim().is_empty() {
            continue;
        }
        let v: Value = serde_json::from_str(line).map_err(|e| e.to_string())?;
        let p = &v["payload"];
        if format == CaptureFormat::CodexJsonl
            && v["type"] == "response_item"
            && matches!(
                p["type"].as_str(),
                Some("function_call" | "custom_tool_call")
            )
        {
            let id = p["call_id"]
                .as_str()
                .ok_or("Codex tool call is missing call_id")?;
            if tools.insert(id.to_owned()) {
                result.tool_calls = result.tool_calls.map(|n| n + 1);
            }
        }
        let record = match format {
            CaptureFormat::NormalizedJsonl if v["role"] == "assistant" => v["model_step_id"]
                .as_str()
                .map(|id| (id.to_owned(), &v["usage"])),
            CaptureFormat::CodexJsonl if v["type"] == "token_usage_record" => v["response_id"]
                .as_str()
                .or(p["response_id"].as_str())
                .map(|id| {
                    (
                        id.to_owned(),
                        p.get("usage").or(v.get("usage")).unwrap_or(p),
                    )
                }),
            CaptureFormat::ClaudeJsonl if v["type"] == "assistant" => {
                if let Some(blocks) = v["message"]["content"].as_array() {
                    for block in blocks.iter().filter(|b| b["type"] == "tool_use") {
                        let id = block["id"]
                            .as_str()
                            .ok_or("Claude tool call is missing id")?;
                        if tools.insert(id.to_owned()) {
                            result.tool_calls = result.tool_calls.map(|n| n + 1);
                        }
                    }
                }
                v["message"]["id"]
                    .as_str()
                    .map(|id| (id.to_owned(), &v["message"]["usage"]))
            }
            _ => None,
        };
        if let Some((id, usage)) = record {
            if response_payloads.get(&id).is_some_and(|old| old != usage) {
                return Err("Conflicting usage for the same model response ID".into());
            }
            response_payloads.insert(id.clone(), usage.clone());
            if !seen.insert(id) {
                continue;
            }
            if let Some(input) = usage["input_tokens"].as_u64() {
                let input = if format == CaptureFormat::ClaudeJsonl {
                    input
                        .saturating_add(usage["cache_read_input_tokens"].as_u64().unwrap_or(0))
                        .saturating_add(usage["cache_creation_input_tokens"].as_u64().unwrap_or(0))
                } else {
                    input
                };
                contexts.push(input);
            }
            if let Some(output) = usage["output_tokens"].as_u64() {
                outputs.push(output);
            }
        }
    }
    if !seen.is_empty() {
        result.model_responses = Some(seen.len() as u64);
        // Partial usage cannot masquerade as the total for the complete response set.
        if outputs.len() == seen.len() {
            result.output_tokens = Some(outputs.iter().fold(0u64, |a, b| a.saturating_add(*b)));
        }
        if contexts.len() == seen.len() {
            result.mean_context_tokens = Some(
                (contexts.iter().map(|v| *v as u128).sum::<u128>() / contexts.len() as u128) as u64,
            );
        }
    }
    Ok(result)
}
