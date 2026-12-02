//! Durable observations only: never starts, cancels, extends or retries execution.
//! Optional child sidecar: {"completed":4,"total":10,"unit":"cases","label":"phase"}.
//! Counts/labels are child-reported, not task-completion or ownership proof.
use super::{Plan, store};
use serde::de::DeserializeOwned;
mod units;
use units::{Estimate, Work};
#[cfg(test)]
mod tests;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    future::Future,
    io::Read,
    path::{Component, Path, PathBuf},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const TICK_S: u64 = 5;
const PRODUCER_STALE_MS: u64 = 30_000;
const HEARTBEAT_STALE_MS: u64 = 15_000;
const FUTURE_SLOP_MS: u64 = 5_000;

fn wall_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .min(u128::from(u64::MAX)) as u64
}
fn modified_ms(metadata: &fs::Metadata) -> Option<u64> {
    metadata
        .modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()
        .map(|time| time.as_millis().min(u128::from(u64::MAX)) as u64)
}

/// Inspect every component below the job root. No arbitrary paths or symlinks.
fn checked(dir: &Path, relative: &str) -> Result<Option<(PathBuf, fs::Metadata)>, String> {
    let root = fs::symlink_metadata(dir).map_err(|e| format!("progress root: {e}"))?;
    if root.file_type().is_symlink() || !root.is_dir() {
        return Err("progress root must be a real directory".into());
    }
    let mut path = dir.to_path_buf();
    let mut final_metadata = None;
    for component in Path::new(relative).components() {
        let Component::Normal(component) = component else {
            return Err("progress path is not job-relative".into());
        };
        path.push(component);
        match fs::symlink_metadata(&path) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                return Err("progress refuses symlink components".into());
            }
            Ok(metadata) => final_metadata = Some(metadata),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(format!("progress metadata: {error}")),
        }
    }
    let metadata = final_metadata.ok_or("empty progress path")?;
    if !metadata.is_file() {
        return Err("progress input is not a regular file".into());
    }
    Ok(Some((path, metadata)))
}
fn small<T: DeserializeOwned>(
    dir: &Path,
    relative: &str,
    limit: u64,
) -> Result<Option<(T, fs::Metadata)>, String> {
    let Some((path, metadata)) = checked(dir, relative)? else {
        return Ok(None);
    };
    if metadata.len() > limit {
        return Err("progress input exceeds byte budget".into());
    }
    let mut bytes = Vec::new();
    fs::File::open(path)
        .map_err(|e| format!("progress open: {e}"))?
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("progress read: {e}"))?;
    if bytes.len() as u64 > limit {
        return Err("progress input grew beyond byte budget".into());
    }
    let value = serde_json::from_slice(&bytes).map_err(|e| format!("progress JSON: {e}"))?;
    Ok(Some((value, metadata)))
}

#[derive(Default)]
struct Errors {
    total: u64,
    examples: Vec<String>,
}
impl Errors {
    fn add(&mut self, error: impl AsRef<str>) {
        self.total = self.total.saturating_add(1);
        let error: String = error.as_ref().chars().take(240).collect();
        if self.examples.len() < 8 && !self.examples.contains(&error) {
            self.examples.push(error);
        }
    }
}
struct Monitor {
    start: Instant,
    heartbeat: u64,
    changes: u64,
    last_activity_ms: Option<u64>,
    scheduled: BTreeSet<usize>,
    complete: BTreeMap<usize, String>,
    checkpoint: usize,
    output: BTreeMap<usize, (Option<u64>, Option<u64>)>,
    estimates: BTreeMap<usize, Estimate>,
    work_seen: BTreeMap<usize, Work>,
    errors: Errors,
}
impl Monitor {
    fn new() -> Self {
        Self {
            start: Instant::now(),
            heartbeat: 0,
            changes: 0,
            last_activity_ms: None,
            scheduled: BTreeSet::new(),
            complete: BTreeMap::new(),
            checkpoint: 0,
            output: BTreeMap::new(),
            estimates: BTreeMap::new(),
            work_seen: BTreeMap::new(),
            errors: Errors::default(),
        }
    }
    fn rows(&mut self, plan: &Plan, value: &Value) -> Result<(), String> {
        let rows = value
            .as_array()
            .ok_or("progress checkpoint is not an array")?;
        if rows.len() != plan.batch.commands.len() || rows.len() > 16 {
            return Err("progress checkpoint command count mismatch".into());
        }
        let mut parsed = BTreeMap::new();
        for (index, row) in rows.iter().enumerate() {
            if row.is_null() {
                continue;
            }
            let status = row["status"]
                .as_str()
                .ok_or("progress checkpoint missing status")?;
            if row["id"].as_str() != Some(plan.batch.commands[index].id.as_str())
                || !matches!(status, "succeeded" | "failed" | "skipped" | "dry_run")
            {
                return Err("progress checkpoint identity/status mismatch".into());
            }
            parsed.insert(index, status.into());
        }
        if self
            .complete
            .iter()
            .any(|(index, status)| parsed.get(index) != Some(status))
        {
            return Err("progress checkpoint regressed or changed".into());
        }
        if parsed != self.complete {
            self.changes = self.changes.saturating_add(1);
        }
        self.complete = parsed;
        Ok(())
    }
    fn evidence(&mut self, dir: &Path, plan: &Plan) {
        match small::<Vec<usize>>(dir, "batch/launches.json", 4096) {
            Ok(Some((indices, _))) => {
                let selected: BTreeSet<_> = indices.iter().copied().collect();
                if selected.len() != indices.len()
                    || selected.iter().any(|i| *i >= plan.batch.commands.len())
                    || !self.scheduled.is_subset(&selected)
                {
                    self.errors
                        .add("progress launch journal invalid or regressed");
                } else {
                    if selected != self.scheduled {
                        self.changes = self.changes.saturating_add(1);
                    }
                    self.scheduled = selected;
                }
            }
            Ok(None) => (),
            Err(error) => self.errors.add(error),
        }
        for count in (self.checkpoint + 1..=plan.batch.commands.len().min(16)).rev() {
            let relative = format!("batch/checkpoint-{count}.json");
            match checked(dir, &relative) {
                Ok(Some((path, metadata))) if metadata.len() <= 1_048_576 => {
                    // These checkpoint files are immutable once published by the executor.
                    match store::read::<Value>(&path).and_then(|value| {
                        if value
                            .as_array()
                            .map(|a| a.iter().filter(|v| !v.is_null()).count())
                            != Some(count)
                        {
                            return Err("progress checkpoint sequence mismatch".into());
                        }
                        self.rows(plan, &value)
                    }) {
                        Ok(()) => self.checkpoint = count,
                        Err(error) => self.errors.add(error),
                    }
                    break;
                }
                Ok(Some(_)) => {
                    self.errors.add("progress checkpoint exceeds byte budget");
                    break;
                }
                Ok(None) => (),
                Err(error) => {
                    self.errors.add(error);
                    break;
                }
            }
        }
    }
    fn publish(&mut self, dir: &Path, plan: &Plan, finished: bool) {
        self.heartbeat = self.heartbeat.saturating_add(1);
        self.evidence(dir, plan);
        let elapsed = self.start.elapsed().as_millis().min(u128::from(u64::MAX)) as u64;
        let now = wall_ms();
        let mut commands = Vec::new();
        let mut advancing = false;
        for (index, command) in plan.batch.commands.iter().take(16).enumerate() {
            if store::id(&command.id).is_err() {
                self.errors.add("progress rejected invalid command ID");
                continue;
            }
            let scheduled = self.scheduled.contains(&index);
            let complete = self.complete.get(&index);
            let active = scheduled && complete.is_none() && !finished;
            let mut output = [None, None];
            if scheduled {
                for (slot, name) in ["stdout.txt", "stderr.txt"].iter().enumerate() {
                    match checked(dir, &format!("batch/{}/{name}", command.id)) {
                        Ok(Some((_, metadata))) => output[slot] = Some(metadata.len()),
                        Ok(None) => (),
                        Err(error) => self.errors.add(error),
                    }
                }
                let sizes = (output[0], output[1]);
                let previous = self.output.get(&index).copied();
                if previous != Some(sizes) {
                    let before = previous
                        .map(|(a, b)| a.unwrap_or(0).saturating_add(b.unwrap_or(0)))
                        .unwrap_or(0);
                    if sizes.0.unwrap_or(0).saturating_add(sizes.1.unwrap_or(0)) > before {
                        self.last_activity_ms = Some(elapsed);
                    }
                    self.output.insert(index, sizes);
                    self.changes = self.changes.saturating_add(1);
                }
            }
            let mut progress = Value::Null;
            let mut eta = None;
            let mut reason = if active { "not_reported" } else { "not_active" };
            let mut producer_ms = None;
            if scheduled {
                let relative = format!("batch/{}/work-progress.json", command.id);
                match small::<Work>(dir, &relative, 4096) {
                    Ok(Some((work, metadata))) => {
                        producer_ms = modified_ms(&metadata);
                        if let Err(error) = work.validate() {
                            self.errors.add(error);
                            self.estimates.remove(&index);
                            if self.work_seen.remove(&index).is_some() {
                                self.changes = self.changes.saturating_add(1);
                            }
                            reason = "invalid_units";
                        } else {
                            if self.work_seen.get(&index) != Some(&work) {
                                self.work_seen.insert(index, work.clone());
                                self.changes = self.changes.saturating_add(1);
                            }
                            let (seconds, why) = self.estimates.entry(index).or_default().sample(
                                work.clone(),
                                elapsed,
                                now,
                                producer_ms,
                            );
                            if active {
                                eta = seconds;
                                reason = why;
                                advancing |= seconds.is_some();
                            }
                            progress = json!({"completed":work.completed,"total":work.total,
                                "unit":work.unit,"label":work.label,"source":"untrusted_child_report",
                                "goal_verified":false});
                        }
                    }
                    Ok(None) => {
                        self.estimates.remove(&index);
                        if self.work_seen.remove(&index).is_some() {
                            self.changes = self.changes.saturating_add(1);
                        }
                    }
                    Err(error) => {
                        self.errors.add(error);
                        self.estimates.remove(&index);
                        if self.work_seen.remove(&index).is_some() {
                            self.changes = self.changes.saturating_add(1);
                        }
                        reason = "invalid_progress";
                    }
                }
            }
            commands.push(json!({"id":command.id,"state":complete.map(String::as_str).unwrap_or(
                if active {"scheduled_or_running"} else if scheduled {"execution_ended_unconfirmed"} else {"pending"}),
                "stdout_bytes":output[0],"stderr_bytes":output[1],"work_progress":progress,
                "producer_updated_at_ms":producer_ms,"eta_seconds":eta,"eta_reason":reason,
                "eta_scope":"reported command units only; excludes cleanup and task criteria"}));
        }
        let max_runtime = plan
            .supervision
            .as_ref()
            .and_then(|policy| policy.max_runtime_s);
        let value = json!({"schema":1,"job_id":plan.job_id,"heartbeat_at_ms":now,
            "worker_pid":std::process::id(),"heartbeat_seq":self.heartbeat,"change_seq":self.changes,"elapsed_ms":elapsed,
            "execution_observed_finished":finished,"scheduled_commands":self.scheduled.len(),
            "checkpointed_commands":self.complete.len(),"commands":commands,
            "commands_omitted":plan.batch.commands.len().saturating_sub(16),
            "last_output_activity_elapsed_ms":self.last_activity_ms,
            "activity":"quiet output is not proof of a stall; heartbeat is not task progress",
            "declared_max_runtime_s":max_runtime,
            "remaining_max_runtime_ms":max_runtime.map(|s|s.saturating_mul(1000).saturating_sub(elapsed)),
            "eta_seconds":null,"eta_reason":"job work is heterogeneous or unreported",
            "next_check_in_ms":if advancing {30_000}else{60_000},
            "progress_errors":self.errors.examples,"progress_error_count":self.errors.total,
            "goal_verified":false});
        let write = (|| {
            let _ = checked(dir, "progress.json")?; // Missing final file is valid after its parent was checked.
            store::atomic_json(&dir.join("progress.json"), &value)
        })();
        if let Err(error) = write {
            self.errors.add(error);
        }
    }
}

/// Monitor only while the supplied execution future is alive. Monitor errors never
/// short-circuit or replay that future; its original error is preserved unchanged.
pub(super) async fn observe(
    dir: &Path,
    plan: &Plan,
    execution: impl Future<Output = Result<Value, String>>,
) -> Result<Value, String> {
    let mut monitor = Monitor::new();
    monitor.publish(dir, plan, false);
    tokio::pin!(execution);
    let mut ticks = tokio::time::interval_at(
        tokio::time::Instant::now() + Duration::from_secs(TICK_S),
        Duration::from_secs(TICK_S),
    );
    ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let result = loop {
        tokio::select! {
            result = &mut execution => break result,
            _ = ticks.tick() => monitor.publish(dir, plan, false),
        }
    };
    if let Ok(receipt) = &result
        && let Some(rows) = receipt.get("commands")
    {
        if let Err(error) = monitor.rows(plan, rows) {
            monitor.errors.add(error);
        } else {
            monitor.checkpoint = monitor.checkpoint.max(monitor.complete.len());
        }
    }
    monitor.publish(dir, plan, true);
    match result {
        Ok(receipt) => {
            let mut receipt = if receipt.is_object() {
                receipt
            } else {
                json!({"execution_result":receipt})
            };
            receipt["progress_errors"] = json!(monitor.errors.examples);
            receipt["progress_error_count"] = json!(monitor.errors.total);
            Ok(receipt)
        }
        Err(error) => Err(error),
    }
}

/// Read-only observation. Never refreshes heartbeat or interprets quiet as stalled.
pub(super) fn snapshot(dir: &Path) -> Value {
    let mut value = match small::<Value>(dir, "progress.json", 65_536) {
        Ok(Some((value, _))) if value["schema"] == 1 && value.is_object() => value,
        Ok(None) => {
            return json!({"available":false,"heartbeat":"unknown","eta_seconds":null,
            "eta_reason":"no_progress_observation","next_check_in_ms":60_000});
        }
        _ => {
            return json!({"available":false,"heartbeat":"unknown","eta_seconds":null,
            "eta_reason":"progress_observation_unreadable","next_check_in_ms":60_000});
        }
    };
    let now = wall_ms();
    let age = value["heartbeat_at_ms"]
        .as_u64()
        .and_then(|time| now.checked_sub(time));
    let finished = value["execution_observed_finished"] == true;
    let fresh = age.is_some_and(|age| age <= HEARTBEAT_STALE_MS);
    value["available"] = json!(true);
    value["heartbeat_age_ms"] = json!(age);
    value["heartbeat"] = json!(if finished {
        "not_expected_after_execution"
    } else if fresh {
        "fresh"
    } else {
        "stale_or_clock_unknown"
    });
    value["next_check_in_ms"] = json!(
        value["next_check_in_ms"]
            .as_u64()
            .unwrap_or(60_000)
            .clamp(30_000, 60_000)
    );
    if let Some(commands) = value["commands"].as_array_mut() {
        commands.truncate(16);
        for command in commands {
            if !command.is_object() {
                *command = json!({"eta_seconds":null,"eta_reason":"invalid_command_observation"});
                continue;
            }
            let producer_age = command["producer_updated_at_ms"]
                .as_u64()
                .filter(|time| *time <= now.saturating_add(FUTURE_SLOP_MS))
                .map(|time| now.saturating_sub(time));
            if !fresh
                && !finished
                && (command["state"] == "scheduled_or_running"
                    || command["eta_seconds"].is_number())
            {
                command["eta_seconds"] = Value::Null;
                command["eta_reason"] = json!("worker_observation_stale");
            } else if command["eta_seconds"].is_number()
                && !producer_age.is_some_and(|age| age <= PRODUCER_STALE_MS)
            {
                command["eta_seconds"] = Value::Null;
                command["eta_reason"] = json!("producer_data_stale");
            }
        }
    }
    value["goal_verified"] = json!(false);
    value
}
