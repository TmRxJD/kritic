//! Opt-in, once-only command jobs. Observation never starts or replays commands.
mod launch;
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

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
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
    pub batch: BatchParams,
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
    crate::clibatch::validate(&plan.batch)?;
    Ok(p)
}

pub fn schema() -> Value {
    json!({"tool":"job_run","input_schema":schemars::schema_for!(Request),"contract":"Opt-in explicit command plans only. Exact program/cwd enrollment is not a sandbox. Host authorization, ownership and updates must cover every child before submit. Persistent job IDs deduplicate identical requests. No automatic retries, models, arbitrary MCP calls or mutation replay. Noninteractive jobs; cancellation may leave side effects. Wait returns deltas and permanent evidence."})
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
