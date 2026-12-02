//! One bounded atomically published journal; projections never execute tools.
use super::{
    context,
    intake::Submit,
    stages::{ALL, Projection, Stage},
};
use crate::jobs::store;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    time::Instant,
};

pub const MAX_JOURNAL: usize = 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Event {
    pub sequence: u64,
    pub event_id: String,
    pub operation_id: String,
    pub attempt: u32,
    pub branch_id: String,
    pub stage: Stage,
    pub kind: String,
    pub invariant: String,
    pub outcome: String,
    pub previous_hash: String,
    pub event_hash: String,
    pub observed_at: String,
    pub clock_id: String,
    pub elapsed_ms: u64,
    pub input_ref: String,
    pub output: Value,
}

fn event_hash(event: &Event) -> Result<String, String> {
    let mut value = serde_json::to_value(event).map_err(|e| e.to_string())?;
    value
        .as_object_mut()
        .ok_or("event is not an object")?
        .remove("event_hash");
    // Pinned Rust-only serialization, intentionally distinct from the draft's
    // cross-language canonical algorithm and existing backend plan fingerprint.
    store::hash(&value)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Journal {
    pub schema_version: String,
    pub job_id: String,
    pub request_sha256: String,
    pub source_sha256: String,
    pub source: Submit,
    pub context: Option<context::Receipt>,
    pub events: Vec<Event>,
}

impl Journal {
    pub fn new(source: Submit, request_sha256: String) -> Self {
        Self {
            schema_version: "kritic.pipeline.journal.v1".into(),
            job_id: source.job_id.clone(),
            request_sha256,
            source_sha256: context::digest(source.source.original_prompt.as_bytes()),
            source,
            context: None,
            events: Vec::new(),
        }
    }

    pub fn append(
        &mut self,
        stage: Stage,
        kind: &str,
        outcome: &str,
        output: Value,
        clock: &str,
        start: Instant,
    ) -> Result<(), String> {
        if self.events.len() >= 128 {
            return Err("pipeline journal event budget exhausted".into());
        }
        let sequence = self.events.len() as u64 + 1;
        let mut event = Event {
            sequence,
            event_id: format!("{}:{sequence}", self.job_id),
            operation_id: format!("{}:{stage:?}:1", self.job_id),
            attempt: 1,
            branch_id: "main".into(),
            stage,
            kind: kind.into(),
            invariant: stage.invariant().into(),
            outcome: outcome.into(),
            previous_hash: self
                .events
                .last()
                .map_or_else(String::new, |e| e.event_hash.clone()),
            event_hash: String::new(),
            observed_at: chrono::Utc::now().to_rfc3339(),
            clock_id: clock.into(),
            elapsed_ms: u64::try_from(start.elapsed().as_millis()).map_err(|e| e.to_string())?,
            input_ref: self.request_sha256.clone(),
            output,
        };
        event.event_hash = event_hash(&event)?;
        self.events.push(event);
        self.project(self.events.len() as u64)?;
        Ok(())
    }

    /// Verify the complete retained ledger before projecting even a prefix.
    /// Corrupt later records cannot be hidden by asking for an earlier checkpoint.
    pub fn project(&self, through: u64) -> Result<Projection, String> {
        if self.schema_version != "kritic.pipeline.journal.v1"
            || self.source.job_id != self.job_id
            || self.request_sha256 != store::hash(&self.source)?
            || self.source_sha256 != context::digest(self.source.source.original_prompt.as_bytes())
            || through > self.events.len() as u64
        {
            return Err("journal_integrity: invalid schema/source/checkpoint".into());
        }
        let mut projection = Projection::default();
        let mut selected = projection.clone();
        let mut previous = String::new();
        let mut passed = false;
        let mut receipt_hash = Value::Null;
        for (index, event) in self.events.iter().enumerate() {
            if event.sequence != index as u64 + 1
                || event.previous_hash != previous
                || event.event_hash != event_hash(event)?
                || event.input_ref != self.request_sha256
                || event.invariant != event.stage.invariant()
                || event.branch_id != "main"
                || event.attempt != 1
                || event.event_id != format!("{}:{}", self.job_id, event.sequence)
                || event.operation_id != format!("{}:{:?}:1", self.job_id, event.stage)
            {
                return Err(format!(
                    "journal_integrity: corrupt event; last_verified_sequence={index}"
                ));
            }
            match event.kind.as_str() {
                "stage_enter" => {
                    projection.enter(event.stage)?;
                    passed = false;
                    receipt_hash = Value::Null;
                }
                "invariant" if projection.active && projection.stage == event.stage => {
                    passed = event.outcome == "pass"
                        && event.output["receipt_sha256"] == store::hash(&event.output["receipt"])?;
                    receipt_hash = event.output["receipt_sha256"].clone();
                    if !passed {
                        return Err("journal_integrity: invalid invariant receipt".into());
                    }
                    if event.stage == Stage::Execute
                        && (event.output["receipt"]["status"] != "succeeded"
                            || event.output["receipt"]["terminal_receipt"]["sha256"]
                                .as_str()
                                .is_none())
                    {
                        return Err(
                            "journal_integrity: execution receipt missing terminal evidence".into(),
                        );
                    }
                    if event.stage == Stage::Verify
                        && event.output["receipt"]["goal_verified"] != true
                    {
                        return Err(
                            "journal_integrity: verification receipt missing criterion success"
                                .into(),
                        );
                    }
                    if event.stage == Stage::Publish
                        && (event.output["receipt"]["published"] != true
                            || event.output["receipt"]["publication_scope"] != "local")
                    {
                        return Err("journal_integrity: local publication receipt missing".into());
                    }
                    if event.stage == Stage::Context && passed && self.context.is_none() {
                        return Err("context_missing: ACS receipt is mandatory".into());
                    }
                    if event.stage == Stage::Context && passed {
                        let r = self.context.as_ref().ok_or("context_missing")?;
                        if r.sha256
                            != store::hash(
                                &json!({"packet":r.packet,"dependencies":r.dependency_pins,"focus":r.task_focus}),
                            )?
                            || event.output["receipt"]["context_sha256"] != r.sha256
                        {
                            return Err("journal_integrity: context receipt hash mismatch".into());
                        }
                    }
                }
                "stage_exit" if event.outcome == "completed" => {
                    if event.output["receipt_sha256"] != receipt_hash {
                        return Err("journal_integrity: stage exit receipt differs".into());
                    }
                    projection.exit(event.stage, passed)?
                }
                "dispatch"
                    if projection.active
                        && projection.stage == Stage::Execute
                        && event.stage == Stage::Execute
                        && !projection.execution_started =>
                {
                    projection.execution_started = true;
                }
                "transport_uncertain"
                    if projection.active
                        && projection.stage == Stage::Execute
                        && event.stage == Stage::Execute
                        && projection.execution_started => {}
                "failure" if projection.stage == event.stage => projection.fail(
                    event.output["message"]
                        .as_str()
                        .ok_or("failure missing exact message")?,
                )?,
                _ => {
                    return Err(format!(
                        "journal_integrity: invalid event transition at {}",
                        event.sequence
                    ));
                }
            }
            previous = event.event_hash.clone();
            if event.sequence == through {
                selected = projection.clone();
            }
        }
        Ok(selected)
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        self.project(self.events.len() as u64)?;
        if serde_json::to_vec(self).map_err(|e| e.to_string())?.len() > MAX_JOURNAL {
            return Err("pipeline journal exceeds 1 MiB; no further stage admitted".into());
        }
        store::atomic_json(path, self)
    }

    pub fn load(path: &Path) -> Result<Self, String> {
        let journal: Self = serde_json::from_slice(&context::read(path, MAX_JOURNAL)?)
            .map_err(|e| format!("journal_integrity: {e}"))?;
        journal.project(journal.events.len() as u64)?;
        for event in &journal.events {
            if event.kind == "invariant" && event.stage == Stage::Publish {
                let pin: context::Pin =
                    serde_json::from_value(event.output["receipt"]["report"].clone())
                        .map_err(|e| format!("journal_integrity: report pin: {e}"))?;
                pin.verify()
                    .map_err(|e| format!("journal_integrity: {e}"))?;
            }
            if event.kind == "invariant" && event.stage == Stage::Execute {
                let pin: context::Pin =
                    serde_json::from_value(event.output["receipt"]["launch_gates"].clone())
                        .map_err(|e| format!("journal_integrity: launch gate pin: {e}"))?;
                pin.verify()
                    .map_err(|e| format!("journal_integrity: {e}"))?;
            }
            if event.kind == "invariant" && event.stage == Stage::Verify {
                if let Some(value) = event.output["receipt"]["mutation_lineage"].get("refresh") {
                    let pin: context::Pin = serde_json::from_value(value.clone())
                        .map_err(|e| format!("journal_integrity: mutation lineage: {e}"))?;
                    pin.verify()
                        .map_err(|e| format!("journal_integrity: mutation lineage: {e}"))?;
                }
                for key in ["terminal_receipt", "backend_terminal_receipt"] {
                    let pin: context::Pin =
                        serde_json::from_value(event.output["receipt"][key].clone())
                            .map_err(|e| format!("journal_integrity: receipt pin: {e}"))?;
                    pin.verify()
                        .map_err(|e| format!("journal_integrity: {e}"))?;
                }
                if let Some(pins) = event.output["receipt"]["child_launch_gates"].as_array() {
                    for value in pins {
                        let pin: context::Pin = serde_json::from_value(value.clone())
                            .map_err(|e| format!("journal_integrity: child gate pin: {e}"))?;
                        pin.verify()
                            .map_err(|e| format!("journal_integrity: child gate receipt: {e}"))?;
                    }
                }
                for criterion in event.output["receipt"]["criteria"]
                    .as_array()
                    .ok_or("journal_integrity: criterion receipts missing")?
                {
                    let pin: context::Pin = serde_json::from_value(criterion["evidence"].clone())
                        .map_err(|e| e.to_string())?;
                    pin.verify()
                        .map_err(|e| format!("journal_integrity: {e}"))?;
                }
            }
        }
        Ok(journal)
    }

    pub fn inspect(&self, through: u64) -> Result<Value, String> {
        let projection = self.project(through)?;
        let coverage: Vec<_> = ALL.iter().map(|stage| json!({"stage":stage,"required_invariant":stage.invariant(),"status":if projection.completed.contains(stage) {"receipt_validated"} else if projection.stage == *stage {"partial"} else {"not_reached"},"production_invariant":"unverified; foundation receipts do not attest host authority or complete runtime coverage"})).collect();
        let context = if projection.completed.contains(&Stage::Context) {
            self.context.as_ref()
        } else {
            None
        };
        let stage_metrics:Vec<_>=ALL.iter().map(|stage|{
            let events:Vec<_>=self.events.iter().take(through as usize).filter(|e|e.stage==*stage).collect();
            let first=events.first();let last=events.last();
            let monotonic=first.zip(last).and_then(|(a,b)|(a.clock_id==b.clock_id).then(||b.elapsed_ms.saturating_sub(a.elapsed_ms)));
            let wall=first.zip(last).and_then(|(a,b)|{let a=chrono::DateTime::parse_from_rfc3339(&a.observed_at).ok()?;let b=chrono::DateTime::parse_from_rfc3339(&b.observed_at).ok()?;Some(b.signed_duration_since(a).num_milliseconds().max(0))});
            json!({"stage":stage,"reached":!events.is_empty(),"validated_receipts":events.iter().filter(|e|e.kind=="invariant").count(),"observed_monotonic_ms":monotonic,"observed_wall_ms":wall,"effect_dispatch_attempts":events.iter().filter(|e|e.kind=="dispatch").count(),"effects_completed":events.iter().find(|e|e.kind=="invariant").and_then(|e|e.output["receipt"]["started_commands"].as_u64()),"token_counts":null,"resource_peaks":null,"coverage":"observed adapter events only; cross-process monotonic latency, tokens and resource peaks unknown"})
        }).collect();
        Ok(json!({
            "projection_sha256":store::hash(&projection)?, "projection":projection,
            "through":through, "head":self.events.last().map(|e|&e.event_hash),
            "events":self.events.iter().take(through as usize).collect::<Vec<_>>(),
            "context_receipt":context, "coverage":coverage,
            "reconciliation_required":!projection.terminal && !self.events.is_empty(),
            "stage_metrics":stage_metrics,
            "metrics":{
                "elapsed_ms":through.checked_sub(1).and_then(|i|self.events.get(i as usize)).map(|e|e.elapsed_ms),
                "elapsed_scope":"one invocation monotonic clock; not provider time",
                "raw_prompt_bytes":self.source.source.original_prompt.len(),
                "context_bytes":context.map(|r|r.packet.to_string().len()),
                "input_tokens":null,"output_tokens":null,"reasoning_tokens":null,
                "lifetime_conversation_tokens":null,"retained_context_tokens":null,
                "cpu_ms":null,"gpu_ms":null,"ram_peak_bytes":null,"corrective_turns":null,
                "unavailable_reason":"Host/provider counters and resource sampler not supplied; no inference or billing claim"
            },
            "execution_enabled":self.events.iter().any(|e|e.kind=="dispatch"),"approval":null,
            "coverage_scope":"cooperative foundation only; unsupplied host/provider activity unavailable"
        }))
    }
}

pub fn directory(cfg: &crate::config::Config, id: &str) -> Result<PathBuf, String> {
    store::id(id)?;
    let root = cfg.runs_dir.join("pipelines");
    // Check existing ancestors before creation, including Windows reparse points.
    let mut parent = root.as_path();
    while !parent.exists() {
        parent = parent.parent().ok_or("missing pipeline storage ancestor")?;
    }
    context::local(parent)?;
    let directory = root.join(id);
    let mut ancestor = directory.as_path();
    while !ancestor.exists() {
        ancestor = ancestor.parent().ok_or("missing storage ancestor")?;
    }
    context::local(ancestor)?;
    Ok(directory)
}

/// Resolve retained evidence without migrating it or creating a directory.
/// Ambiguous duplicate namespaces fail closed rather than hiding either ledger.
pub fn existing(cfg: &crate::config::Config, id: &str) -> Result<Option<PathBuf>, String> {
    let current = directory(cfg, id)?.join("journal.json");
    let legacy = cfg
        .runs_dir
        .join("jobs")
        .join(id)
        .join("pipeline/journal.json");
    let mut selected = None;
    for path in [current, legacy] {
        match std::fs::symlink_metadata(&path) {
            Ok(_) => {
                context::local(&path)?;
                if selected.is_some() {
                    return Err("job_id_conflict: journals exist in both pipeline namespaces; reconcile retained evidence explicitly".into());
                }
                selected = Some(path);
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.to_string()),
        }
    }
    Ok(selected)
}

/// Only a verified pipeline-only legacy parent may be excluded from job inventory.
/// Any backend artifact, unknown file, invalid ledger or link remains an error.
pub(crate) fn legacy_only(parent: &Path) -> Result<bool, String> {
    context::local(parent)?;
    let entries = std::fs::read_dir(parent)
        .map_err(|e| e.to_string())?
        .take(2)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    if entries.len() != 1 || entries[0].file_name() != "pipeline" {
        return Ok(false);
    }
    let directory = parent.join("pipeline");
    context::local(&directory)?;
    let id = parent
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or("invalid legacy pipeline ID")?;
    store::id(id)?;
    let mut evidence = 0;
    for (count, entry) in std::fs::read_dir(&directory)
        .map_err(|e| e.to_string())?
        .enumerate()
    {
        if count >= 130 {
            return Err("legacy pipeline inventory exceeds retention bound".into());
        }
        let entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path();
        context::local(&path)?;
        if !entry.file_type().map_err(|e| e.to_string())?.is_file() {
            return Ok(false);
        }
        let name = entry.file_name();
        let name = name.to_str().ok_or("invalid legacy pipeline filename")?;
        if name == "store.lock" {
            continue;
        }
        if name == "journal.json" {
            if Journal::load(&path)?.job_id != id {
                return Err("journal_integrity: legacy directory ID mismatch".into());
            }
        } else if id == "pipeline-rejections" {
            let raw = context::read(&path, MAX_JOURNAL)?;
            let receipt: Value = serde_json::from_slice(&raw).map_err(|e| e.to_string())?;
            let hash = name
                .strip_suffix(".v2.json")
                .or_else(|| name.strip_suffix(".json"))
                .ok_or("invalid legacy rejection filename")?;
            if hash.len() != 64
                || !hash.bytes().all(|b| b.is_ascii_hexdigit())
                || receipt["source_sha256"] != hash
                || !matches!(
                    receipt["schema_version"].as_str(),
                    Some("kritic.pipeline.rejection.v1" | "kritic.pipeline.rejection.v2")
                )
            {
                return Err("journal_integrity: invalid legacy rejection receipt".into());
            }
        } else {
            return Ok(false);
        }
        evidence += 1;
    }
    Ok(evidence > 0)
}
