use crate::types::{CaptureData, CaptureFormat, Event, Host, SessionCase};
use serde_json::Value;
use std::collections::BTreeSet;

/// Issuing thread and turn from a retained Codex command-hook envelope.
/// The raw session ID names the root session shared by all its descendants.
#[derive(Debug, PartialEq, Eq)]
pub struct CodexHookOccurrence<'a> {
    pub thread: &'a str,
    pub actor: String,
    pub turn: &'a str,
}

impl<'a> CodexHookOccurrence<'a> {
    /// Compare the declared issuing thread and actor. Root declarations can omit the actor.
    pub fn matches(&self, thread: &str, actor: Option<&str>) -> bool {
        self.thread == thread && Self::matches_actor(&self.actor, thread, actor)
    }

    /// With no explicit actor, only the enrolled root identity can match.
    pub fn matches_actor(actual: &str, thread: &str, actor: Option<&str>) -> bool {
        actor.map_or_else(
            || actual.strip_prefix("root:") == Some(thread),
            |expected| actual == expected,
        )
    }

    /// Resolve and verify the identity projection written by the native adapter.
    pub fn from_focus_receipt(event: &'a Value) -> Option<Self> {
        let name = event["hook_event_name"].as_str()?;
        if !matches!(name, "UserPromptSubmit" | "Stop" | "SubagentStop")
            || event.get("thread_id").is_some()
        {
            return None;
        }
        let session = hook_key(&event["session_id"])?;
        let turn = hook_key(&event["turn_id"])?;
        let (thread, actor) =
            if event.get("agent_id").is_some() || event.get("agent_type").is_some() {
                let agent = hook_key(&event["agent_id"])?;
                if name == "Stop" || agent == session || event["agent_type"].as_str()?.is_empty() {
                    return None;
                }
                (agent, format!("subagent:{session}:{agent}"))
            } else {
                if name == "SubagentStop" {
                    return None;
                }
                (session, format!("root:{session}"))
            };
        let scope = &event["focus_scope"];
        if actor.len() > 128 || scope["thread"] != thread || scope["actor"] != actor {
            return None;
        }
        Some(Self {
            thread,
            actor,
            turn,
        })
    }
}

fn hook_key(value: &Value) -> Option<&str> {
    value.as_str().filter(|key| {
        !key.is_empty()
            && key.len() <= 128
            && key
                .bytes()
                .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, b'-' | b'_'))
    })
}

fn text(content: &Value) -> String {
    if let Some(value) = content.as_str() {
        return value.into();
    }
    content
        .as_array()
        .map(|blocks| {
            blocks
                .iter()
                .filter_map(|block| block["text"].as_str())
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default()
}

fn add(
    events: &mut Vec<Event>,
    ids: &mut BTreeSet<String>,
    id: String,
    role: String,
    body: String,
) -> Result<(), String> {
    if id.is_empty()
        || !ids.insert(id.clone())
        || !matches!(role.as_str(), "user" | "assistant" | "tool" | "system")
    {
        return Err("Duplicate/empty event ID or unsupported role".into());
    }
    if !body.trim().is_empty() {
        events.push(Event {
            id,
            role,
            text: body,
        });
    }
    Ok(())
}

pub fn parse(case: &SessionCase, bytes: &[u8]) -> Result<CaptureData, String> {
    let mut events = Vec::new();
    let mut ids = BTreeSet::new();
    let mut context_input_tokens = None;
    let mut context_window_tokens = case.policy.context_window_tokens;
    let mut gaps = case.capture.gaps.clone();
    if !case.capture.complete {
        gaps.push(
            "Capture completeness is not declared; unattended transfer is unavailable".into(),
        );
    }
    if case.capture.format == CaptureFormat::CodexHookPrompt {
        let event: Value =
            serde_json::from_slice(bytes).map_err(|e| format!("Codex prompt envelope: {e}"))?;
        let occurrence = CodexHookOccurrence::from_focus_receipt(&event)
            .ok_or("Codex prompt envelope requires a bound native occurrence")?;
        if !matches!(case.host, Host::Codex)
            || event["hook_event_name"] != "UserPromptSubmit"
            || !occurrence.matches(&case.session_id, case.capture.codex_actor.as_deref())
            || event["focus_scope"]["task"] != case.task_id
        {
            return Err("Codex prompt envelope scope mismatch".into());
        }
        let prompt = event["prompt"]
            .as_str()
            .ok_or("Codex hook capture requires exact prompt text")?;
        add(
            &mut events,
            &mut ids,
            format!("turn:{}", occurrence.turn),
            "user".into(),
            prompt.into(),
        )?;
    } else if matches!(case.capture.format, CaptureFormat::HermesExport) {
        let export: Value =
            serde_json::from_slice(bytes).map_err(|e| format!("Hermes export: {e}"))?;
        if export["session_id"].as_str() != Some(&case.session_id) {
            return Err("Hermes export belongs to a different session".into());
        }
        for (i, message) in export["messages"]
            .as_array()
            .ok_or("Hermes export requires messages")?
            .iter()
            .enumerate()
        {
            add(
                &mut events,
                &mut ids,
                format!("message:{i}"),
                message["role"].as_str().unwrap_or("").into(),
                text(&message["content"]),
            )?;
        }
    } else {
        let raw = std::str::from_utf8(bytes).map_err(|e| e.to_string())?;
        let mut session_seen = false;
        for (i, line) in raw.lines().enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            let value: Value =
                serde_json::from_str(line).map_err(|e| format!("Capture line {}: {e}", i + 1))?;
            match case.capture.format {
                CaptureFormat::NormalizedJsonl => {
                    if value["session_id"].as_str() != Some(&case.session_id) {
                        return Err("Normalized event session mismatch".into());
                    }
                    session_seen = true;
                    add(
                        &mut events,
                        &mut ids,
                        value["id"].as_str().ok_or("Event requires id")?.into(),
                        value["role"].as_str().unwrap_or("").into(),
                        text(&value["text"]),
                    )?;
                }
                CaptureFormat::CodexJsonl => {
                    let payload = &value["payload"];
                    if value["type"] == "session_meta" {
                        if payload["id"].as_str() != Some(&case.session_id) {
                            return Err("Codex session mismatch".into());
                        }
                        session_seen = true;
                    } else if value["type"] == "response_item" {
                        match payload["type"].as_str() {
                            Some("message") => {
                                if payload["content"].as_array().is_some_and(|blocks| {
                                    blocks.iter().any(|b| {
                                        !matches!(
                                            b["type"].as_str(),
                                            Some("input_text" | "output_text" | "text")
                                        )
                                    })
                                }) {
                                    gaps.push(format!(
                                        "Nontext/unsupported Codex content at line {}",
                                        i + 1
                                    ));
                                }
                                add(
                                    &mut events,
                                    &mut ids,
                                    format!("line:{}", i + 1),
                                    payload["role"].as_str().unwrap_or("").into(),
                                    text(&payload["content"]),
                                )?;
                            }
                            Some("function_call_output" | "custom_tool_call_output") => add(
                                &mut events,
                                &mut ids,
                                format!("line:{}", i + 1),
                                "tool".into(),
                                text(&payload["output"]),
                            )?,
                            Some(
                                "function_call" | "custom_tool_call" | "reasoning" | "compaction",
                            ) => {}
                            _ => gaps.push(format!(
                                "Unsupported Codex response record at line {}",
                                i + 1
                            )),
                        }
                    } else if value["type"] == "event_msg" && payload["type"] == "token_count" {
                        context_input_tokens =
                            payload["info"]["last_token_usage"]["input_tokens"].as_u64();
                        context_window_tokens = payload["info"]["model_context_window"]
                            .as_u64()
                            .or(context_window_tokens);
                    }
                }
                CaptureFormat::ClaudeJsonl => {
                    if let Some(session) = value["sessionId"].as_str() {
                        if session != case.session_id {
                            return Err("Claude session mismatch".into());
                        }
                        session_seen = true;
                    }
                    let message = &value["message"];
                    if matches!(value["type"].as_str(), Some("user" | "assistant")) {
                        let content = &message["content"];
                        let body = text(content);
                        if !body.is_empty() {
                            add(
                                &mut events,
                                &mut ids,
                                format!("line:{}", i + 1),
                                message["role"].as_str().unwrap_or("").into(),
                                body,
                            )?;
                        }
                        if let Some(blocks) = content.as_array() {
                            for (j, block) in blocks.iter().enumerate() {
                                if block["type"] == "tool_result" {
                                    add(
                                        &mut events,
                                        &mut ids,
                                        format!("line:{}:tool:{j}", i + 1),
                                        "tool".into(),
                                        text(&block["content"]),
                                    )?;
                                } else if !matches!(
                                    block["type"].as_str(),
                                    Some("text" | "tool_use" | "thinking" | "redacted_thinking")
                                ) {
                                    gaps.push(format!(
                                        "Nontext/unsupported Claude content at line {}",
                                        i + 1
                                    ));
                                }
                            }
                        }
                        if let Some(input) = message["usage"]["input_tokens"].as_u64() {
                            context_input_tokens = Some(
                                input
                                    .saturating_add(
                                        message["usage"]["cache_read_input_tokens"]
                                            .as_u64()
                                            .unwrap_or(0),
                                    )
                                    .saturating_add(
                                        message["usage"]["cache_creation_input_tokens"]
                                            .as_u64()
                                            .unwrap_or(0),
                                    ),
                            );
                        }
                    }
                }
                CaptureFormat::HermesExport | CaptureFormat::CodexHookPrompt => unreachable!(),
            }
            if events.len() > 20_000 {
                return Err("Capture exceeds 20,000 message events".into());
            }
        }
        if !session_seen {
            return Err("Capture contains no matching session identity".into());
        }
    }
    if events.iter().all(|event| event.role != "user") {
        return Err("Capture contains no user messages; coverage cannot pass vacuously".into());
    }
    Ok(CaptureData {
        events,
        bytes: bytes.len() as u64,
        context_input_tokens,
        context_window_tokens,
        gaps,
        usage: crate::usage::measure(case.capture.format, bytes)?,
    })
}

#[cfg(test)]
mod codex_focus_tests {
    use super::CodexHookOccurrence;
    use serde_json::json;

    #[test]
    fn focus_occurrence_checks_native_fields_and_projected_identity() {
        let root = json!({"hook_event_name":"UserPromptSubmit","session_id":"session","turn_id":"turn",
            "focus_scope":{"thread":"session","actor":"root:session"}});
        let verified = CodexHookOccurrence::from_focus_receipt(&root).unwrap();
        assert_eq!(
            (verified.thread, verified.actor.as_str(), verified.turn),
            ("session", "root:session", "turn")
        );

        let child = json!({"hook_event_name":"SubagentStop","session_id":"session","turn_id":"turn",
            "agent_id":"child","agent_type":"worker",
            "focus_scope":{"thread":"child","actor":"subagent:session:child"}});
        let verified = CodexHookOccurrence::from_focus_receipt(&child).unwrap();
        assert_eq!(
            (verified.thread, verified.actor.as_str(), verified.turn),
            ("child", "subagent:session:child", "turn")
        );
        assert!(verified.matches("child", Some("subagent:session:child")));
        assert!(!verified.matches("child", Some("subagent:another:child")));
        assert!(!verified.matches("child", None));
        assert!(!verified.matches("sibling", Some("subagent:session:child")));

        for (field, wrong) in [
            ("session_id", json!("another")),
            ("turn_id", json!("")),
            ("agent_id", json!("sibling")),
            ("agent_type", json!(null)),
            ("thread_id", json!("child")),
            ("hook_event_name", json!("Stop")),
            (
                "focus_scope",
                json!({"thread":"child","actor":"subagent:another:child"}),
            ),
        ] {
            let mut forged = child.clone();
            forged[field] = wrong;
            assert!(
                CodexHookOccurrence::from_focus_receipt(&forged).is_none(),
                "{field}"
            );
        }
        let mut missing = child.clone();
        missing.as_object_mut().unwrap().remove("agent_id");
        assert!(CodexHookOccurrence::from_focus_receipt(&missing).is_none());
        missing.as_object_mut().unwrap().remove("agent_type");
        assert!(CodexHookOccurrence::from_focus_receipt(&missing).is_none());

        let mut forged = root;
        forged["agent_type"] = json!("worker");
        assert!(CodexHookOccurrence::from_focus_receipt(&forged).is_none());
    }
}
