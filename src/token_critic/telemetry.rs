//! Bounded, read-only provider telemetry. Character counts are not billed tokens.
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use chrono::{DateTime, Duration, Utc};
use regex::Regex;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

/// Scope, wall-clock window and hard source-read bounds for one snapshot.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Request {
    pub base_dir: String,
    pub session_ids: Vec<String>,
    pub transcripts: Vec<String>,
    pub window_minutes: u64,
    pub max_bytes: u64,
    pub max_files: usize,
}

impl Default for Request {
    fn default() -> Self {
        Self {
            base_dir: String::new(),
            session_ids: vec![],
            transcripts: vec![],
            window_minutes: 50,
            max_bytes: 536_870_912,
            max_files: 256,
        }
    }
}

#[derive(Debug, Default, Clone, Copy, Serialize)]
struct Metrics {
    calls: u64,
    input_tokens: u64,
    uncached_input_tokens: u64,
    cache_read_tokens: u64,
    cache_write_tokens: u64,
    output_tokens: u64,
    reasoning_output_tokens: u64,
    context_peak: u64,
    context_sum: u64,
    tool_calls: u64,
    tool_output_chars: u64,
    large_outputs: u64,
    wrappers: u64,
    single_wrappers: u64,
    promise_batches: u64,
    polls: u64,
    repeated_inputs: u64,
    schema_chars: u64,
    local_task_refs: u64,
    batch_refs: u64,
}

impl Metrics {
    fn add(&mut self, rhs: &Self) {
        self.calls = self.calls.saturating_add(rhs.calls);
        self.input_tokens = self.input_tokens.saturating_add(rhs.input_tokens);
        self.uncached_input_tokens = self
            .uncached_input_tokens
            .saturating_add(rhs.uncached_input_tokens);
        self.cache_read_tokens = self.cache_read_tokens.saturating_add(rhs.cache_read_tokens);
        self.cache_write_tokens = self
            .cache_write_tokens
            .saturating_add(rhs.cache_write_tokens);
        self.output_tokens = self.output_tokens.saturating_add(rhs.output_tokens);
        self.reasoning_output_tokens = self
            .reasoning_output_tokens
            .saturating_add(rhs.reasoning_output_tokens);
        self.context_peak = self.context_peak.max(rhs.context_peak);
        self.context_sum = self.context_sum.saturating_add(rhs.context_sum);
        self.tool_calls = self.tool_calls.saturating_add(rhs.tool_calls);
        self.tool_output_chars = self.tool_output_chars.saturating_add(rhs.tool_output_chars);
        self.large_outputs = self.large_outputs.saturating_add(rhs.large_outputs);
        self.wrappers = self.wrappers.saturating_add(rhs.wrappers);
        self.single_wrappers = self.single_wrappers.saturating_add(rhs.single_wrappers);
        self.promise_batches = self.promise_batches.saturating_add(rhs.promise_batches);
        self.polls = self.polls.saturating_add(rhs.polls);
        self.repeated_inputs = self.repeated_inputs.saturating_add(rhs.repeated_inputs);
        self.schema_chars = self.schema_chars.saturating_add(rhs.schema_chars);
        self.local_task_refs = self.local_task_refs.saturating_add(rhs.local_task_refs);
        self.batch_refs = self.batch_refs.saturating_add(rhs.batch_refs);
    }
}

#[derive(Debug, Default, Clone)]
struct Identity {
    source: String,
    session: String,
    agent: String,
    model: String,
    cwd: Option<String>,
    parent: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
struct Reference {
    path: String,
    offset: u64,
    kind: String,
}

#[derive(Debug, Default, Clone, Copy)]
struct Usage {
    input: u64,
    read: u64,
    write: u64,
    output: u64,
    reasoning: u64,
}

impl Usage {
    fn merge(&mut self, other: Self) {
        self.input = self.input.max(other.input);
        self.read = self.read.max(other.read);
        self.write = self.write.max(other.write);
        self.output = self.output.max(other.output);
        self.reasoning = self.reasoning.max(other.reasoning);
    }
    fn metrics(self, source: &str) -> Metrics {
        let input = if source == "claude" {
            self.input
                .saturating_add(self.read)
                .saturating_add(self.write)
        } else {
            self.input
        };
        Metrics {
            input_tokens: input,
            uncached_input_tokens: input.saturating_sub(self.read),
            cache_read_tokens: self.read,
            cache_write_tokens: self.write,
            output_tokens: self.output,
            reasoning_output_tokens: self.reasoning.min(self.output),
            ..Metrics::default()
        }
    }
}

enum EventKind {
    Usage {
        id: String,
        usage: Usage,
    },
    Tool {
        id: String,
        name: String,
        input_hash: String,
        metrics: Metrics,
    },
    Output {
        id: String,
        chars: u64,
    },
    Schema(u64),
}

struct Event {
    identity: Identity,
    timestamp: DateTime<Utc>,
    reference: Reference,
    kind: EventKind,
}

#[derive(Default, Serialize)]
struct Coverage {
    partial: bool,
    files: usize,
    bytes: u64,
    errors: Vec<String>,
    gaps: BTreeSet<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    discovery: Option<DiscoveryStats>,
}

#[derive(Default, Serialize)]
struct DiscoveryStats {
    candidates: usize,
    recent: usize,
    inactive_bodies_skipped: usize,
    metadata_files: usize,
    metadata_bytes: u64,
    prioritized_project_files: usize,
    mixed_or_unknown_files: usize,
}

impl Coverage {
    fn gap(&mut self, message: impl Into<String>) {
        self.partial = true;
        if self.gaps.len() < 32 {
            self.gaps.insert(message.into());
        }
    }
    fn error(&mut self, message: String) {
        self.partial = true;
        if self.errors.len() < 32 {
            self.errors.push(message);
        }
    }
}

fn text(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        _ => value.to_string(),
    }
}
fn number(value: &Value, key: &str) -> u64 {
    value[key].as_u64().unwrap_or(0)
}
fn valid_usage(value: &Value, source: &str) -> bool {
    let required = ["input_tokens", "output_tokens"];
    if required.iter().any(|key| value[*key].as_u64().is_none()) {
        return false;
    }
    let optional = if source == "codex" {
        ["cached_input_tokens", "cache_write_input_tokens"]
    } else {
        ["cache_read_input_tokens", "cache_creation_input_tokens"]
    };
    if optional
        .iter()
        .any(|key| value.get(*key).is_some_and(|v| v.as_u64().is_none()))
    {
        return false;
    }
    source != "codex" || number(value, "cached_input_tokens") <= number(value, "input_tokens")
}
fn hash(value: &str) -> String {
    Sha256::digest(value.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}
fn string(value: &Value, key: &str) -> Option<String> {
    value[key]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}
fn norm(path: &Path) -> String {
    let path = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let value = path.to_string_lossy().replace('\\', "/");
    let value = value
        .strip_prefix("//?/")
        .unwrap_or(&value)
        .trim_end_matches('/');
    if cfg!(windows) {
        value.to_lowercase()
    } else {
        value.to_owned()
    }
}

// Read Git's registered worktree metadata, never infer project scope from names.
fn project_roots(base: &Path) -> BTreeSet<String> {
    let mut roots = BTreeSet::from([norm(base)]);
    let git = base.join(".git");
    let git_dir = if git.is_dir() {
        git
    } else {
        let Ok(contents) = std::fs::read_to_string(&git) else {
            return roots;
        };
        let Some(path) = contents.trim().strip_prefix("gitdir:") else {
            return roots;
        };
        base.join(path.trim())
    };
    let common = std::fs::read_to_string(git_dir.join("commondir"))
        .ok()
        .map(|p| git_dir.join(p.trim()))
        .unwrap_or(git_dir);
    if let Some(main) = common
        .canonicalize()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        && main.join(".git").is_dir()
    {
        roots.insert(norm(&main));
    }
    if let Ok(entries) = std::fs::read_dir(common.join("worktrees")) {
        for entry in entries.flatten().take(4096) {
            if let Ok(path) = std::fs::read_to_string(entry.path().join("gitdir"))
                && let Some(worktree) = Path::new(path.trim()).parent()
            {
                roots.insert(norm(worktree));
            }
        }
    }
    roots
}

fn discover(
    root: &Path,
    paths: &mut Vec<PathBuf>,
    visited: &mut usize,
    cap: usize,
    coverage: &mut Coverage,
) {
    if *visited >= cap {
        coverage.gap("Transcript discovery entry budget reached");
        return;
    }
    let entries = match std::fs::read_dir(root) {
        Ok(entries) => entries,
        Err(_) => {
            coverage.gap(format!(
                "Transcript discovery root/directory unavailable: {}",
                root.display()
            ));
            return;
        }
    };
    for entry in entries {
        if *visited >= cap {
            coverage.gap("Transcript discovery entry budget reached");
            break;
        }
        *visited += 1;
        let Ok(entry) = entry else {
            coverage.gap("Unreadable transcript directory entry");
            continue;
        };
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_symlink() {
            continue;
        }
        if kind.is_dir() {
            discover(&entry.path(), paths, visited, cap, coverage);
        } else if kind.is_file() && entry.path().extension().is_some_and(|e| e == "jsonl") {
            paths.push(entry.path());
        }
    }
}

struct Parser {
    events: Vec<Event>,
    identities: BTreeMap<(String, String), Identity>,
    coverage: Coverage,
    nested: Regex,
    parallel: Regex,
    metadata_only: bool,
    metadata_cwds: BTreeSet<String>,
}

impl Parser {
    fn new() -> Result<Self, String> {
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
        let metrics = Metrics {
            tool_calls: 1,
            wrappers: u64::from(wrapper),
            single_wrappers: u64::from(wrapper && nested == 1),
            promise_batches: self.parallel.find_iter(&input).count() as u64,
            polls: u64::from(
                name.ends_with("write_stdin")
                    || name.ends_with("wait")
                    || name.ends_with("poll")
                    || (wrapper
                        && (input.contains("tools.write_stdin(") || input.contains("tools.wait("))),
            ),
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

    fn region(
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

#[derive(Default)]
struct UsageRecord {
    identity: Identity,
    total: Usage,
    baseline: Usage,
    in_window: bool,
    reference: Option<Reference>,
}
#[derive(Serialize)]
struct Bucket {
    source: String,
    session_id: String,
    agent: String,
    model: String,
    #[serde(flatten)]
    metrics: Metrics,
    evidence: Vec<Reference>,
}
fn bucket_key(identity: &Identity) -> (String, String, String, String) {
    (
        identity.source.clone(),
        identity.session.clone(),
        identity.agent.clone(),
        identity.model.clone(),
    )
}

fn response_key(identity: &Identity, id: String) -> (String, String, String, String) {
    // Codex response IDs are scoped by thread; Claude message/block IDs identify
    // the provider response even when streamed rows appear in copied histories.
    (
        identity.source.clone(),
        if identity.source == "codex" {
            identity.session.clone()
        } else {
            String::new()
        },
        String::new(),
        id,
    )
}
fn bucket<'a>(
    buckets: &'a mut BTreeMap<(String, String, String, String), Bucket>,
    identity: &Identity,
) -> &'a mut Bucket {
    buckets
        .entry(bucket_key(identity))
        .or_insert_with(|| Bucket {
            source: identity.source.clone(),
            session_id: identity.session.clone(),
            agent: identity.agent.clone(),
            model: identity.model.clone(),
            metrics: Metrics::default(),
            evidence: vec![],
        })
}
fn reference(bucket: &mut Bucket, reference: Reference) {
    if bucket.evidence.len() < 32 {
        bucket.evidence.push(reference);
    }
}

fn attributed(
    identity: &Identity,
    identities: &BTreeMap<(String, String), Identity>,
    roots: &BTreeSet<String>,
    selected: &[String],
) -> bool {
    let mut current = identity;
    let mut seen = BTreeSet::new();
    let mut selected_match = selected.is_empty() || selected.contains(&current.session);
    let mut project_match = None;
    for _ in 0..32 {
        if !seen.insert(current.session.clone()) {
            return false;
        }
        if project_match.is_none() {
            if let Some(cwd) = &current.cwd {
                project_match = Some(roots.contains(&norm(Path::new(cwd))));
            } else if let Some(cwd) = identities
                .get(&(current.source.clone(), current.session.clone()))
                .and_then(|v| v.cwd.as_ref())
            {
                project_match = Some(roots.contains(&norm(Path::new(cwd))));
            }
        }
        if project_match == Some(false) {
            return false;
        }
        if project_match == Some(true) && selected_match {
            return true;
        }
        let Some(parent) = &current.parent else {
            return false;
        };
        selected_match |= selected.contains(parent);
        let Some(next) = identities.get(&(current.source.clone(), parent.clone())) else {
            return false;
        };
        current = next;
    }
    false
}

/// Collect provider counters and bounded source references; never return transcript text.
/// Errors reject invalid scope/budgets. Read failures and unsupported coverage remain explicit.
pub fn collect(request: &Request) -> Result<Value, String> {
    collect_at(request, Utc::now())
}

fn collect_at(request: &Request, end: DateTime<Utc>) -> Result<Value, String> {
    collect_from_roots(request, end, None)
}

fn initial_identity(path: &Path) -> Identity {
    let mut frame = Identity {
        session: format!("file:{}", norm(path)),
        agent: "main".into(),
        model: "unknown".into(),
        ..Identity::default()
    };
    if path
        .parent()
        .and_then(Path::file_name)
        .is_some_and(|p| p == "subagents")
    {
        frame.parent = path
            .parent()
            .and_then(Path::parent)
            .and_then(Path::file_name)
            .map(|p| p.to_string_lossy().into_owned());
    }
    frame
}

struct Candidate {
    path: PathBuf,
    modified: Option<std::time::SystemTime>,
    frame: Identity,
    cwds: BTreeSet<String>,
}

fn metadata_probe(
    parser: &mut Parser,
    candidate: &mut Candidate,
    end: DateTime<Utc>,
    remaining: u64,
    tail: bool,
) -> Result<u64, String> {
    let mut file = File::open(&candidate.path).map_err(|e| e.to_string())?;
    let metadata = file.metadata().map_err(|e| e.to_string())?;
    if !metadata.is_file() {
        return Err("Transcript metadata requires a regular file".into());
    }
    let before = parser.coverage.bytes;
    let head = metadata.len().min(16_384).min(remaining);
    parser.metadata_only = true;
    parser.metadata_cwds.clear();
    let result = parser.region(
        &mut file,
        &candidate.path,
        0,
        head,
        &mut candidate.frame,
        end,
    );
    let result = result.and_then(|()| {
        let spare = remaining.saturating_sub(parser.coverage.bytes - before);
        if tail && metadata.len() > head && spare > 0 {
            let length = (metadata.len() - head).min(8_192).min(spare);
            parser.region(
                &mut file,
                &candidate.path,
                metadata.len() - length,
                length,
                &mut candidate.frame,
                end,
            )
        } else {
            Ok(())
        }
    });
    candidate.cwds = std::mem::take(&mut parser.metadata_cwds);
    parser.metadata_only = false;
    result.map(|()| parser.coverage.bytes - before)
}

fn auto_paths(
    request: &Request,
    source_roots: &[PathBuf],
    roots: &BTreeSet<String>,
    start: DateTime<Utc>,
    end: DateTime<Utc>,
    parser: &mut Parser,
) -> (Vec<PathBuf>, BTreeMap<PathBuf, Identity>) {
    let mut paths = vec![];
    let mut visited = 0;
    for root in source_roots {
        discover(
            root,
            &mut paths,
            &mut visited,
            request.max_files.saturating_mul(64).max(1024),
            &mut parser.coverage,
        );
    }
    let mut unique = BTreeSet::new();
    paths.retain(|p| unique.insert(norm(p)));
    let mut stats = DiscoveryStats {
        candidates: paths.len(),
        ..DiscoveryStats::default()
    };
    let mut all = paths
        .into_iter()
        .map(|path| {
            let modified = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
            Candidate {
                frame: initial_identity(&path),
                path,
                modified,
                cwds: BTreeSet::new(),
            }
        })
        .collect::<Vec<_>>();
    all.sort_by(|a, b| b.modified.cmp(&a.modified).then(a.path.cmp(&b.path)));
    let mut recent = vec![];
    let mut inactive = vec![];
    for candidate in all {
        if candidate
            .modified
            .is_some_and(|t| DateTime::<Utc>::from(t) < start)
        {
            stats.inactive_bodies_skipped += 1;
            inactive.push(candidate);
        } else {
            recent.push(candidate);
        }
    }
    stats.recent = recent.len();
    parser.coverage.gaps.insert("Automatic discovery assumes append-only logs with reliable last-write timestamps; inactive bodies are skipped, actual row timestamps still control accounting".into());
    let metadata_budget = (request.max_bytes / 8).min(8 * 1024 * 1024);
    let metadata_limit = request.max_files.saturating_mul(4).clamp(16, 1024);
    for candidate in &mut recent {
        if stats.metadata_files >= metadata_limit || stats.metadata_bytes >= metadata_budget {
            parser.coverage.gap(
                "Metadata probe budget reached; unprobed recent files retained with unknown scope",
            );
            break;
        }
        let before = parser.coverage.bytes;
        if let Err(error) = metadata_probe(
            parser,
            candidate,
            end,
            metadata_budget - stats.metadata_bytes,
            true,
        ) {
            parser
                .coverage
                .error(format!("Metadata {}: {error}", candidate.path.display()));
        }
        stats.metadata_files += 1;
        stats.metadata_bytes += parser.coverage.bytes - before;
    }
    // File names only locate potential ancestors. Parsed source/session identity,
    // never a directory encoding or file name, establishes inherited scope.
    let mut pending = recent
        .iter()
        .filter_map(|c| {
            c.frame
                .parent
                .clone()
                .map(|id| (c.frame.source.clone(), id))
        })
        .collect::<Vec<_>>();
    let mut attempted = BTreeSet::new();
    while let Some((source, id)) = pending.pop() {
        if !attempted.insert((source.clone(), id.clone())) {
            continue;
        }
        if let Some(parent) = parser.identities.get(&(source.clone(), id.clone())) {
            if parent.cwd.is_some() {
                continue;
            }
            if let Some(next) = &parent.parent {
                pending.push((source.clone(), next.clone()));
            }
        }
        let mut matched = false;
        for candidate in inactive.iter_mut().filter(|c| {
            c.path
                .file_stem()
                .is_some_and(|s| s.to_string_lossy().contains(&id))
        }) {
            if stats.metadata_files >= metadata_limit || stats.metadata_bytes >= metadata_budget {
                parser.coverage.gap(
                    "Older parent metadata budget reached; some recent child scope may be unknown",
                );
                break;
            }
            let before = parser.coverage.bytes;
            if let Err(error) = metadata_probe(
                parser,
                candidate,
                end,
                metadata_budget - stats.metadata_bytes,
                false,
            ) {
                parser.coverage.error(format!(
                    "Parent metadata {}: {error}",
                    candidate.path.display()
                ));
            }
            stats.metadata_files += 1;
            stats.metadata_bytes += parser.coverage.bytes - before;
            if candidate.frame.source == source && candidate.frame.session == id {
                matched = true;
                if let Some(next) = &candidate.frame.parent {
                    pending.push((source.clone(), next.clone()));
                }
                break;
            }
        }
        if !matched
            && !parser
                .identities
                .get(&(source, id))
                .is_some_and(|p| p.cwd.is_some())
        {
            parser.coverage.gap("Required older parent metadata unavailable in bounded discovery; child attribution may be incomplete");
        }
    }
    let priority = |candidate: &Candidate| {
        if candidate.cwds.iter().any(|cwd| roots.contains(cwd))
            || attributed(
                &candidate.frame,
                &parser.identities,
                roots,
                &request.session_ids,
            )
        {
            0
        } else if candidate.cwds.len() != 1 {
            1
        } else {
            2
        }
    };
    recent.sort_by(|a, b| {
        priority(a)
            .cmp(&priority(b))
            .then(b.modified.cmp(&a.modified))
            .then(a.path.cmp(&b.path))
    });
    stats.prioritized_project_files = recent.iter().filter(|c| priority(c) == 0).count();
    stats.mixed_or_unknown_files = recent.iter().filter(|c| c.cwds.len() != 1).count();
    if recent.iter().any(|c| c.cwds.len() > 1) {
        parser.coverage.gap("Mixed-scope transcript metadata observed; recent bodies retained, missing-cwd inheritance may remain ambiguous");
    }
    let frames = recent
        .iter()
        .map(|c| (c.path.clone(), c.frame.clone()))
        .collect();
    let paths = recent.into_iter().map(|c| c.path).collect();
    parser.coverage.discovery = Some(stats);
    (paths, frames)
}

fn configured_roots(
    home: &Path,
    codex_home: Option<PathBuf>,
    claude_config: Option<PathBuf>,
) -> Vec<PathBuf> {
    vec![
        codex_home
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| home.join(".codex"))
            .join("sessions"),
        claude_config
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| home.join(".claude"))
            .join("projects"),
    ]
}

fn collect_from_roots(
    request: &Request,
    end: DateTime<Utc>,
    source_roots: Option<&[PathBuf]>,
) -> Result<Value, String> {
    if !(1..=10_080).contains(&request.window_minutes)
        || !(1..=2_147_483_648).contains(&request.max_bytes)
        || !(1..=1024).contains(&request.max_files)
        || request.transcripts.len() > 1024
        || request.session_ids.len() > 256
    {
        return Err("invalid telemetry window/files/bytes bounds".into());
    }
    let base = Path::new(&request.base_dir)
        .canonicalize()
        .map_err(|e| format!("base_dir: {e}"))?;
    if !base.is_dir() {
        return Err("base_dir must be a directory".into());
    }
    let roots = project_roots(&base);
    let start = end - Duration::minutes(request.window_minutes as i64);
    let mut parser = Parser::new()?;
    let mut paths = request
        .transcripts
        .iter()
        .map(|path| {
            let path = PathBuf::from(path);
            if path.is_absolute() {
                path
            } else {
                base.join(path)
            }
        })
        .collect::<Vec<_>>();
    let mut frames = BTreeMap::new();
    if paths.is_empty() {
        let automatic_roots = if let Some(roots) = source_roots {
            roots.to_vec()
        } else {
            let home = std::env::var_os("USERPROFILE")
                .or_else(|| std::env::var_os("HOME"))
                .ok_or("user home unavailable")?;
            let home = PathBuf::from(home);
            configured_roots(
                &home,
                std::env::var_os("CODEX_HOME").map(PathBuf::from),
                std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from),
            )
        };
        (paths, frames) = auto_paths(request, &automatic_roots, &roots, start, end, &mut parser);
    }
    let mut unique = BTreeSet::new();
    paths.retain(|p| unique.insert(norm(p)));
    if paths.len() > request.max_files {
        parser.coverage.gap("Transcript file budget reached");
        paths.truncate(request.max_files);
    }
    for (index, path) in paths.iter().enumerate() {
        let remaining = request.max_bytes.saturating_sub(parser.coverage.bytes);
        if remaining == 0 {
            parser.coverage.gap("Transcript byte budget reached");
            break;
        }
        let allocation = remaining / (paths.len() - index) as u64;
        let mut file = match File::open(path) {
            Ok(f) => f,
            Err(e) => {
                parser.coverage.error(format!("{}: {e}", path.display()));
                continue;
            }
        };
        let metadata = file.metadata().map_err(|e| e.to_string())?;
        if !metadata.is_file() {
            parser
                .coverage
                .error(format!("Not a regular transcript: {}", path.display()));
            continue;
        }
        parser.coverage.files += 1;
        let mut frame = frames
            .remove(path)
            .unwrap_or_else(|| initial_identity(path));
        let length = metadata.len().min(allocation);
        let result = if metadata.len() > allocation {
            parser.coverage.gap("Large transcripts sampled by bounded metadata head and recent tail; window may be incomplete");
            let head = length.min(65_536).min(length / 4);
            parser
                .region(&mut file, path, 0, head, &mut frame, end)
                .and_then(|()| {
                    parser.region(
                        &mut file,
                        path,
                        metadata.len() - (length - head),
                        length - head,
                        &mut frame,
                        end,
                    )
                })
        } else {
            parser.region(&mut file, path, 0, length, &mut frame, end)
        };
        if let Err(e) = result {
            parser.coverage.error(format!("{}: {e}", path.display()));
        }
        if file.metadata().is_ok_and(|m| m.len() != metadata.len()) {
            parser
                .coverage
                .gap("Transcript changed during snapshot; partial append/replacement coverage");
        }
    }
    parser.coverage.gap(
        "Hermes project usage coverage is unknown; no Hermes database provider is implemented",
    );
    parser.coverage.gaps.insert("Character counts and literal wrapper patterns are estimates, not billed tokens; dynamic calls are invisible".into());
    parser.events.sort_by(|a, b| {
        a.timestamp
            .cmp(&b.timestamp)
            .then(a.reference.path.cmp(&b.reference.path))
            .then(a.reference.offset.cmp(&b.reference.offset))
    });
    let mut usage: BTreeMap<(String, String, String, String), UsageRecord> = BTreeMap::new();
    let mut tools = BTreeMap::new();
    type OutputRecords = BTreeMap<(String, String, String, String), (Identity, u64, Reference)>;
    let mut outputs = OutputRecords::new();
    let mut schemas = BTreeSet::new();
    let mut buckets = BTreeMap::new();
    let mut last_activity: Option<DateTime<Utc>> = None;
    for event in parser.events {
        if !attributed(
            &event.identity,
            &parser.identities,
            &roots,
            &request.session_ids,
        ) {
            continue;
        }
        let inside = event.timestamp >= start;
        if inside && !matches!(&event.kind, EventKind::Schema(_)) {
            last_activity = Some(last_activity.map_or(event.timestamp, |t| t.max(event.timestamp)));
        }
        match event.kind {
            EventKind::Usage {
                id,
                usage: observed,
            } => {
                let key = response_key(&event.identity, id);
                let record = usage.entry(key).or_default();
                record.identity = event.identity;
                record.total.merge(observed);
                if inside {
                    record.in_window = true;
                    record.reference = Some(event.reference);
                } else {
                    record.baseline.merge(observed);
                }
            }
            EventKind::Tool {
                id,
                name,
                input_hash,
                metrics,
            } if inside => {
                let key = response_key(&event.identity, id);
                tools.entry(key).or_insert((
                    event.identity,
                    name,
                    input_hash,
                    metrics,
                    event.reference,
                ));
            }
            EventKind::Output { id, chars } if inside => {
                let key = response_key(&event.identity, id);
                let entry = outputs
                    .entry(key)
                    .or_insert((event.identity, 0, event.reference));
                entry.1 = entry.1.max(chars);
            }
            EventKind::Schema(chars)
                if inside
                    && schemas.insert((event.reference.path.clone(), event.reference.offset)) =>
            {
                let b = bucket(&mut buckets, &event.identity);
                b.metrics.schema_chars += chars;
                reference(b, event.reference);
            }
            _ => {}
        }
    }
    for record in usage.into_values().filter(|r| r.in_window) {
        let value = record.total.metrics(&record.identity.source);
        let baseline = record.baseline.metrics(&record.identity.source);
        let metrics = Metrics {
            calls: 1,
            input_tokens: value.input_tokens.saturating_sub(baseline.input_tokens),
            uncached_input_tokens: value
                .uncached_input_tokens
                .saturating_sub(baseline.uncached_input_tokens),
            cache_read_tokens: value
                .cache_read_tokens
                .saturating_sub(baseline.cache_read_tokens),
            cache_write_tokens: value
                .cache_write_tokens
                .saturating_sub(baseline.cache_write_tokens),
            output_tokens: value.output_tokens.saturating_sub(baseline.output_tokens),
            reasoning_output_tokens: value
                .reasoning_output_tokens
                .saturating_sub(baseline.reasoning_output_tokens)
                .min(value.output_tokens.saturating_sub(baseline.output_tokens)),
            context_peak: value.input_tokens,
            context_sum: value.input_tokens,
            ..Metrics::default()
        };
        let b = bucket(&mut buckets, &record.identity);
        b.metrics.add(&metrics);
        if let Some(r) = record.reference {
            reference(b, r);
        }
    }
    let mut inputs = BTreeSet::new();
    for (identity, _name, input, metrics, r) in tools.values() {
        let mut metrics = *metrics;
        if !inputs.insert((bucket_key(identity), input.clone())) {
            metrics.repeated_inputs += 1;
        }
        let b = bucket(&mut buckets, identity);
        b.metrics.add(&metrics);
        reference(b, r.clone());
    }
    for (key, (mut identity, chars, r)) in outputs {
        if let Some((owner, _, _, _, _)) = tools.get(&key) {
            identity = owner.clone();
        }
        let b = bucket(&mut buckets, &identity);
        b.metrics.tool_output_chars += chars;
        b.metrics.large_outputs += u64::from(chars >= 20_000);
        reference(b, r);
    }
    let mut totals = Metrics::default();
    let sessions = buckets.into_values().collect::<Vec<_>>();
    for session in &sessions {
        totals.add(&session.metrics);
    }
    Ok(
        json!({"window_start":start.to_rfc3339(),"window_end":end.to_rfc3339(),"last_activity":last_activity.map(|t|t.to_rfc3339()),"sessions":sessions,"totals":totals,"coverage":parser.coverage}),
    )
}

#[cfg(test)]
#[path = "telemetry_tests.rs"]
mod tests;
