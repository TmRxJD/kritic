//! Opt-in, once-only command jobs. Observation never starts or replays commands.
mod launch;
mod progress;
mod runtime;
pub(crate) mod store;
#[cfg(test)]
mod tests;

use crate::{clibatch::BatchParams, config::Config};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

fn wait_default() -> u64 {
    30_000
}
fn jobs_default() -> usize {
    2
}
fn sync_budget_default() -> u64 {
    240
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    pub job_id: String,
    pub goal: String,
    /// Reference to the user's authorization and required enrolled gate checks.
    /// Self-attested metadata, not a replacement for host permissions or ownership.
    pub authorization: String,
    /// Caller-declared source/config revision for evidence provenance, not a cache key.
    pub input_revision: String,
    /// Task expectations for the frontier to verify; command exits alone are insufficient.
    pub completion_criteria: Vec<String>,
    /// Explicit long-job mode. Requires batch.timeout_s=0. Client wait limits
    /// remain short; an optional execution ceiling is independent of check-ins.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub supervision: Option<Supervision>,
    pub batch: BatchParams,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Supervision {
    /// Optional hard execution ceiling (1 second to 7 days). Omit to run until
    /// completion or explicit cancellation, without a fixed elapsed-time kill.
    pub max_runtime_s: Option<u64>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    Schema,
    Submit {
        plan: Plan,
    },
    Status {
        job_id: String,
    },
    Wait {
        job_id: String,
        after: String,
        #[serde(default = "wait_default")]
        wait_ms: u64,
    },
    Cancel {
        job_id: String,
    },
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Profile {
    version: u32,
    enabled: bool,
    allowed_roots: Vec<PathBuf>,
    allowed_programs: Vec<PathBuf>,
    #[serde(default = "jobs_default")]
    max_active_jobs: usize,
    #[serde(default = "sync_budget_default")]
    sync_call_budget_s: u64,
}

#[derive(Debug, Deserialize, Serialize)]
struct State {
    status: String,
    error: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
struct Claim {
    pid: u32,
    start_time: u64,
}

fn root(cfg: &Config) -> PathBuf {
    cfg.runs_dir.join("jobs")
}

fn directory(cfg: &Config, job_id: &str) -> Result<PathBuf, String> {
    store::id(job_id)?;
    let root = root(cfg);
    let path = root.join(job_id);
    if path.exists()
        && !path
            .canonicalize()
            .map_err(|e| e.to_string())?
            .starts_with(root.canonicalize().map_err(|e| e.to_string())?)
    {
        return Err("job directory escapes configured storage".into());
    }
    Ok(path)
}

fn profile(cfg: &Config) -> Result<Profile, String> {
    let p: Profile=store::read(&cfg.home.join("execution.json"))
        .map_err(|e|format!("Job execution is opt-in: configure execution.json with enabled=true, exact allowed_programs and allowed_roots; {e}"))?;
    if p.version != 1
        || !p.enabled
        || !(1..=4).contains(&p.max_active_jobs)
        || p.allowed_roots.is_empty()
        || p.allowed_programs.is_empty()
        || !(1..=600).contains(&p.sync_call_budget_s)
    {
        return Err("execution.json needs version=1, enabled=true, nonempty exact program/root lists and max_active_jobs=1..4".into());
    }
    if p.allowed_roots
        .iter()
        .chain(&p.allowed_programs)
        .any(|path| !path.is_absolute())
    {
        return Err("execution profile program/root paths must be absolute".into());
    }
    Ok(p)
}

/// Enrolled MCP clients must submit explicitly long work as a durable job before
/// launch. This protects a known connection budget; it cannot predict all stalls.
pub(crate) fn preflight_sync(
    cfg: &Config,
    request: &crate::clirun::CliParams,
) -> Result<(), String> {
    if request.task.is_some() || request.dry_run || !cfg.home.join("execution.json").exists() {
        return Ok(());
    }
    let requested = if let Some(batch) = &request.batch {
        let batch: BatchParams =
            serde_json::from_value(batch.clone()).map_err(|e| format!("invalid batch: {e}"))?;
        if batch.schema || batch.dry_run {
            return Ok(());
        }
        batch.timeout_s
    } else {
        request
            .timeout_s
            .unwrap_or(crate::clirun::DEFAULT_TIMEOUT_S)
    };
    // Disabled enrollment preserves the existing blocking contract.
    let raw: Value = store::read(&cfg.home.join("execution.json"))?;
    if raw["enabled"] != true {
        return Ok(());
    }
    let enrolled = profile(cfg)?;
    if requested > enrolled.sync_call_budget_s {
        return Err(json!({"code":"durable_job_required","execution_started":false,
            "requested_timeout_s":requested,"sync_call_budget_s":enrolled.sync_call_budget_s,
            "next_tool":"job_run","guidance":"No command started. Discover request={action:'schema'}, submit the authorized command once with a stable job_id, supervision:{} and batch.timeout_s:0, then use wait/status on that ID. A connection timeout does not establish a command outcome; never replay unknown work."}).to_string());
    }
    Ok(())
}

fn prepare(cfg: &Config, plan: &mut Plan) -> Result<Profile, String> {
    store::id(&plan.job_id)?;
    for (name, value, max) in [
        ("goal", &plan.goal, 2000),
        ("authorization", &plan.authorization, 2000),
        ("input_revision", &plan.input_revision, 256),
    ] {
        if value.trim().is_empty() || value.len() > max {
            return Err(format!(
                "{name} is required and must be at most {max} bytes"
            ));
        }
    }
    if plan.completion_criteria.is_empty()
        || plan.completion_criteria.len() > 8
        || plan
            .completion_criteria
            .iter()
            .any(|s| s.trim().is_empty() || s.len() > 600)
    {
        return Err(
            "completion_criteria requires1..8 explicit statements of at most600bytes".into(),
        );
    }
    if plan.batch.schema || plan.batch.dry_run {
        return Err("jobs execute explicit plans; use cli_run.batch for schema/dry-run".into());
    }
    let p = profile(cfg)?;
    if plan.batch.concurrency > p.max_active_jobs {
        return Err("batch concurrency exceeds execution profile".into());
    }
    let allowed_roots: Vec<PathBuf> = p
        .allowed_roots
        .iter()
        .map(|p| p.canonicalize().map_err(|e| e.to_string()))
        .collect::<Result<_, _>>()?;
    let programs: Vec<PathBuf> = p
        .allowed_programs
        .iter()
        .map(|p| p.canonicalize().map_err(|e| e.to_string()))
        .collect::<Result<_, _>>()?;
    for c in &mut plan.batch.commands {
        let cwd = Path::new(
            c.cwd
                .as_ref()
                .ok_or("each job command requires an explicit cwd")?,
        )
        .canonicalize()
        .map_err(|e| e.to_string())?;
        if !allowed_roots.iter().any(|root| cwd.starts_with(root)) {
            return Err("command cwd is outside enrolled roots".into());
        }
        let program = crate::clirun::resolve(&c.program)
            .ok_or("command program not found")?
            .canonicalize()
            .map_err(|e| e.to_string())?;
        if !programs.contains(&program) {
            return Err(format!("program is not enrolled: {}", program.display()));
        }
        c.program = program.display().to_string();
        c.cwd = Some(cwd.display().to_string());
    }
    if let Some(policy) = &plan.supervision {
        if policy
            .max_runtime_s
            .is_some_and(|s| !(1..=604_800).contains(&s))
        {
            return Err("supervision.max_runtime_s must be 1..604800 or omitted".into());
        }
        crate::clibatch::validate_supervised(&plan.batch)?;
    } else {
        crate::clibatch::validate(&plan.batch)?;
    }
    Ok(p)
}

/// Resolve and validate without publishing admission or starting work.
pub(crate) fn canonicalize(cfg: &Config, plan: &mut Plan) -> Result<(), String> {
    prepare(cfg, plan).map(|_| ())
}

pub fn schema() -> Value {
    json!({"tool":"job_run","input_schema":schemars::schema_for!(Request),"contract":"Opt-in explicit command plans only. Exact program/cwd enrollment is not a sandbox. Host authorization, ownership and updates must cover every child before submit. Long commands: supervision:{} with batch.timeout_s:0; optional max_runtime_s is an execution ceiling, not a client wait. Reconnect by the same persistent job ID; check heartbeat/progress/ETA. Null ETA is unknown, quiet output is not stalled. No retries, models or mutation replay. Noninteractive jobs; cancellation may leave side effects. Wait returns deltas and permanent evidence."})
}

pub async fn run(cfg: &Config, request: Request) -> Result<Value, String> {
    match request {
        Request::Schema => Ok(schema()),
        Request::Submit { mut plan } => runtime::submit(cfg, &mut plan),
        Request::Status { job_id } => runtime::snapshot(cfg, &job_id, None),
        Request::Wait {
            job_id,
            after,
            wait_ms,
        } => {
            if !(1..=60_000).contains(&wait_ms) || after.len() != 64 {
                return Err("wait requires a returned 64-character cursor and wait_ms=1..60000 (default30000)".into());
            }
            let start = tokio::time::Instant::now();
            loop {
                let packet = runtime::snapshot(cfg, &job_id, Some(&after))?;
                let new_failure = packet["changed"] == true
                    && packet["commands"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .any(|c| c["status"] == "failed");
                if new_failure
                    || packet["terminal"] == true
                    || start.elapsed().as_millis() >= u128::from(wait_ms)
                {
                    return Ok(packet);
                }
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            }
        }
        Request::Cancel { job_id } => {
            let packet = runtime::snapshot(cfg, &job_id, None)?;
            if packet["terminal"] != true {
                store::atomic_json(
                    &directory(cfg, &job_id)?.join("cancel.json"),
                    &json!({"requested":true}),
                )?;
            }
            runtime::snapshot(cfg, &job_id, None)
        }
    }
}

/// Hidden worker entry point. Each admitted ID can be claimed once, even after a crash.
pub async fn worker(cfg: &Config, job_id: &str) -> Result<(), String> {
    runtime::worker(cfg, job_id).await
}
