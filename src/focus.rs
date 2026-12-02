//! Advisory focus review over a bounded, explicitly scoped observation stream.
mod intent;
mod model;
mod monitor;
pub mod observer;

use crate::continuity::evidence::digest;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, path::Path};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Scope {
    pub project: String,
    pub task: String,
    pub thread: String,
    pub actor: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub base_dir: String,
    /// Workspace-relative JSONL path. The caller enrolls the exact observer.
    pub stream: String,
    pub scope: Scope,
    pub criterion: String,
    /// Controller-declared acceptance criterion wording for the reviewed frontier.
    pub criterion_summary: Option<String>,
    /// Independently reviewed gate obligations. Each pin must name the gate,
    /// scope, criterion and check SHA-256 before it can credit progress.
    #[serde(default)]
    pub required_gates: std::collections::BTreeMap<String, crate::continuity::FileRef>,
    /// Pinned original goal record and a bounded ACS context selection.
    pub intent: Option<IntentRequest>,
    pub checkpoint: Option<Checkpoint>,
    /// Tail attachment intentionally omits all preceding events.
    #[serde(default)]
    pub attach_at_end: bool,
    #[serde(default)]
    pub use_model: bool,
    /// Include full exact human quotes instead of returning source pins only.
    #[serde(default)]
    pub include_quotes: bool,
    #[serde(default = "default_bytes")]
    pub max_bytes: usize,
}
fn default_bytes() -> usize {
    monitor::MAX_BATCH
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct IntentRequest {
    pub goal_id: String,
    pub goal_ledger: crate::continuity::FileRef,
    pub compartment_ids: BTreeSet<String>,
    pub scope: String,
    #[serde(default)]
    pub preconditions: BTreeSet<String>,
    /// Explicitly reviewed feedback relevant to this acceptance criterion.
    #[serde(default)]
    pub criterion_feedback_ids: BTreeSet<String>,
    /// Reviewed native prompt which advanced the active thread since the original goal.
    pub human_frontier_sha256: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Observation {
    pub version: u32,
    pub scope: Scope,
    /// Monotonically increasing within this scope. Duplicate sequence values
    /// are replays. Producers preserve sequence across a rotation.
    pub sequence: u64,
    pub id: String,
    /// Optional producer-approved safe summary. Never populate with raw tool input or output.
    pub excerpt: Option<String>,
    pub observed: Observed,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Observed {
    Validation {
        criterion: String,
        basis_sha256: String,
        check_sha256: String,
        result_sha256: String,
        independent_gate: Option<String>,
    },
    Attempt {
        criterion: String,
        basis_sha256: String,
        hypothesis_sha256: String,
        result_sha256: String,
        failed: bool,
    },
    Denial {
        criterion: String,
        basis_sha256: String,
        gate_sha256: String,
        proven_blocker: bool,
    },
    Progress {
        criterion: String,
        basis_sha256: String,
        result_sha256: String,
        #[serde(default)]
        considered_feedback: BTreeSet<String>,
    },
    ToolWait {
        tool: String,
        blocking_ms: Option<u64>,
        interactive: bool,
    },
    SafeBoundary {
        receipt: crate::continuity::FileRef,
    },
    HumanTurn {
        receipt: crate::continuity::FileRef,
    },
    CoverageGap,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Cursor {
    offset: u64,
    anchor: Option<String>,
    identity: Option<u64>,
    discarding: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Checkpoint {
    version: u32,
    binding: String,
    cursor: Cursor,
    sequence: u64,
    generation: u64,
    intent_pin: Option<String>,
    model_reviewed: Option<String>,
    run: Option<Run>,
    last_notice: Option<String>,
    last_reported: Option<String>,
    #[serde(default)]
    gap_after: u64,
    #[serde(default)]
    counterevidence: Vec<EvidenceRef>,
    #[serde(default)]
    used_gates: BTreeSet<String>,
    #[serde(default)]
    latest_human: Option<String>,
    gaps: BTreeSet<String>,
}

impl Checkpoint {
    fn new(binding: String) -> Self {
        Self {
            version: 1,
            binding,
            cursor: Cursor::default(),
            sequence: 0,
            generation: 0,
            intent_pin: None,
            model_reviewed: None,
            run: None,
            last_notice: None,
            last_reported: None,
            gap_after: 0,
            counterevidence: Vec::new(),
            used_gates: BTreeSet::new(),
            latest_human: None,
            gaps: BTreeSet::new(),
        }
    }

    fn rotate(&mut self) {
        self.cursor = Cursor::default();
        self.run = None;
        self.counterevidence.clear();
        self.gap_after = self.sequence;
        self.generation = self.generation.saturating_add(1);
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Signal {
    UnchangedValidation,
    RepeatedFailedAttempt,
    RepeatedDenial,
    ProvenBlocker,
    ApplicableFeedback,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EvidenceRef {
    pub id: String,
    pub offset: u64,
    pub sha256: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Run {
    signal: Signal,
    fingerprint: String,
    evidence: Vec<EvidenceRef>,
    count: u64,
}

#[derive(Debug, Default, Serialize, JsonSchema)]
pub struct Coverage {
    pub read_bytes: usize,
    pub partial_line: bool,
    pub backlog: bool,
    pub accepted: usize,
    pub replayed: usize,
    pub other_scope: usize,
    pub completion_waits: usize,
    pub current_episode_complete: bool,
    pub gaps: BTreeSet<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Recommendation {
    pub signal: Signal,
    pub key: String,
    /// Stable IDs of current observed rows, never model-generated references.
    pub evidence_ids: Vec<String>,
    pub source_rows: Vec<EvidenceRef>,
    pub next_step: &'static str,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Report {
    pub tool: &'static str,
    pub state: &'static str,
    pub checkpoint: Checkpoint,
    pub coverage: Coverage,
    pub intent: intent::Intent,
    pub recommendation: Option<Recommendation>,
    pub model: model::ModelReport,
    /// A ready notice is report-only until an installed host supplies actual forwarding evidence.
    pub delivery: &'static str,
    pub acknowledgement: &'static str,
    #[serde(skip)]
    #[schemars(skip)]
    packet: Option<Result<model::Packet, model::PacketIssue>>,
    #[serde(skip)]
    #[schemars(skip)]
    active_key: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct RequestFile {
    base_dir: String,
    request_file: crate::continuity::FileRef,
}

/// Parse the deferred MCP/CLI request. None selects schema discovery.
pub fn parse_request(value: serde_json::Value) -> Result<Option<Request>, String> {
    if value == serde_json::json!({"schema":true}) {
        return Ok(None);
    }
    let raw = serde_json::to_vec(&value).map_err(|e| e.to_string())?;
    if raw.len() > 131_072 {
        return Err("Focus request exceeds 128 KiB".into());
    }
    if value.get("request_file").is_none() {
        let request = serde_json::from_value(value).map_err(|e| format!("Focus request: {e}"))?;
        return Ok(Some(request));
    }
    let reference: RequestFile =
        serde_json::from_value(value).map_err(|e| format!("Focus request file: {e}"))?;
    let root = Path::new(&reference.base_dir)
        .canonicalize()
        .map_err(|e| e.to_string())?;
    stream_path(&root, &reference.request_file.path)?;
    let bytes = crate::continuity::evidence::verify(&root, &reference.request_file, 131_072)?;
    let q: Request =
        serde_json::from_slice(&bytes).map_err(|e| format!("Pinned focus request: {e}"))?;
    if Path::new(&q.base_dir)
        .canonicalize()
        .map_err(|e| e.to_string())?
        != root
    {
        return Err("Pinned focus request belongs to another workspace".into());
    }
    Ok(Some(q))
}

pub fn schema() -> serde_json::Value {
    serde_json::json!({
        "request": schemars::schema_for!(Request),
        "request_file": schemars::schema_for!(RequestFile),
        "ack": {"request":{"ack":{"key":"notice SHA-256","nonce":"nonce supplied by the native hook"}}},
        "observation": schemars::schema_for!(Observation),
        "report": schemars::schema_for!(Report)
    })
}

pub async fn execute(q: Request, kev: Option<&crate::kev::KevClient>) -> Result<Report, String> {
    let include_quotes = q.include_quotes;
    let original = q.use_model.then(|| q.clone());
    let mut report = tokio::task::spawn_blocking(move || review(q))
        .await
        .map_err(|e| format!("Focus worker: {e}"))??;
    if let Some(mut original) = original {
        report.model = model::classify(&report, kev).await;
        if let Some(key) = report.model.reviewed_key() {
            report.checkpoint.model_reviewed = Some(key.to_owned());
            original.checkpoint = Some(report.checkpoint.clone());
            original.attach_at_end = false;
            let prior = freshness(&report)?;
            match tokio::task::spawn_blocking(move || review(original))
                .await
                .map_err(|e| format!("Focus freshness worker: {e}"))?
            {
                Ok(latest) if freshness(&latest)? == prior && !latest.coverage.backlog => {}
                Ok(latest) => {
                    report = latest;
                    report.model = model::ModelReport::Stale;
                }
                Err(_) => {
                    report.model = model::ModelReport::Stale;
                    report.recommendation = None;
                    report.state = "insufficient_evidence";
                    report.delivery = "report_only";
                    report
                        .coverage
                        .gaps
                        .insert("Current evidence could not be verified after local review".into());
                }
            }
        }
    }
    if matches!(report.model, model::ModelReport::InsufficientContext { .. }) {
        report.active_key = None;
    }
    if !include_quotes {
        report.intent.elide_quotes();
    }
    Ok(report)
}

fn freshness(report: &Report) -> Result<String, String> {
    seal(&(
        report.checkpoint.generation,
        report.checkpoint.sequence,
        &report.packet,
        &report.active_key,
        report.coverage.current_episode_complete,
        &report.coverage.gaps,
    ))
}

fn seal(data: &impl Serialize) -> Result<String, String> {
    serde_json::to_vec(data)
        .map(|bytes| digest(&bytes))
        .map_err(|e| e.to_string())
}

fn valid_sha256(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}
fn bounded_key(text: &str) -> bool {
    !text.is_empty() && text.len() <= 128 && text.bytes().all(|b| !b.is_ascii_control())
}

fn bounded_text(value: &str, chars: usize) -> bool {
    !value.trim().is_empty()
        && value.chars().count() <= chars
        && !value.chars().any(char::is_control)
}

impl Checkpoint {
    fn credit(&mut self, reference: EvidenceRef) {
        if self.counterevidence.len() == 2 {
            self.counterevidence.remove(0);
        }
        self.counterevidence.push(reference);
    }
}

fn review(q: Request) -> Result<Report, String> {
    if ![
        &q.scope.project,
        &q.scope.task,
        &q.scope.thread,
        &q.scope.actor,
        &q.criterion,
    ]
    .into_iter()
    .all(|value| bounded_key(value))
        || !(32 * 1024..=monitor::MAX_BATCH).contains(&q.max_bytes)
        || q.required_gates.len() > 16
        || q.criterion_summary
            .as_deref()
            .is_some_and(|value| !bounded_text(value, 160))
    {
        return Err("Focus request requires bounded identities and max_bytes 32768..131072".into());
    }
    let root = Path::new(&q.base_dir)
        .canonicalize()
        .map_err(|e| format!("Focus base_dir: {e}"))?;
    let stream = stream_path(&root, &q.stream)?;
    let binding = seal(&(
        &root,
        &stream,
        &q.scope,
        &q.criterion,
        &q.criterion_summary,
        &q.required_gates,
    ))?;
    let first = q.checkpoint.is_none();
    let mut checkpoint = q
        .checkpoint
        .unwrap_or_else(|| Checkpoint::new(binding.clone()));
    if checkpoint.version != 1
        || checkpoint.binding != binding
        || checkpoint.gaps.len() > 16
        || checkpoint.gaps.iter().any(|gap| gap.len() > 160)
        || checkpoint.counterevidence.len() > 2
        || checkpoint.used_gates.len() > 32
        || checkpoint
            .run
            .as_ref()
            .is_some_and(|r| r.evidence.len() > 3)
        || (q.attach_at_end && !first)
    {
        return Err("Focus checkpoint is incompatible with this scope, stream or criterion".into());
    }
    let mut coverage = Coverage::default();
    if !first && checkpoint.cursor.anchor.is_none() {
        return Err("Focus checkpoint lacks a cursor seal".into());
    }
    if q.attach_at_end {
        monitor::attach(&stream, &mut checkpoint)?;
        coverage
            .gaps
            .insert("Late attachment omits earlier records".into());
    }
    let mut intent = intent::activate(&root, &q.scope, q.intent.as_ref())?;
    let pin = intent.pin()?;
    if checkpoint.intent_pin != pin {
        checkpoint.intent_pin = pin;
        checkpoint.generation = checkpoint.generation.saturating_add(1);
        checkpoint.run = None;
        checkpoint.counterevidence.clear();
        checkpoint.used_gates.clear();
    }
    let rows = monitor::read(&stream, &mut checkpoint, q.max_bytes, &mut coverage)?;
    let mut boundary = false;
    let mut changed = false;
    for row in rows {
        if row.observation.scope != q.scope {
            coverage.other_scope += 1;
            continue;
        }
        if row.observation.version != 1
            || !bounded_key(&row.observation.id)
            || row.observation.sequence == 0
            || row
                .observation
                .excerpt
                .as_deref()
                .is_some_and(|s| !bounded_text(s, 160))
        {
            coverage
                .gaps
                .insert("Invalid observation identity skipped".into());
            continue;
        }
        if row.observation.sequence <= checkpoint.sequence {
            coverage.replayed += 1;
            continue;
        }
        if row.observation.sequence != checkpoint.sequence.saturating_add(1) {
            coverage.gaps.insert("Observation sequence gap".into());
            checkpoint.run = None;
            checkpoint.counterevidence.clear();
            checkpoint.gap_after = row.observation.sequence.saturating_sub(1);
        }
        checkpoint.sequence = row.observation.sequence;
        coverage.accepted += 1;
        let reference = EvidenceRef {
            id: row.observation.id.clone(),
            offset: row.offset,
            sha256: row.sha256,
        };
        if independent_gate(
            &root,
            &q.scope,
            &q.criterion,
            &q.required_gates,
            &row.observation.observed,
            &mut checkpoint.used_gates,
        )? {
            checkpoint.credit(reference);
            checkpoint.run = None;
            changed = true;
            boundary = false;
            continue;
        }
        let (signal, fingerprint) = match &row.observation.observed {
            Observed::ToolWait {
                tool,
                blocking_ms,
                interactive,
            } => {
                if crate::token_critic::telemetry::is_completion_wait(
                    tool,
                    *blocking_ms,
                    *interactive,
                ) {
                    coverage.completion_waits += 1;
                    checkpoint.credit(reference);
                }
                continue;
            }
            Observed::HumanTurn { receipt } => {
                if monitor::native_human_turn(&root, &q.scope, &row.observation.id, receipt) {
                    checkpoint.latest_human = Some(receipt.sha256.clone());
                    checkpoint.generation = checkpoint.generation.saturating_add(1);
                    checkpoint.gap_after = checkpoint.sequence;
                    checkpoint.run = None;
                    checkpoint.counterevidence.clear();
                } else {
                    coverage
                        .gaps
                        .insert("Human turn receipt could not establish native scope".into());
                    checkpoint.gap_after = checkpoint.sequence;
                    checkpoint.run = None;
                }
                continue;
            }
            Observed::SafeBoundary { receipt } => {
                boundary = monitor::native_boundary(&root, &q.scope, &row.observation.id, receipt);
                if !boundary {
                    coverage.gaps.insert(
                        "Boundary receipt did not match an exact scoped native event".into(),
                    );
                }
                continue;
            }
            Observed::CoverageGap => {
                coverage
                    .gaps
                    .insert("Observer reported incomplete event coverage".into());
                checkpoint.gap_after = checkpoint.sequence;
                checkpoint.counterevidence.clear();
                checkpoint.run = None;
                continue;
            }
            other => match classify_observation(other, &q.criterion, &intent) {
                Ok(Some(value)) => value,
                Ok(None) => continue,
                Err(_) => {
                    coverage
                        .gaps
                        .insert("Invalid evidence fingerprint skipped".into());
                    checkpoint.gap_after = checkpoint.sequence;
                    checkpoint.run = None;
                    continue;
                }
            },
        };
        boundary = false;
        let Some(signal) = signal else {
            changed = true;
            checkpoint.credit(reference);
            checkpoint.run = None;
            continue;
        };
        let run = checkpoint.run.get_or_insert_with(|| Run {
            signal: signal.clone(),
            fingerprint: fingerprint.clone(),
            evidence: vec![],
            count: 0,
        });
        if run.fingerprint != fingerprint || run.signal != signal {
            *run = Run {
                signal,
                fingerprint,
                evidence: vec![],
                count: 0,
            };
            changed = true;
        }
        if run
            .evidence
            .iter()
            .any(|entry| entry.id == row.observation.id)
        {
            coverage.replayed += 1;
            continue;
        }
        if run.evidence.len() < threshold(&run.signal) as usize {
            run.evidence.push(reference);
        }
        run.count = run.count.saturating_add(1);
    }
    if coverage.gaps.iter().any(|gap| {
        gap.starts_with("Unrecognized complete") || gap.starts_with("Oversized observation")
    }) {
        checkpoint.gap_after = checkpoint.sequence;
        checkpoint.run = None;
        checkpoint.counterevidence.clear();
    }
    checkpoint.gaps.extend(coverage.gaps.iter().cloned());
    coverage.gaps = checkpoint.gaps.clone();
    if let Some(source) = checkpoint.latest_human.as_deref()
        && q.intent
            .as_ref()
            .and_then(|intent| intent.human_frontier_sha256.as_deref())
            != Some(source)
        && intent.goal.as_ref().map(|goal| goal.source_sha256.as_str()) != Some(source)
    {
        intent
            .gaps
            .push("A newer human prompt requires a reviewed intent frontier".into());
        intent.goal = None;
    }
    let mut recommendation = None;
    let mut packet = None;
    let mut active_key = None;
    let mut delivery = "report_only";
    let mut state = if intent.goal.is_none() {
        "insufficient_evidence"
    } else if changed {
        "progressing"
    } else {
        "monitor"
    };
    if let Some(run) = &checkpoint.run
        && run.count >= threshold(&run.signal)
        && !coverage.backlog
        && let Some(support) = monitor::verify(&stream, &q.scope, &q.criterion, &intent, run)?
    {
        coverage.current_episode_complete = support
            .first()
            .is_some_and(|row| row.sequence > checkpoint.gap_after);
        let counter = monitor::counterevidence(&stream, &q.scope, &checkpoint.counterevidence)?;
        packet = Some(model::Packet::new(
            &q.criterion,
            q.criterion_summary.as_deref(),
            &intent,
            &support,
            &counter,
        ));
        state = if run.signal == Signal::ProvenBlocker {
            "blocked"
        } else if intent.goal.is_some() {
            "needs_reframe"
        } else {
            "insufficient_evidence"
        };
        let key = seal(&(
            &checkpoint.binding,
            checkpoint.generation,
            &run.signal,
            &run.fingerprint,
            run.evidence.first(),
        ))?;
        if !q.use_model || packet.as_ref().is_some_and(Result::is_ok) {
            active_key = Some(key.clone());
        }
        if (checkpoint.last_reported.as_deref() != Some(&key)
            || (boundary && checkpoint.last_notice.as_deref() != Some(&key)))
            && intent.goal.is_some()
        {
            checkpoint.last_reported = Some(key.clone());
            recommendation = Some(Recommendation {
                signal: run.signal.clone(),
                key: key.clone(),
                evidence_ids: run.evidence.iter().map(|entry| entry.id.clone()).collect(),
                source_rows: run.evidence.clone(),
                next_step: next_step(&run.signal),
            });
            if boundary {
                checkpoint.last_notice = Some(key);
                delivery = "boundary_observed_delivery_unverified";
            }
        }
    }
    Ok(Report {
        tool: "focus_critic",
        state,
        checkpoint,
        coverage,
        intent,
        recommendation,
        model: model::ModelReport::NotRequested,
        delivery,
        acknowledgement: "not_observed",
        packet,
        active_key,
    })
}

fn stream_path(root: &Path, relative: &str) -> Result<std::path::PathBuf, String> {
    if relative.contains([':', '\\'])
        || Path::new(relative)
            .components()
            .any(|part| !matches!(part, std::path::Component::Normal(_)))
    {
        return Err("Focus stream requires a workspace-relative path".into());
    }
    let path = root
        .join(relative)
        .canonicalize()
        .map_err(|e| format!("Focus stream: {e}"))?;
    if !path.starts_with(root) || !path.is_file() {
        return Err("Focus stream must be contained in the project".into());
    }
    Ok(path)
}

fn threshold(signal: &Signal) -> u64 {
    if *signal == Signal::ProvenBlocker {
        1
    } else {
        3
    }
}

fn classify_observation(
    observation: &Observed,
    target: &str,
    intent: &intent::Intent,
) -> Result<Option<(Option<Signal>, String)>, String> {
    let (criterion, basis, check, output, signal) = match observation {
        Observed::Validation {
            criterion,
            basis_sha256,
            check_sha256,
            result_sha256,
            ..
        } => (
            criterion,
            basis_sha256,
            check_sha256,
            result_sha256,
            Some(Signal::UnchangedValidation),
        ),
        Observed::Attempt {
            criterion,
            basis_sha256,
            hypothesis_sha256,
            result_sha256,
            failed,
        } => (
            criterion,
            basis_sha256,
            hypothesis_sha256,
            result_sha256,
            failed.then_some(Signal::RepeatedFailedAttempt),
        ),
        Observed::Denial {
            criterion,
            basis_sha256,
            gate_sha256,
            proven_blocker,
        } => (
            criterion,
            basis_sha256,
            gate_sha256,
            gate_sha256,
            Some(if *proven_blocker {
                Signal::ProvenBlocker
            } else {
                Signal::RepeatedDenial
            }),
        ),
        Observed::Progress {
            criterion,
            basis_sha256,
            result_sha256,
            considered_feedback,
        } => (
            criterion,
            basis_sha256,
            result_sha256,
            result_sha256,
            (!intent.relevant_feedback.is_subset(considered_feedback))
                .then_some(Signal::ApplicableFeedback),
        ),
        _ => return Ok(None),
    };
    if criterion != target {
        return Ok(None);
    }
    if ![basis, check, output]
        .into_iter()
        .all(|text| valid_sha256(text))
    {
        return Err("Focus observation requires SHA-256 evidence fingerprints".into());
    }
    Ok(Some((signal, seal(&(basis, check, output))?)))
}

fn independent_gate(
    root: &Path,
    scope: &Scope,
    criterion: &str,
    pins: &std::collections::BTreeMap<String, crate::continuity::FileRef>,
    event: &Observed,
    used: &mut BTreeSet<String>,
) -> Result<bool, String> {
    let Observed::Validation {
        criterion: subject,
        basis_sha256,
        check_sha256,
        result_sha256,
        independent_gate: Some(id),
    } = event
    else {
        return Ok(false);
    };
    let Some(pin) = pins.get(id) else {
        return Ok(false);
    };
    if subject != criterion
        || used.len() >= 32
        || ![basis_sha256, check_sha256, result_sha256]
            .into_iter()
            .all(|v| valid_sha256(v))
    {
        return Ok(false);
    }
    let distinct = seal(&(id, basis_sha256, check_sha256, result_sha256))?;
    if used.contains(&distinct) || stream_path(root, &pin.path).is_err() {
        return Ok(false);
    }
    let Ok(bytes) = crate::continuity::evidence::verify(root, pin, 16_384) else {
        return Ok(false);
    };
    let authority = crate::ungrep::memory_records::Binding {
        path: pin.path.clone(),
        sha256: pin.sha256.clone(),
        start: 0,
        end: bytes.len(),
    };
    if !crate::ungrep::memory::policy(root).is_ok_and(|policy| {
        policy.project == scope.project && policy.authority_sources.contains(&authority)
    }) {
        return Ok(false);
    }
    let Ok(proof) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
        return Ok(false);
    };
    let expected = serde_json::json!({"version":1,"scope":scope,"criterion":criterion,"gate_id":id,
        "check_sha256":check_sha256});
    if proof != expected {
        return Ok(false);
    }
    Ok(used.insert(distinct))
}

fn next_step(signal: &Signal) -> &'static str {
    match signal {
        Signal::UnchangedValidation => {
            "Identify the missing acceptance evidence and run the check that can produce it."
        }
        Signal::RepeatedFailedAttempt => {
            "Use framing_critic with a pinned reproduction and a check that can distinguish the remaining hypotheses."
        }
        Signal::RepeatedDenial => {
            "Identify the authoritative gate and owner. Check what evidence or authorization can change its result."
        }
        Signal::ProvenBlocker => {
            "Preserve the exact gate evidence and route the blocker to its owner."
        }
        Signal::ApplicableFeedback => {
            "Read the source-verified feedback for this criterion and state the check that would demonstrate it was addressed."
        }
    }
}
