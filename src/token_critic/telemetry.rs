//! Bounded, read-only provider telemetry. Character counts are not billed tokens.
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Duration, Utc};
use regex::Regex;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

mod discovery;
mod parser;
pub(crate) use parser::is_completion_wait;

use discovery::{auto_paths, configured_roots, initial_identity, project_roots};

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
    completion_waits: u64,
    repeated_completion_waits: u64,
    repeated_work_candidates: u64,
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
        self.completion_waits = self.completion_waits.saturating_add(rhs.completion_waits);
        self.repeated_completion_waits = self
            .repeated_completion_waits
            .saturating_add(rhs.repeated_completion_waits);
        self.repeated_work_candidates = self
            .repeated_work_candidates
            .saturating_add(rhs.repeated_work_candidates);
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

struct Parser {
    events: Vec<Event>,
    identities: BTreeMap<(String, String), Identity>,
    coverage: Coverage,
    nested: Regex,
    parallel: Regex,
    metadata_only: bool,
    metadata_cwds: BTreeSet<String>,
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
            if metrics.completion_waits > 0 {
                metrics.repeated_completion_waits += 1;
            } else {
                metrics.repeated_work_candidates += 1;
            }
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
