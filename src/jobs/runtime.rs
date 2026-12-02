use super::{Claim, Plan, State, directory, prepare, root, store};
use crate::config::Config;
use serde_json::{Value, json};
use std::fs::File;
use std::io::Write;
use std::path::Path;

fn terminal(status: &str) -> bool {
    matches!(
        status,
        "succeeded" | "failed" | "cancelled" | "outcome_unknown"
    )
}

fn terminal_receipt(dir: &Path) -> Result<Option<State>, String> {
    if !dir.join("receipt.json").exists() {
        return Ok(None);
    }
    let receipt: Value = store::read(&dir.join("receipt.json"))?;
    let plan: Plan = store::read(&dir.join("plan.json"))?;
    let admission: Value = store::read(&dir.join("admission.json"))?;
    if store::hash(&plan)? != admission["fingerprint"]
        || receipt["plan_fingerprint"] != admission["fingerprint"]
        || receipt["job_id"] != plan.job_id
    {
        return Err("terminal receipt does not match admitted plan; do not replay".into());
    }
    let commands = receipt["commands"]
        .as_array()
        .ok_or("terminal receipt has no command outcomes")?;
    if commands.len() != plan.batch.commands.len()
        || commands.iter().zip(&plan.batch.commands).any(|(r, c)| {
            r["id"] != c.id
                || !matches!(
                    r["status"].as_str(),
                    Some("succeeded" | "failed" | "skipped")
                )
        })
    {
        return Err("terminal receipt has missing/mismatched command outcomes".into());
    }
    let successful = receipt["orchestration_error"].is_null()
        && receipt["complete"] == true
        && commands.iter().all(|c| {
            c["status"] == "succeeded"
                && c["exit_code"] == 0
                && c["capture_complete"] == true
                && c["error"].is_null()
        });
    let status = receipt["job_status"]
        .as_str()
        .ok_or("terminal receipt missing job status")?;
    if !matches!(
        status,
        "succeeded" | "failed" | "cancelled" | "outcome_unknown"
    ) || (status == "succeeded") != successful
        || receipt["success"] != successful
    {
        return Err("terminal receipt status is inconsistent with command evidence".into());
    }
    Ok(Some(State {
        status: status.into(),
        error: None,
    }))
}

fn has_launch_claims(dir: &Path) -> Result<bool, String> {
    let path = dir.join("batch/launches.json");
    if !path.exists() {
        return Ok(false);
    }
    let claims: Value = store::read(&path)?;
    Ok(!claims.as_array().ok_or("invalid launch claims")?.is_empty())
}
fn unknown_after_evidence_failure(error: String) -> State {
    State {
        status: "outcome_unknown".into(),
        error: Some(format!(
            "{error}; launched operation lacks complete terminal evidence; inspect effects; never replay"
        )),
    }
}

fn startup_window_open(admission: &Value) -> bool {
    chrono::Utc::now()
        .timestamp()
        .saturating_sub(admission["created_at"].as_i64().unwrap_or(0))
        < 60
}

fn observed_state(dir: &Path) -> Result<State, String> {
    let mut state: State = store::read(&dir.join("state.json"))?;
    if terminal(&state.status) {
        if let Some(receipt) = terminal_receipt(dir)? {
            return Ok(receipt);
        }
        if state.status != "outcome_unknown" && has_launch_claims(dir)? {
            return Ok(unknown_after_evidence_failure(state.error.unwrap_or_else(
                || "terminal mirror without durable receipt".into(),
            )));
        }
        return Ok(state);
    }
    // An unclaimed job can still be starting. Its observer must not take the
    // lease that the worker needs to publish its claim.
    if state.status == "queued" && !dir.join("claim.json").exists() {
        let admission: Value = store::read(&dir.join("admission.json"))?;
        if startup_window_open(&admission) {
            return Ok(state);
        }
    }
    let lease = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join("worker.lock"))
        .map_err(|e| e.to_string())?;
    match lease.try_lock() {
        Ok(()) => {
            // Re-read after obtaining the lease: completion may have raced the read.
            state = store::read(&dir.join("state.json"))?;
            if let Some(receipt) = terminal_receipt(dir)? {
                return Ok(receipt);
            }
            let created: Value = store::read(&dir.join("admission.json"))?;
            let startup = startup_window_open(&created);
            if !terminal(&state.status)
                && !(state.status == "queued" && !dir.join("claim.json").exists() && startup)
            {
                state.status = "outcome_unknown".into();
                state.error=Some("worker stopped without a terminal receipt; inspect checkpoints and external effects; never resubmit or replay this operation automatically".into());
            }
        }
        Err(std::fs::TryLockError::WouldBlock) => {}
        Err(error) => return Err(error.to_string()),
    }
    Ok(state)
}

pub(super) fn submit(cfg: &Config, plan: &mut Plan) -> Result<Value, String> {
    let profile = prepare(cfg, plan)?;
    let root = root(cfg);
    let _guard = store::lock(&root)?;
    let dir = directory(cfg, &plan.job_id)?;
    let fingerprint = store::hash(plan)?;
    if dir.exists() {
        let previous: Value = store::read(&dir.join("admission.json"))?;
        if previous["fingerprint"] != fingerprint {
            return Err(
                "job ID already exists with a different plan; no commands were replayed".into(),
            );
        }
        return snapshot(cfg, &plan.job_id, None);
    }
    let mut active = 0;
    for (count, entry) in std::fs::read_dir(&root)
        .map_err(|e| e.to_string())?
        .enumerate()
    {
        if count >= 2048 {
            return Err("job store inventory limit reached; explicitly archive reviewed completed jobs before admitting more".into());
        }
        let entry = entry.map_err(|e| e.to_string())?;
        if entry.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        if entry.file_type().map_err(|e| e.to_string())?.is_dir() {
            if crate::pipeline::journal::legacy_only(&entry.path())? {
                continue;
            }
            let state = observed_state(&entry.path())?;
            if !terminal(&state.status) || state.status == "outcome_unknown" {
                active += 1;
            }
        }
    }
    if active >= profile.max_active_jobs {
        return Err("active/unknown job limit reached; wait for completion or reconcile retained evidence; no work started".into());
    }
    // Publish admission only after all pre-execution evidence is durable. Failed
    // staging remains explicit evidence and cannot poison other job inventory.
    let staging = root.join(format!(".admit-{}", plan.job_id));
    std::fs::create_dir(&staging).map_err(|e| {
        format!(
            "admission staging: {e}; no worker started; inspect {}",
            staging.display()
        )
    })?;
    store::atomic_json(&staging.join("plan.json"), plan)?;
    store::atomic_json(
        &staging.join("admission.json"),
        &json!({"fingerprint":fingerprint,"created_at":chrono::Utc::now().timestamp(),"attempts":1}),
    )?;
    store::atomic_json(
        &staging.join("state.json"),
        &State {
            status: "queued".into(),
            error: None,
        },
    )?;
    std::fs::rename(&staging, &dir)
        .map_err(|e| format!("publish admission: {e}; no worker started"))?;
    if let Err(error) = super::launch::worker(cfg, &plan.job_id) {
        store::atomic_json(
            &dir.join("state.json"),
            &State {
                status: "failed".into(),
                error: Some(format!("worker spawn failed: {error}; no command started")),
            },
        )?;
    }
    snapshot(cfg, &plan.job_id, None)
}

pub(super) fn snapshot(cfg: &Config, job_id: &str, after: Option<&str>) -> Result<Value, String> {
    let dir = directory(cfg, job_id)?;
    let state = observed_state(&dir)?;
    let batch_dir = dir.join("batch");
    let mut checkpoint = None;
    // At most 16 commands; inspect bounded known checkpoint names, not arbitrary directories.
    for n in (1..=16).rev() {
        let path = batch_dir.join(format!("checkpoint-{n}.json"));
        if path.exists() {
            checkpoint = Some(path);
            break;
        }
    }
    let receipt: Option<Value> = if dir.join("receipt.json").exists() {
        Some(store::read(&dir.join("receipt.json"))?)
    } else {
        None
    };
    let items: Value = match &receipt {
        Some(r) => r["commands"].clone(),
        None => match &checkpoint {
            Some(p) => store::read(p)?,
            None => json!([]),
        },
    };
    let launches: Value = if batch_dir.join("launches.json").exists() {
        store::read(&batch_dir.join("launches.json"))?
    } else {
        json!([])
    };
    let plan: Plan = store::read(&dir.join("plan.json"))?;
    let mut known_spawned = 0;
    let mut unresolved = 0;
    let mut denied_before_spawn = 0;
    let claims = launches.as_array().ok_or("invalid launch claims")?;
    if claims.iter().any(|index| {
        index
            .as_u64()
            .is_none_or(|n| n >= plan.batch.commands.len() as u64)
    }) {
        return Err("invalid launch claim index".into());
    }
    for (index, command) in plan.batch.commands.iter().enumerate() {
        let item = items
            .as_array()
            .and_then(|v| v.iter().find(|i| i["id"] == command.id));
        let started = batch_dir.join(&command.id).join("process-started.json");
        if !claims.contains(&json!(index)) && item.is_none() && !started.exists() {
            if state.status == "outcome_unknown" {
                unresolved += 1;
            }
            continue;
        }

        let proof = if started.is_file() {
            let value: Value = store::read(&started)?;
            value["pid"].as_u64().is_some_and(|pid| pid > 0)
                && value["args"] == serde_json::json!(command.args)
                && value["cwd"] == serde_json::json!(command.cwd)
                && value["program"] == command.program
        } else {
            false
        };
        if proof
            || item
                .is_some_and(|i| i["process_started"] == true || i["exit_code"].as_i64().is_some())
        {
            known_spawned += 1;
        } else if let Some(item) = item {
            if item["process_started"] == false {
                if item["error"]
                    .as_str()
                    .is_some_and(|e| e.contains("command_gate_denied") || e.contains("during gate"))
                {
                    denied_before_spawn += 1;
                }
            } else {
                unresolved += 1;
            }
        } else {
            unresolved += 1;
        }
    }
    let cancel = dir.join("cancel.json").exists();
    let cursor = store::hash(
        &json!({"state":state,"items":items,"launches":launches,"known_spawned":known_spawned,"unresolved_spawns":unresolved,"denied_before_spawn":denied_before_spawn,"cancel_requested":cancel}),
    )?;
    let changed = after != Some(cursor.as_str());
    let commands = if changed { items } else { json!([]) };
    let progress = super::progress::snapshot(&dir);
    Ok(
        json!({"tool":"job_run","job_id":job_id,"status":state.status,"terminal":terminal(&state.status),
        "changed":changed,"cursor":cursor,"cancel_requested":cancel,"error":state.error,
        "commands":commands,"started_commands":known_spawned,"known_spawned_commands":known_spawned,"claimed_commands":launches.as_array().map_or(0,Vec::len),"denied_before_spawn_commands":denied_before_spawn,"unknown_spawn_commands":unresolved,"spawn_coverage":"OS process creation receipts and terminal outcomes only; missing claim outcome is unknown, never proof of zero effects","progress":progress,
        "changed_scope":"command outcomes, scheduling claims, process-start evidence and cancellation; inspect progress even when changed=false",
        "evidence_dir":dir,"receipt_path":if receipt.is_some(){Some(dir.join("receipt.json"))}else{None},
        "trace_path":dir.join("plan.json"),"automatic_retries":0,"goal_verified":false,
        "completion_scope":"command exits and capture only; verify declared task criteria against evidence","approval":null}),
    )
}

pub(super) async fn worker(cfg: &Config, job_id: &str) -> Result<(), String> {
    let dir = directory(cfg, job_id)?;
    let lease = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join("worker.lock"))
        .map_err(|e| e.to_string())?;
    lease
        .try_lock()
        .map_err(|e| format!("job already has a worker: {e}"))?;
    let mut plan: Plan = store::read(&dir.join("plan.json"))?;
    let admitted: Value = store::read(&dir.join("admission.json"))?;
    if store::hash(&plan)?
        != admitted["fingerprint"]
            .as_str()
            .ok_or("missing admission fingerprint")?
    {
        return Err("job plan changed after admission; refusing execution".into());
    }
    if !startup_window_open(&admitted) {
        return Err("job startup deadline elapsed; refusing late execution".into());
    }
    let mut claim = File::options()
        .write(true)
        .create_new(true)
        .open(dir.join("claim.json"))
        .map_err(|e| format!("job cannot be claimed again: {e}"))?;
    let pid = sysinfo::Pid::from_u32(std::process::id());
    let mut system = sysinfo::System::new();
    system.refresh_processes(sysinfo::ProcessesToUpdate::Some(&[pid]), true);
    let identity = Claim {
        pid: std::process::id(),
        start_time: system.process(pid).map_or(0, sysinfo::Process::start_time),
    };
    serde_json::to_writer(&mut claim, &identity).map_err(|e| e.to_string())?;
    claim.flush().map_err(|e| e.to_string())?;
    claim.sync_all().map_err(|e| e.to_string())?;
    // Monotonic phase knowledge survives loss of on-disk scheduling evidence.
    // Only failures before this boundary can assert no process was admitted.
    let mut may_have_launched = false;
    // Recheck enrollment without silently replacing the admitted program/cwd pins.
    let result = match prepare(cfg, &mut plan) {
        Ok(_) => {
            if store::hash(&plan)? != admitted["fingerprint"] {
                return Err("resolved program or cwd changed after admission".into());
            }
            store::atomic_json(
                &dir.join("state.json"),
                &State {
                    status: "running".into(),
                    error: None,
                },
            )?;
            let batch = serde_json::to_value(&plan.batch).map_err(|e| e.to_string())?;
            let execute = async {
                crate::pipeline::execution::launch_check(cfg, &plan).await?;
                may_have_launched = true;
                if plan.authorization.starts_with("pipeline:") {
                    return crate::clibatch::run_governed(
                        cfg,
                        batch,
                        dir.join("batch"),
                        dir.join("cancel.json"),
                        plan.supervision.as_ref(),
                        crate::pipeline::execution::command_gate(cfg, &plan)?,
                    )
                    .await;
                }
                match &plan.supervision {
                    Some(policy) => {
                        crate::clibatch::run_supervised(
                            cfg,
                            batch,
                            dir.join("batch"),
                            dir.join("cancel.json"),
                            policy,
                        )
                        .await
                    }
                    None => {
                        crate::clibatch::run_controlled(
                            cfg,
                            batch,
                            Some(dir.join("batch")),
                            Some(dir.join("cancel.json")),
                        )
                        .await
                    }
                }
            };
            super::progress::observe(&dir, &plan, execute).await
        }
        Err(error) => Err(error),
    };
    match result {
        Ok(mut receipt) => {
            let uncertain = receipt["complete"] != true
                || receipt["commands"].as_array().is_none_or(|items| {
                    items
                        .iter()
                        .any(|item| item.is_null() || item["outcome_unknown"] == true)
                });
            let status = if uncertain {
                "outcome_unknown"
            } else if receipt["success"] == true {
                "succeeded"
            } else if dir.join("cancel.json").exists() {
                "cancelled"
            } else {
                "failed"
            };
            // This is the authoritative terminal record. The small state mirror
            // may lag a crash; observers recover from this validated receipt.
            receipt["job_id"] = json!(job_id);
            receipt["plan_fingerprint"] = admitted["fingerprint"].clone();
            receipt["job_status"] = json!(status);
            store::atomic_json(&dir.join("receipt.json"), &receipt)?;
            store::atomic_json(
                &dir.join("state.json"),
                &State {
                    status: status.into(),
                    error: None,
                },
            )?;
        }
        Err(error) => {
            let state = if may_have_launched || has_launch_claims(&dir)? {
                unknown_after_evidence_failure(error)
            } else {
                State {
                    status: "failed".into(),
                    error: Some(error),
                }
            };
            store::atomic_json(&dir.join("state.json"), &state)?;
        }
    }
    drop(lease);
    Ok(())
}
