use super::{Claim, Plan, State, directory, prepare, root, store};
use crate::config::Config;
use serde_json::{Value, json};
use std::fs::File;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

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
    if !matches!(status, "succeeded" | "failed" | "cancelled")
        || (status == "succeeded") != successful
        || receipt["success"] != successful
    {
        return Err("terminal receipt status is inconsistent with command evidence".into());
    }
    Ok(Some(State {
        status: status.into(),
        error: None,
    }))
}

fn observed_state(dir: &Path) -> Result<State, String> {
    let mut state: State = store::read(&dir.join("state.json"))?;
    if terminal(&state.status) {
        if let Some(receipt) = terminal_receipt(dir)? {
            return Ok(receipt);
        }
        return Ok(state);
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
            let startup = chrono::Utc::now()
                .timestamp()
                .saturating_sub(created["created_at"].as_i64().unwrap_or(0))
                < 60;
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
    let mut command = Command::new(std::env::current_exe().map_err(|e| e.to_string())?);
    command
        .env("TOKIO_WORKER_THREADS", "1")
        .arg("job-worker")
        .arg("--job-id")
        .arg(&plan.job_id)
        .arg("--home")
        .arg(&cfg.home)
        .arg("--runs-dir")
        .arg(&cfg.runs_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000 | 0x0000_0008); // hidden, detached
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    if let Err(error) = command.spawn() {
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
    let cancel = dir.join("cancel.json").exists();
    let cursor = store::hash(
        &json!({"state":state,"items":items,"launches":launches,"cancel_requested":cancel}),
    )?;
    let changed = after != Some(cursor.as_str());
    let commands = if changed { items } else { json!([]) };
    Ok(
        json!({"tool":"job_run","job_id":job_id,"status":state.status,"terminal":terminal(&state.status),
        "changed":changed,"cursor":cursor,"cancel_requested":cancel,"error":state.error,
        "commands":commands,"started_commands":launches.as_array().map_or(0,Vec::len),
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
    if chrono::Utc::now()
        .timestamp()
        .saturating_sub(admitted["created_at"].as_i64().unwrap_or(0))
        >= 60
    {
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
            crate::clibatch::run_controlled(
                cfg,
                serde_json::to_value(&plan.batch).map_err(|e| e.to_string())?,
                Some(dir.join("batch")),
                Some(dir.join("cancel.json")),
            )
            .await
        }
        Err(error) => Err(error),
    };
    match result {
        Ok(mut receipt) => {
            let status = if receipt["success"] == true {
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
        Err(error) => store::atomic_json(
            &dir.join("state.json"),
            &State {
                status: "failed".into(),
                error: Some(error),
            },
        )?,
    }
    drop(lease);
    Ok(())
}
