//! Provider row parsing and bounded JSONL reads; aggregation remains in the parent.
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use chrono::{DateTime, Utc};
use regex::Regex;
use serde_json::Value;

use super::{
    Coverage, Event, EventKind, Identity, Metrics, Parser, Reference, Usage, hash, norm, number,
    string, text, valid_usage,
};

pub(crate) fn is_completion_wait(tool: &str, blocking_ms: Option<u64>, interactive: bool) -> bool {
    let short = tool.rsplit('.').next().unwrap_or(tool);
    matches!(short, "wait_agent" | "wait_threads" | "wait")
        || (short == "write_stdin" && !interactive && blocking_ms.is_some_and(|n| n >= 10_000))
}

impl Parser {
    pub(super) fn new() -> Result<Self, String> {
        Ok(Self {
            events: vec![],
            identities: BTreeMap::new(),
            coverage: Coverage::default(),
            nested: Regex::new(r"tools\.[A-Za-z_][A-Za-z_0-9]*\s*\(").map_err(|e| e.to_string())?,
            parallel: Regex::new(r"Promise\.all(?:Settled)?\s*\(").map_err(|e| e.to_string())?,
            metadata_only: false,
            metadata_cwds: BTreeSet::new(),
        })
    }

    fn tool(&self, id: String, name: String, input: &Value) -> EventKind {
        let input = text(input);
        let wrapper = matches!(name.as_str(), "exec" | "functions.exec");
        let nested = self.nested.find_iter(&input).count();
        let args: Value = serde_json::from_str(&input).unwrap_or(Value::Null);
        let interactive = args
            .get("chars")
            .and_then(Value::as_str)
            .is_some_and(|s| !s.is_empty());
        let budget = args["yield_time_ms"]
            .as_u64()
            .or(args["timeout_ms"].as_u64());
        let completion = is_completion_wait(&name, budget, interactive);
        let metrics = Metrics {
            tool_calls: 1,
            wrappers: u64::from(wrapper),
            single_wrappers: u64::from(wrapper && nested == 1),
            promise_batches: self.parallel.find_iter(&input).count() as u64,
            polls: u64::from(
                !completion
                    && !interactive
                    && (name.ends_with("write_stdin")
                        || name.ends_with("wait")
                        || name.ends_with("poll")
                        || (wrapper
                            && (input.contains("tools.write_stdin(")
                                || input.contains("tools.wait(")))),
            ),
            completion_waits: u64::from(completion),
            local_task_refs: u64::from(
                (name.contains("cli_run") || input.contains("cli_run"))
                    && (input.contains("\"task\"") || input.contains("task:")),
            ),
            batch_refs: u64::from(
                (name.contains("cli_run") || input.contains("cli_run"))
                    && (input.contains("\"batch\"") || input.contains("batch:")),
            ),
            ..Metrics::default()
        };
        EventKind::Tool {
            id,
            input_hash: hash(&format!("{name}\0{input}")),
            name,
            metrics,
        }
    }

    fn row(
        &mut self,
        value: Value,
        frame: &mut Identity,
        path: &Path,
        offset: u64,
        end: DateTime<Utc>,
    ) {
        let kind = value["type"].as_str().unwrap_or("");
        let payload = &value["payload"];
        if kind == "token_usage_record" {
            frame.source = "codex".into();
        }
        if kind == "session_meta" {
            frame.source = "codex".into();
            frame.session = string(payload, "id")
                .or_else(|| string(payload, "session_id"))
                .unwrap_or_else(|| frame.session.clone());
            frame.cwd = string(payload, "cwd");
            frame.parent = string(payload, "parent_session_id").or_else(|| {
                payload
                    .pointer("/source/subagent/thread_spawn/parent_thread_id")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            });
            if frame.parent.is_some() {
                frame.agent = "subagent".into();
            }
        }
        if value.get("sessionId").is_some()
            || (matches!(kind, "assistant" | "user") && value.get("message").is_some())
        {
            frame.source = "claude".into();
            if let Some(id) = string(&value, "sessionId") {
                frame.session = id;
            }
            if let Some(agent) = string(&value, "agentId") {
                frame.agent = agent;
            } else if value["isSidechain"] == true && frame.agent == "main" {
                frame.agent = path
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
            }
            if let Some(cwd) = string(&value, "cwd") {
                frame.cwd = Some(cwd);
            }
            if let Some(parent) = string(&value, "parentSessionId") {
                frame.parent = Some(parent);
            }
            if let Some(model) = string(&value["message"], "model") {
                frame.model = model;
            }
        }
        if kind == "turn_context" {
            if let Some(cwd) = string(payload, "cwd") {
                frame.cwd = Some(cwd);
            }
            if let Some(model) = string(payload, "model") {
                frame.model = model;
            }
        }
        if frame.source == "codex"
            && let Some(id) = string(payload, "thread_id").or_else(|| string(payload, "session_id"))
        {
            frame.session = id;
        }
        if !frame.source.is_empty() {
            let known = self
                .identities
                .entry((frame.source.clone(), frame.session.clone()))
                .or_insert_with(|| frame.clone());
            if known.cwd.is_none() {
                known.cwd = frame.cwd.clone();
            }
            if known.parent.is_none() {
                known.parent = frame.parent.clone();
            }
        }
        if self.metadata_only {
            if let Some(cwd) = &frame.cwd {
                self.metadata_cwds.insert(norm(Path::new(cwd)));
            }
            return;
        }
        let timestamp = value["timestamp"]
            .as_str()
            .and_then(|s| s.parse::<DateTime<Utc>>().ok());
        let Some(timestamp) = timestamp.filter(|t| *t <= end) else {
            if timestamp.is_none() && !matches!(kind, "session_meta" | "turn_context") {
                self.coverage
                    .gap("Rows without valid timestamps were not charged");
            }
            return;
        };
        let reference = Reference {
            path: path.to_string_lossy().into_owned(),
            offset,
            kind: kind.into(),
        };
        let occurrence = format!("{}:{offset}", reference.path);
        let mut kinds = Vec::new();
        if kind == "token_usage_record" {
            let usage = &payload["usage"];
            if !valid_usage(usage, "codex") {
                self.coverage.gap("Invalid or missing Codex input/output/cache counters were excluded; not counted as zero");
                return;
            }
            let id = string(payload, "response_id").unwrap_or_else(|| occurrence.clone());
            kinds.push(EventKind::Usage {
                id,
                usage: Usage {
                    input: number(usage, "input_tokens"),
                    read: number(usage, "cached_input_tokens"),
                    write: number(usage, "cache_write_input_tokens"),
                    output: number(usage, "output_tokens"),
                    reasoning: number(usage, "reasoning_output_tokens"),
                },
            });
        } else if kind == "event_msg" && payload["type"] == "token_count" {
            self.coverage.gaps.insert("Codex event_msg cumulative/last counters are not additionally charged; native token_usage_record required".into());
        } else if frame.source == "claude" && kind == "assistant" {
            let message = &value["message"];
            let usage = &message["usage"];
            if usage.is_object() && valid_usage(usage, "claude") {
                kinds.push(EventKind::Usage {
                    id: string(message, "id").unwrap_or_else(|| occurrence.clone()),
                    usage: Usage {
                        input: number(usage, "input_tokens"),
                        read: number(usage, "cache_read_input_tokens"),
                        write: number(usage, "cache_creation_input_tokens"),
                        output: number(usage, "output_tokens"),
                        reasoning: number(&usage["output_tokens_details"], "thinking_tokens"),
                    },
                });
            } else if usage.is_object() {
                self.coverage.gap("Invalid or missing Claude input/output/cache counters were excluded; not counted as zero");
            }
        }
        if frame.source == "codex" && kind == "response_item" {
            let id = string(payload, "call_id")
                .or_else(|| string(payload, "id"))
                .unwrap_or_else(|| occurrence.clone());
            match payload["type"].as_str().unwrap_or("") {
                "custom_tool_call" | "function_call" => {
                    let input = payload
                        .get("input")
                        .or_else(|| payload.get("arguments"))
                        .unwrap_or(&Value::Null);
                    kinds.push(self.tool(id, string(payload, "name").unwrap_or_default(), input));
                }
                "custom_tool_call_output" | "function_call_output" => {
                    kinds.push(EventKind::Output {
                        id,
                        chars: text(&payload["output"]).chars().count() as u64,
                    })
                }
                _ => {}
            }
        }
        if frame.source == "claude"
            && let Some(blocks) = value["message"]["content"].as_array()
        {
            for (i, block) in blocks.iter().enumerate() {
                let fallback = format!("{occurrence}:{i}");
                if block["type"] == "tool_use" {
                    kinds.push(self.tool(
                        string(block, "id").unwrap_or(fallback),
                        string(block, "name").unwrap_or_default(),
                        &block["input"],
                    ));
                } else if block["type"] == "tool_result" {
                    kinds.push(EventKind::Output {
                        id: string(block, "tool_use_id").unwrap_or(fallback),
                        chars: text(&block["content"]).chars().count() as u64,
                    });
                }
            }
        }
        if kind == "additional_tools" && payload["tools"].is_array() {
            kinds.push(EventKind::Schema(
                payload["tools"].to_string().chars().count() as u64,
            ));
        }
        for kind in kinds {
            self.events.push(Event {
                identity: frame.clone(),
                timestamp,
                reference: reference.clone(),
                kind,
            });
        }
    }

    pub(super) fn region(
        &mut self,
        file: &mut File,
        path: &Path,
        start: u64,
        length: u64,
        frame: &mut Identity,
        end: DateTime<Utc>,
    ) -> Result<(), String> {
        file.seek(SeekFrom::Start(start))
            .map_err(|e| e.to_string())?;
        let mut reader = BufReader::new(file.take(length));
        let mut offset = start;
        let mut position = start;
        let mut line = Vec::new();
        let mut discard = start > 0;
        let mut oversized = false;
        loop {
            let buffer = reader.fill_buf().map_err(|e| e.to_string())?;
            if buffer.is_empty() {
                break;
            }
            let count = buffer
                .iter()
                .position(|b| *b == b'\n')
                .map_or(buffer.len(), |i| i + 1);
            let newline = buffer[count - 1] == b'\n';
            if !discard && !oversized {
                if line.len() + count <= 4 * 1024 * 1024 {
                    line.extend_from_slice(&buffer[..count]);
                } else {
                    oversized = true;
                    line.clear();
                    self.coverage.gap("JSONL line exceeds 4 MiB parser limit");
                }
            }
            reader.consume(count);
            self.coverage.bytes += count as u64;
            position += count as u64;
            if newline {
                if !discard && !oversized {
                    match serde_json::from_slice(&line) {
                        Ok(value) => self.row(value, frame, path, offset, end),
                        Err(_) => self
                            .coverage
                            .error(format!("Invalid JSONL {} at byte {offset}", path.display())),
                    }
                }
                offset = position;
                line.clear();
                discard = false;
                oversized = false;
            }
        }
        if !line.is_empty() {
            if let Ok(value) = serde_json::from_slice(&line) {
                self.row(value, frame, path, offset, end);
            } else {
                self.coverage.gap("Partial final JSONL line ignored");
            }
        }
        Ok(())
    }
}
