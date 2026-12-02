//! Executable intake/context foundation. No mutation executor or alternate scheduler.
pub mod context;
pub mod execution;
pub mod intake;
pub mod journal;
pub mod mutation;
pub mod stages;
#[cfg(test)]
mod tests;

use crate::{config::Config, jobs::store, kev::Decider};
use intake::{Action, Submit};
use journal::Journal;
use serde_json::{Value, json};
use stages::Stage;
use std::{path::Path, time::Instant};

fn response(action: &str, id: Option<&str>, result: Result<Value, String>) -> Value {
    match result {
        Ok(data) => {
            json!({"api_version":intake::VERSION,"action":action,"job_id":id,"ok":true,"data":data})
        }
        Err(message) => {
            let code = if message.starts_with("unsupported_version") {
                "unsupported_version"
            } else if message.contains("job_id_conflict") {
                "job_id_conflict"
            } else if message.contains("journal_integrity") {
                "journal_integrity"
            } else if message.contains("not_found") {
                "not_found"
            } else {
                "invalid_request"
            };
            json!({"api_version":intake::VERSION,"action":action,"job_id":id,"ok":false,"error":{"code":code,"message":message,"execution_started":false,"retryable":false}})
        }
    }
}

/// Static validation performs no admission, context activation, or writes.
pub fn validate(bytes: &[u8]) -> Value {
    response(
        "validate",
        None,
        intake::decode(bytes).and_then(|r| match r.action {
            Action::Submit(_) => {
                Ok(json!({"valid":true,"execution_started":false,"admitted":false}))
            }
            _ => Err("validate requires action=submit".into()),
        }),
    )
}

/// Decode at the API boundary too: in-process callers cannot skip byte/version checks.
pub async fn run<D: Decider>(cfg: &Config, bytes: &[u8], decider: &D) -> Value {
    run_inner(cfg, bytes, decider, Ingress::AnyAction).await
}

/// CLI submission shares durable intake, including malformed JSON rejection.
/// A submission command cannot silently become an observation action.
pub async fn submit<D: Decider>(cfg: &Config, bytes: &[u8], decider: &D) -> Value {
    run_inner(cfg, bytes, decider, Ingress::SubmitOnly).await
}

fn reject(cfg: &Config, bytes: &[u8], message: String) -> Value {
    let mut packet = response("intake", None, Err(message.clone()));
    packet["error"]["diagnostic"] = intake::diagnostic(&message);
    match rejection(cfg, bytes, &message) {
        Ok(path) => packet["error"]["retained_rejection"] = json!(path),
        Err(error) => packet["error"]["trace_storage_error"] = json!(error),
    }
    packet
}

enum Ingress {
    AnyAction,
    SubmitOnly,
}

async fn run_inner<D: Decider>(cfg: &Config, bytes: &[u8], decider: &D, ingress: Ingress) -> Value {
    let request = match intake::decode(bytes) {
        Ok(r) => r,
        Err(e) => return reject(cfg, bytes, e),
    };
    if matches!(ingress, Ingress::SubmitOnly) && !matches!(&request.action, Action::Submit(_)) {
        return reject(
            cfg,
            bytes,
            "invalid_request: submit requires action=submit".into(),
        );
    }
    let (action, id) = match &request.action {
        Action::Submit(s) => ("submit", s.job_id.as_str()),
        Action::Status { job_id } => ("status", job_id.as_str()),
        Action::Result { job_id } => ("result", job_id.as_str()),
        Action::Inspect { job_id } => ("inspect", job_id.as_str()),
        Action::Project { job_id, .. } => ("project", job_id.as_str()),
        Action::Advance { job_id, .. } => ("advance", job_id.as_str()),
        Action::Cancel { job_id } => ("cancel", job_id.as_str()),
    };
    let result = match &request.action {
        Action::Submit(submit) => submit_inner(cfg, bytes, submit, decider).await,
        Action::Advance { job_id, wait_ms } => advance(cfg, job_id, *wait_ms, false).await,
        Action::Cancel { job_id } => advance(cfg, job_id, 0, true).await,
        _ => observe(cfg, &request.action),
    };
    response(action, Some(id), result)
}

fn rejection(cfg: &Config, bytes: &[u8], message: &str) -> Result<std::path::PathBuf, String> {
    let hash = context::digest(bytes);
    let root = journal::directory(cfg, "pipeline-rejections")?;
    let _lock = store::lock(&root)?;
    // Preserve historical v1 receipts, but never reuse their untrusted Display
    // text as the sanitized diagnostic evidence for a new submission.
    let path = root.join(format!("{hash}.v2.json"));
    if path.exists() {
        return Ok(path);
    }
    let count = std::fs::read_dir(&root)
        .map_err(|e| e.to_string())?
        .take(130)
        .count();
    if count >= 129 {
        return Err("rejection retention cap128 reached; preserve prior evidence and admit more storage explicitly".into());
    }
    store::atomic_json(
        &path,
        &json!({
            "schema_version":"kritic.pipeline.rejection.v2", "source_sha256":hash,
            "raw_bytes":bytes.len(), "observed_at":chrono::Utc::now().to_rfc3339(),
            "stage":"intake", "invariant":"INTAKE-01", "outcome":"rejected",
            "diagnostic":intake::diagnostic(message), "execution_started":false, "downstream_stages":"not_reached",
            "content_retention":"hash only; rejected source bytes not echoed or retained"
        }),
    )?;
    Ok(path)
}

fn observe(cfg: &Config, action: &Action) -> Result<Value, String> {
    let id = match action {
        Action::Status { job_id }
        | Action::Result { job_id }
        | Action::Inspect { job_id }
        | Action::Project { job_id, .. } => job_id,
        _ => return Err("invalid observation".into()),
    };
    let path = journal::existing(cfg, id)?.ok_or_else(|| format!("not_found: pipeline {id}"))?;
    // Atomic publication permits coherent lock-free readers. Reading never
    // creates directories, acquires context, or calls the backend executor.
    let journal = Journal::load(&path)?;
    if journal.job_id != *id {
        return Err("journal_integrity: directory ID mismatch".into());
    }
    let through = match action {
        Action::Project { through, .. } => *through,
        _ => journal.events.len() as u64,
    };
    journal.inspect(through)
}

enum RecordKind {
    Enter,
    Check,
    Exit,
    Failure,
}

fn record(
    journal: &mut Journal,
    path: &Path,
    stage: Stage,
    kind: RecordKind,
    value: Value,
    clock: &str,
    start: Instant,
) -> Result<(), String> {
    let (kind, outcome) = match kind {
        RecordKind::Enter => ("stage_enter", "pending"),
        RecordKind::Check => ("invariant", "pass"),
        RecordKind::Exit => ("stage_exit", "completed"),
        RecordKind::Failure => ("failure", "fail"),
    };
    journal.append(stage, kind, outcome, value, clock, start)?;
    journal.save(path)
}

fn enter(
    journal: &mut Journal,
    path: &Path,
    stage: Stage,
    clock: &str,
    start: Instant,
) -> Result<(), String> {
    record(
        journal,
        path,
        stage,
        RecordKind::Enter,
        json!({}),
        clock,
        start,
    )
}

fn complete(
    journal: &mut Journal,
    path: &Path,
    stage: Stage,
    receipt: Value,
    clock: &str,
    start: Instant,
) -> Result<(), String> {
    let hash = store::hash(&receipt)?;
    if let Some(previous) = journal
        .events
        .iter()
        .rev()
        .find(|e| e.stage == stage && e.kind == "invariant")
    {
        if previous.output["receipt_sha256"] != hash {
            return Err("reconciliation_required: interrupted stage receipt differs; preserve retained evidence".into());
        }
    } else {
        record(
            journal,
            path,
            stage,
            RecordKind::Check,
            json!({"receipt_sha256":hash,"receipt":receipt,"claim_scope":"configured cooperative adapters and exact evidence; native enforcement unverified"}),
            clock,
            start,
        )?;
    }
    record(
        journal,
        path,
        stage,
        RecordKind::Exit,
        json!({"receipt_sha256":hash}),
        clock,
        start,
    )
}

async fn submit_inner<D: Decider>(
    cfg: &Config,
    raw: &[u8],
    source: &Submit,
    decider: &D,
) -> Result<Value, String> {
    let directory = journal::directory(cfg, &source.job_id)?;
    // Historical submissions are observations too: no legacy lock or writes.
    let retained = journal::existing(cfg, &source.job_id)?;
    let _lock = if retained.is_none() {
        Some(store::lock(&directory)?)
    } else {
        None
    };
    let path = directory.join("journal.json");
    let fingerprint = store::hash(source)?;
    if let Some(retained) = journal::existing(cfg, &source.job_id)? {
        let journal = Journal::load(&retained)?;
        if journal.request_sha256 != fingerprint {
            return Err(
                "job_id_conflict: immutable pipeline source envelope differs; inspect original ID"
                    .into(),
            );
        }
        let mut packet = journal.inspect(journal.events.len() as u64)?;
        packet["reused"] = json!(true);
        packet["reuse_scope"] = json!(
            "historical immutable observation; dependencies are not revalidated and no stage is resumed"
        );
        return Ok(packet);
    }
    let start = Instant::now();
    let clock = format!(
        "process-{}-{}",
        std::process::id(),
        chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
    );
    let mut journal = Journal::new(source.clone(), fingerprint);
    enter(&mut journal, &path, Stage::Intake, &clock, start)?;
    complete(
        &mut journal,
        &path,
        Stage::Intake,
        json!({"source_envelope_sha256":store::hash(source)?,"original_prompt_sha256":context::digest(source.source.original_prompt.as_bytes()),"raw_request_sha256":context::digest(raw),"raw_request_bytes":raw.len(),"source_mapping":"original_prompt preserved separately from proposed interpretation","ingress_time_coverage":"observed API invocation only; upstream host ingress unavailable"}),
        &clock,
        start,
    )?;
    let result = progress(cfg, source, &mut journal, &path, decider, &clock, start).await;
    if let Err(message) = result {
        let projection = journal.project(journal.events.len() as u64)?;
        let stage = projection.stage;
        record(
            &mut journal,
            &path,
            stage,
            RecordKind::Failure,
            json!({"message":message,"execution_started":projection.execution_started}),
            &clock,
            start,
        )?;
    }
    if journal.project(journal.events.len() as u64)?.terminal {
        ensure_capture(cfg, &journal, &path).await?;
    }
    let mut packet = journal.inspect(journal.events.len() as u64)?;
    packet["reused"] = json!(false);
    packet["retained_journal"] = json!(path);
    Ok(packet)
}

async fn progress<D: Decider>(
    cfg: &Config,
    source: &Submit,
    journal: &mut Journal,
    path: &Path,
    decider: &D,
    clock: &str,
    start: Instant,
) -> Result<(), String> {
    enter(journal, path, Stage::Admit, clock, start)?;
    let (policy, policy_pin) = context::policy(cfg, source)?;
    crate::companions::require(&cfg.home).await?;
    complete(
        journal,
        path,
        Stage::Admit,
        json!({"policy":policy_pin,"context_root":policy.root,"compartments":policy.compartments,"admitted_capability":"bounded existing ACS activation and its lock metadata only","host_identity":"unverified","host_permissions_updates_resources":"external cooperative boundary, not attested by this receipt","effectful_authority":false}),
        clock,
        start,
    )?;

    enter(journal, path, Stage::Context, clock, start)?;
    let receipt = context::reconstruct(source, &policy, policy_pin, decider).await?;
    journal.context = Some(receipt);
    let memory = if policy.execution.is_some() {
        Some(execution::activate(&policy)?)
    } else {
        None
    };
    complete(
        journal,
        path,
        Stage::Context,
        json!({"context_sha256":journal.context.as_ref().map(|r|&r.sha256),"reconstructed":true,"memory":memory,"selected_by":"explicit operator compartments","inactive_compartments":"excluded from frontier packet; whole corpus used for conservative freshness only","native_provider_context_control":"not qualified"}),
        clock,
        start,
    )?;

    enter(journal, path, Stage::Normalize, clock, start)?;
    complete(
        journal,
        path,
        Stage::Normalize,
        json!({"proposed_interpretation":source.interpretation,"original_source_sha256":journal.source_sha256,"context_sha256":journal.context.as_ref().map(|r|&r.sha256),"interpretation_authority":"caller proposal, subordinate to retained original source","ambiguity":"No model framing or semantic equivalence certification in foundation"}),
        clock,
        start,
    )?;

    enter(journal, path, Stage::Plan, clock, start)?;
    let Some(memory) = memory else {
        complete(
            journal,
            path,
            Stage::Plan,
            json!({"kind":"non_executable_plan_requirements","goal":source.interpretation.goal}),
            clock,
            start,
        )?;
        enter(journal, path, Stage::AuthorizePlan, clock, start)?;
        return Err("capability_unavailable: configure pinned execution plan, mandatory memory and required gate adapters".into());
    };
    let intent = execution::prepare(cfg, source, &policy, journal, memory)?;
    complete(
        journal,
        path,
        Stage::Plan,
        json!({"kind":"pinned_exact_operations","plan":policy.execution.as_ref().map(|e|&e.plan),"backend_plan_sha256":store::hash(&intent.job)?,"context_sha256":intent.context_sha256,"memory_sha256":intent.memory["memory_sha256"],"builder_review":intent.builder_review.as_ref().map(|receipt| &receipt.report)}),
        clock,
        start,
    )?;
    enter(journal, path, Stage::AuthorizePlan, clock, start)?;
    execution::recheck(&intent)?;
    execution::persist(cfg, &intent)?;
    complete(
        journal,
        path,
        Stage::AuthorizePlan,
        json!({"intent_sha256":store::hash(&intent)?,"backend_job_id":intent.job["job_id"],"gate_recheck":"required at actual backend launch","durable_before_submit":true}),
        clock,
        start,
    )?;
    enter(journal, path, Stage::Execute, clock, start)?;
    journal.append(Stage::Execute,"dispatch","pending",json!({"intent_sha256":store::hash(&intent)?,"backend_job_id":intent.job["job_id"],"attempts":1}),clock,start)?;
    journal.save(path)?;
    // This is the only Submit site. Any returned error is uncertain: preserve
    // the active stage and recover by Status/Wait on the admitted ID only.
    let packet = crate::jobs::run(
        cfg,
        crate::jobs::Request::Submit {
            plan: execution::job(&intent)?,
        },
    )
    .await;
    match packet {
        Ok(_) => {
            finish(
                cfg,
                journal,
                path,
                &intent,
                policy.execution.as_ref().map_or(0, |e| e.initial_wait_ms),
                clock,
                start,
            )
            .await
        }
        Err(error) => {
            journal.append(
                Stage::Execute,
                "transport_uncertain",
                "unknown",
                json!({"error":error,"next":"advance same pipeline ID; never resubmit"}),
                clock,
                start,
            )?;
            journal.save(path)
        }
    }
}

async fn ensure_capture(cfg: &Config, journal: &Journal, path: &Path) -> Result<Value, String> {
    let target = path.with_file_name("memory-capture.json");
    if target.exists() {
        let value: Value = serde_json::from_slice(&context::read(&target, 1024 * 1024)?)
            .map_err(|e| e.to_string())?;
        if value["captured"] == true
            || value["reason"] == "project outcome capture not enabled in exact execution policy"
        {
            return Ok(value);
        }
    }
    let projection = journal.project(journal.events.len() as u64)?;
    let (outcome, mut evidence) = if projection.goal_verified {
        let verified = journal
            .events
            .iter()
            .rev()
            .find(|e| e.stage == Stage::Verify && e.kind == "invariant")
            .ok_or("verification receipt missing for outcome capture")?;
        ("goal_verified", verified.output["receipt"].clone())
    } else {
        let error = projection
            .error
            .as_deref()
            .unwrap_or("outcome not finalized");
        let outcome = if error.contains("outcome_unknown") || error.contains("integrity") {
            "unknown"
        } else if error.contains("criterion_unmet") {
            "criterion_failed"
        } else {
            "process_failed"
        };
        (
            outcome,
            json!({"failure":error,"head":journal.events.last().map(|e|&e.event_hash)}),
        )
    };
    let capture = async {
        let intent = execution::load(cfg, journal)?;
        if let Some(terminal_receipt) = journal
            .events
            .last()
            .filter(|event| event.kind == "failure")
            .and_then(|event| event.output.get("failed_mutation_receipt"))
        {
            let pin: context::Pin =
                serde_json::from_value(terminal_receipt.clone()).map_err(|e| e.to_string())?;
            pin.verify()?;
            evidence["terminal_receipt"] = terminal_receipt.clone();
            if let Err(error) = mutation::refresh(cfg, journal, &intent).await {
                let pending = json!({"captured":false,"pending":true,"error":error,"intent_sha256":store::hash(&intent)?,"terminal_receipt":terminal_receipt,"retained_outcome":evidence,"next":"advance same ID after resolving refresh; never replay mutation"});
                store::atomic_json(&path.with_file_name("mutation-pending.json"), &pending)?;
                return Ok(pending);
            }
        }
        if intent.capture_outcomes {
            execution::authority(&intent, "capture_outcome").await?;
        }
        execution::capture(cfg, journal, outcome, &evidence)
    }
    .await;
    let value = match capture {
        Ok(v) => v,
        Err(e) => json!({"captured":false,"error":e,"outcome":outcome,"retained_outcome":evidence}),
    };
    store::atomic_json(&target, &value)?;
    Ok(value)
}

async fn finish(
    cfg: &Config,
    journal: &mut Journal,
    path: &Path,
    intent: &execution::Intent,
    wait_ms: u64,
    clock: &str,
    start: Instant,
) -> Result<(), String> {
    let packet = execution::status(cfg, intent, wait_ms).await.map_err(|e| {
        format!("outcome_unknown: backend status unavailable: {e}; never replay Submit")
    })?;
    if packet["terminal"] != true {
        return Ok(());
    }
    if packet["status"] != "succeeded" {
        let message = format!(
            "backend_not_succeeded: {}; {}; never replay",
            packet["status"], packet["error"]
        );
        if let Some(receipt) = execution::failed_mutation_terminal(cfg, intent, &packet)? {
            let stage = journal.project(journal.events.len() as u64)?.stage;
            return record(
                journal,
                path,
                stage,
                RecordKind::Failure,
                json!({"message":message,"execution_started":true,"failed_mutation_receipt":receipt}),
                clock,
                start,
            );
        }
        return Err(message);
    }
    // New verification/publication effects retain controlling freshness and live
    // authority. Cancellation and failed-outcome observation do not require it.
    execution::controls(intent).map_err(|e| {
        format!("outcome_unknown: controlling evidence changed after terminal command: {e}")
    })?;
    let projection = journal.project(journal.events.len() as u64)?;
    if !projection.completed.contains(&Stage::Execute) {
        let terminal_receipt = execution::terminal(cfg, intent, &packet)?;
        complete(
            journal,
            path,
            Stage::Execute,
            json!({"backend_job_id":packet["job_id"],"status":packet["status"],"terminal_receipt":terminal_receipt,"launch_gates":execution::launch_receipt(cfg,intent)?,"intent_sha256":store::hash(intent)?,"started_commands":packet["started_commands"]}),
            clock,
            start,
        )?;
    }
    let projection = journal.project(journal.events.len() as u64)?;
    if !projection.completed.contains(&Stage::Verify) {
        if !projection.active {
            enter(journal, path, Stage::Verify, clock, start)?;
        }
        if let Err(error) = mutation::refresh(cfg, journal, intent).await {
            let pending = json!({"captured":false,"pending":true,"error":error,"intent_sha256":store::hash(intent)?,"terminal_receipt":execution::terminal(cfg,intent,&packet)?,"next":"advance same ID after resolving refresh; never replay mutation"});
            store::atomic_json(&path.with_file_name("mutation-pending.json"), &pending)?;
            store::atomic_json(&path.with_file_name("memory-capture.json"), &pending)?;
            return Ok(());
        }
        execution::compatible_memory(cfg, journal, intent)?;
        let verified = execution::verify(cfg, intent, &packet)?;
        complete(journal, path, Stage::Verify, verified, clock, start)?;
    }
    if intent.mutation.is_some() {
        mutation::lineage(cfg, intent)?;
    }
    execution::compatible_memory(cfg, journal, intent)?;
    let projection = journal.project(journal.events.len() as u64)?;
    if !projection.completed.contains(&Stage::Publish) {
        if !projection.active {
            enter(journal, path, Stage::Publish, clock, start)?;
        }
        execution::authority(intent, "publish_local_report").await?;
        let verified = journal
            .events
            .iter()
            .rev()
            .find(|e| e.stage == Stage::Verify && e.kind == "invariant")
            .ok_or("verified receipt missing")?
            .output["receipt"]
            .clone();
        let memory_capture = ensure_capture(cfg, journal, path).await?;
        if intent.capture_outcomes && memory_capture["captured"] != true {
            if intent.mutation.is_some() {
                return Ok(());
            }
            return Err(format!("memory_capture_incomplete: {memory_capture}"));
        }
        let report = path.with_file_name("report.json");
        let value = json!({"schema_version":"kritic.pipeline.report.v1","pipeline_id":journal.job_id,"request_sha256":journal.request_sha256,"intent_sha256":store::hash(intent)?,"verification":verified,"memory_capture":memory_capture,"publication":"local atomic report only; external publication requires separate authority"});
        if report.exists() {
            let old: Value = serde_json::from_slice(&context::read(&report, 1024 * 1024)?)
                .map_err(|e| e.to_string())?;
            if old != value {
                return Err("publication_conflict: immutable local report differs".into());
            }
        } else {
            store::atomic_json(&report, &value)?;
        }
        let pin = context::Pin {
            sha256: context::digest(&context::read(&report, 1024 * 1024)?),
            path: report,
        };
        complete(
            journal,
            path,
            Stage::Publish,
            json!({"published":true,"report":pin,"memory_capture":memory_capture,"publication_scope":"local"}),
            clock,
            start,
        )?;
    }
    Ok(())
}

async fn advance(cfg: &Config, id: &str, wait_ms: u64, cancel: bool) -> Result<Value, String> {
    let path = journal::existing(cfg, id)?.ok_or("not_found: pipeline")?;
    let directory = journal::directory(cfg, id)?;
    if path != directory.join("journal.json") {
        return Err("legacy pipeline is read-only".into());
    }
    let _lock = store::lock(&directory)?;
    let mut journal = Journal::load(&path)?;
    let projection = journal.project(journal.events.len() as u64)?;
    if projection.terminal {
        ensure_capture(cfg, &journal, &path).await?;
        return journal.inspect(journal.events.len() as u64);
    }
    if !matches!(
        projection.stage,
        Stage::Execute | Stage::Verify | Stage::Publish
    ) || !projection.execution_started
    {
        return Err("reconciliation_required: no admitted execution dispatch; never resume earlier stages automatically".into());
    }
    let intent = execution::load(cfg, &journal)?;
    let clock = format!(
        "reconcile-{}-{}",
        std::process::id(),
        chrono::Utc::now().timestamp_millis()
    );
    let start = Instant::now();
    if cancel {
        execution::backend_binding(cfg, &intent)?;
        let authority = execution::authority(&intent, "cancel").await?;
        crate::jobs::run(
            cfg,
            crate::jobs::Request::Cancel {
                job_id: intent.job["job_id"]
                    .as_str()
                    .ok_or("backend ID missing")?
                    .into(),
            },
        )
        .await?;
        store::atomic_json(&path.with_file_name("cancel-authority.json"), &authority)?;
    }
    if let Err(error) = finish(cfg, &mut journal, &path, &intent, wait_ms, &clock, start).await {
        let projection = journal.project(journal.events.len() as u64)?;
        if !projection.active {
            return Err(format!("reconciliation_required: {error}"));
        }
        record(
            &mut journal,
            &path,
            projection.stage,
            RecordKind::Failure,
            json!({"message":error,"execution_started":true}),
            &clock,
            start,
        )?;
    }
    if journal.project(journal.events.len() as u64)?.terminal {
        ensure_capture(cfg, &journal, &path).await?;
    }
    journal.inspect(journal.events.len() as u64)
}
