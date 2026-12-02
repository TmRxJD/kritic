//! Cooperative execution adapter over the existing once-only durable job backend.
use super::{
    context::{self, Pin, Policy},
    intake::Submit,
    journal::Journal,
};
use crate::{
    config::Config,
    jobs::{self, store},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    io::Write,
    path::{Path, PathBuf},
    process::Stdio,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Gate {
    pub name: String,
    pub program: Pin,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub artifacts: Vec<Pin>,
    #[serde(default)]
    pub native: Option<NativeGate>,
}
/// Existing installed authorities, invoked through their real versioned entrypoints.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum NativeGate {
    Coordinator {
        script: Pin,
        host: String,
        session_id: String,
        agent_id: String,
        generation: u64,
        worktree: PathBuf,
    },
    Updates {
        script: Pin,
        config: Pin,
        host: String,
        session_id: String,
    },
    Resources {
        root: PathBuf,
        peak_disk_bytes: u64,
        outstanding_disk_bytes: u64,
        floor_disk_bytes: u64,
        peak_commit_bytes: u64,
        floor_commit_bytes: u64,
        physical_bytes: u64,
    },
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExecutionPolicy {
    pub plan: Pin,
    pub memory: crate::ungrep::memory_context::Request,
    pub required_gates: Vec<String>,
    pub gates: Vec<Gate>,
    #[serde(default)]
    pub capture_outcomes: bool,
    #[serde(default)]
    pub initial_wait_ms: u64,
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Executable {
    version: u32,
    original_prompt_sha256: String,
    input_revision: String,
    context_snapshot: String,
    memory_sha256: String,
    job: jobs::Plan,
    criteria: Vec<Criterion>,
    #[serde(default)]
    mutation: Option<super::mutation::Plan>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Criterion {
    StdoutSha256 {
        description: String,
        command_id: String,
        sha256: String,
    },
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Intent {
    pub version: u32,
    pub pipeline_id: String,
    pub source: Submit,
    pub raw_request_sha256: String,
    pub request_sha256: String,
    pub context_sha256: String,
    pub memory: Value,
    pub memory_request: crate::ungrep::memory_context::Request,
    pub dependencies: Vec<Pin>,
    pub gates: Vec<Gate>,
    pub job: Value,
    pub criteria: Vec<Criterion>,
    pub capture_outcomes: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mutation: Option<super::mutation::Binding>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub builder_review: Option<crate::builder::PlanningReceipt>,
}
fn intent_path(cfg: &Config, id: &str) -> Result<PathBuf, String> {
    Ok(super::journal::directory(cfg, id)?.join("intent.json"))
}
fn memory(q: &crate::ungrep::memory_context::Request) -> Result<Value, String> {
    let r = crate::ungrep::memory_context::execute(q)?;
    if r.planning_blocked || !r.unknown_operations.is_empty() || !r.complete_within_requested_scope
    {
        return Err(format!(
            "memory_blocked: {:?}; unknown operations {:?}; complete={}",
            r.blocked_reasons, r.unknown_operations, r.complete_within_requested_scope
        ));
    }
    serde_json::to_value(r).map_err(|e| e.to_string())
}
pub fn activate(p: &Policy) -> Result<Value, String> {
    let e = p.execution.as_ref().ok_or(
        "capability_unavailable: configure pinned execution plan and real required gate adapters",
    )?;
    if context::local(Path::new(&e.memory.base_dir))? != context::local(&p.root)? {
        return Err("memory_scope_denied: memory root differs from context root".into());
    }
    let wanted: std::collections::BTreeSet<_> = e
        .memory
        .compartments
        .iter()
        .map(ToString::to_string)
        .collect();
    let active: std::collections::BTreeSet<_> = p.compartments.iter().cloned().collect();
    if wanted != active {
        return Err(
            "memory_scope_denied: memory compartments differ from activated context".into(),
        );
    }
    memory(&e.memory)
}
/// Build exact operations only from a locally configured, byte-pinned plan.
pub fn prepare(
    cfg: &Config,
    s: &Submit,
    p: &Policy,
    j: &Journal,
    mem: Value,
) -> Result<Intent, String> {
    let e = p
        .execution
        .as_ref()
        .ok_or("capability_unavailable: execution policy missing")?;
    if e.initial_wait_ms > 60000 {
        return Err("initial_wait_ms must be 0..60000".into());
    }
    e.plan.verify()?;
    let mut x: Executable = serde_json::from_slice(&context::read(&e.plan.path, 128 * 1024)?)
        .map_err(|e| e.to_string())?;
    let c = j.context.as_ref().ok_or("context_missing")?;
    if x.version != 1
        || x.original_prompt_sha256 != j.source_sha256
        || x.input_revision != s.input_revision
        || x.context_snapshot != c.snapshot
        || mem["memory_sha256"] != x.memory_sha256
    {
        return Err("stale_plan: source/revision/context/memory binding differs".into());
    }
    if e.required_gates.is_empty()
        || e.required_gates.len() > 16
        || e.gates.len() > 16
        || e.required_gates
            .iter()
            .any(|n| e.gates.iter().filter(|g| &g.name == n).count() != 1)
    {
        return Err(
            "gate_unavailable: each required admission requirement needs one configured adapter"
                .into(),
        );
    }
    if x.job.goal != s.interpretation.goal
        || x.job.input_revision != s.input_revision
        || x.job.completion_criteria != s.interpretation.completion_criteria
        || x.criteria.len() != s.interpretation.completion_criteria.len()
    {
        return Err(
            "stale_plan: goal/revision/criteria differ from original request interpretation".into(),
        );
    }
    jobs::store::id(&x.job.job_id)?;
    for (criterion, description) in x.criteria.iter().zip(&s.interpretation.completion_criteria) {
        match criterion {
            Criterion::StdoutSha256 {
                description: d,
                command_id,
                sha256,
            } => {
                if d != description
                    || sha256.len() != 64
                    || !sha256.bytes().all(|b| b.is_ascii_hexdigit())
                    || !x.job.batch.commands.iter().any(|c| &c.id == command_id)
                {
                    return Err("invalid typed criterion binding".into());
                }
            }
        }
    }
    let root = context::local(&p.root)?;
    for cmd in &x.job.batch.commands {
        if context::local(Path::new(cmd.cwd.as_deref().ok_or("command cwd required")?))? != root {
            return Err("scope_denied: backend cwd differs from admitted scope".into());
        }
    }
    // Exact profile admission resolves programs before intent fingerprinting.
    x.job.authorization = format!("pipeline:{}", s.job_id);
    jobs::canonicalize(cfg, &mut x.job)?;
    if cfg.runs_dir.join("jobs").join(&x.job.job_id).exists() {
        return Err("job_id_conflict: backend ID already exists before pipeline intent; never adopt or replay".into());
    }
    let mut deps = c.dependency_pins.clone();
    for command in &x.job.batch.commands {
        let path = PathBuf::from(&command.program);
        deps.push(Pin {
            sha256: context::digest(&context::read(&path, 32 * 1024 * 1024)?),
            path,
        });
    }
    let memory_policy = p.root.join(".kritic/ungrep-memory-policy.json");
    deps.push(Pin {
        sha256: context::digest(&context::read(&memory_policy, 65536)?),
        path: memory_policy,
    });
    deps.push(e.plan.clone());
    let profile = cfg.home.join("execution.json");
    deps.push(Pin {
        sha256: context::digest(&context::read(&profile, 65536)?),
        path: profile,
    });
    let gates: Vec<_> = e
        .required_gates
        .iter()
        .map(|n| {
            e.gates
                .iter()
                .find(|g| &g.name == n)
                .cloned()
                .ok_or("gate unavailable".to_string())
        })
        .collect::<Result<_, _>>()?;
    for g in &gates {
        g.program.verify()?;
        for pin in &g.artifacts {
            pin.verify()?;
        }
        if g.args.len() > 32 || g.name.len() > 128 {
            return Err("invalid gate bounds".into());
        }
    }
    let builder_review = p
        .builder_review
        .as_ref()
        .map(|review| {
            // Operator-selected source may be narrower than the task, never wider.
            let allowed = s
                .interpretation
                .scope
                .read
                .iter()
                .chain(&s.interpretation.scope.write)
                .map(|path| context::local(Path::new(path)))
                .collect::<Result<Vec<_>, _>>()?;
            for path in &review.corpus {
                let candidate = context::local(&root.join(path))?;
                if !candidate.starts_with(&root)
                    || !allowed.iter().any(|p| candidate.starts_with(p))
                {
                    return Err(
                        "scope_denied: required builder corpus is outside the admitted scope"
                            .into(),
                    );
                }
            }
            review.create(&root, &s.interpretation.goal)
        })
        .transpose()?;
    let mutation = x
        .mutation
        .map(|m| super::mutation::prepare(cfg, s, p, j, &x.job, m))
        .transpose()?;
    Ok(Intent {
        version: 1,
        pipeline_id: s.job_id.clone(),
        source: s.clone(),
        raw_request_sha256: j
            .events
            .iter()
            .find(|e| e.stage == super::stages::Stage::Intake && e.kind == "invariant")
            .and_then(|e| e.output["receipt"]["raw_request_sha256"].as_str())
            .ok_or("raw request binding missing")?
            .into(),
        request_sha256: j.request_sha256.clone(),
        context_sha256: c.sha256.clone(),
        memory: mem,
        memory_request: e.memory.clone(),
        dependencies: deps,
        gates,
        job: serde_json::to_value(x.job).map_err(|e| e.to_string())?,
        criteria: x.criteria,
        capture_outcomes: e.capture_outcomes,
        mutation,
        builder_review,
    })
}
/// Publish immutable intent before any Submit call, including unsuccessful transports.
pub fn persist(cfg: &Config, i: &Intent) -> Result<(), String> {
    let path = intent_path(cfg, &i.pipeline_id)?;
    let bytes = serde_json::to_vec_pretty(i).map_err(|e| e.to_string())?;
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| format!("intent publication: {e}; never replay Submit"))?;
    f.write_all(&bytes)
        .and_then(|_| f.sync_all())
        .map_err(|e| e.to_string())
}
pub fn load(cfg: &Config, j: &Journal) -> Result<Intent, String> {
    let i: Intent =
        serde_json::from_slice(&context::read(&intent_path(cfg, &j.job_id)?, 256 * 1024)?)
            .map_err(|e| e.to_string())?;
    let admitted = j
        .events
        .iter()
        .find(|e| e.stage == super::stages::Stage::AuthorizePlan && e.kind == "invariant")
        .and_then(|e| e.output["receipt"]["intent_sha256"].as_str())
        .ok_or("intent admission missing")?;
    if i.version != 1
        || i.pipeline_id != j.job_id
        || i.request_sha256 != j.request_sha256
        || i.context_sha256 != j.context.as_ref().ok_or("context_missing")?.sha256
        || store::hash(&i)? != admitted
    {
        return Err("intent_integrity: admitted intent differs".into());
    }
    Ok(i)
}
async fn gate(g: &Gate, binding: &Value) -> Result<Value, String> {
    g.program.verify()?;
    for pin in &g.artifacts {
        pin.verify()?;
    }
    if let Some(native) = &g.native {
        return native_gate(g, native, binding).await;
    }
    let mut cmd = tokio::process::Command::from(crate::proc::hidden_command(&g.program.path));
    cmd.args(&g.args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("gate_unavailable: {}: {e}", g.name))?;
    let raw = serde_json::to_vec(binding).map_err(|e| e.to_string())?;
    let work = async {
        let mut stdin = child.stdin.take().ok_or("gate stdin unavailable")?;
        stdin.write_all(&raw).await.map_err(|e| e.to_string())?;
        drop(stdin);
        let mut out = Vec::new();
        child
            .stdout
            .take()
            .ok_or("gate stdout unavailable")?
            .take(8193)
            .read_to_end(&mut out)
            .await
            .map_err(|e| e.to_string())?;
        if out.len() > 8192 {
            return Err("gate output budget exceeded".into());
        }
        let status = child.wait().await.map_err(|e| e.to_string())?;
        let v: Value = serde_json::from_slice(&out).map_err(|e| format!("gate protocol: {e}"))?;
        if !status.success()
            || v["allowed"] != true
            || v["binding_sha256"] != binding["binding_sha256"]
        {
            return Err(format!("gate_denied: {}", g.name));
        }
        Ok(json!({"name":g.name,"adapter":g.program,"response":v}))
    };
    tokio::time::timeout(std::time::Duration::from_secs(5), work)
        .await
        .map_err(|_| format!("gate_timeout: {}", g.name))?
}
async fn native_json(g: &Gate, args: &[String], input: &Value) -> Result<Value, String> {
    let mut cmd = tokio::process::Command::from(crate::proc::hidden_command(&g.program.path));
    cmd.args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("native_gate_unavailable: {}: {e}", g.name))?;
    let raw = serde_json::to_vec(input).map_err(|e| e.to_string())?;
    let work = async {
        let mut stdin = child.stdin.take().ok_or("native gate stdin missing")?;
        stdin.write_all(&raw).await.map_err(|e| e.to_string())?;
        drop(stdin);
        let mut out = Vec::new();
        child
            .stdout
            .take()
            .ok_or("native gate stdout missing")?
            .take(256 * 1024 + 1)
            .read_to_end(&mut out)
            .await
            .map_err(|e| e.to_string())?;
        if out.len() > 256 * 1024 {
            return Err("native gate output budget exceeded".into());
        }
        let status = child.wait().await.map_err(|e| e.to_string())?;
        if !status.success() {
            return Err(format!(
                "native gate failed: {}: {}",
                g.name,
                String::from_utf8_lossy(&out)
            ));
        }
        serde_json::from_slice(&out).map_err(|e| format!("native gate protocol: {e}"))
    };
    tokio::time::timeout(std::time::Duration::from_secs(15), work)
        .await
        .map_err(|_| format!("native_gate_timeout: {}", g.name))?
}
async fn native_gate(g: &Gate, n: &NativeGate, binding: &Value) -> Result<Value, String> {
    let intent: &Value = &binding["intent"];
    let receipt = match n {
        NativeGate::Coordinator {
            script,
            host,
            session_id,
            agent_id,
            generation,
            worktree,
        } => {
            script.verify()?;
            let data = native_json(
                g,
                &["-I".into(), "-B".into(), script.path.display().to_string()],
                &json!({"action":"status","request":{"worktree":worktree}}),
            )
            .await?;
            let owner = data["actors"]
                .as_array()
                .and_then(|v| {
                    v.iter().find(|v| {
                        v["host"] == *host && v["session"] == *session_id && v["agent"] == *agent_id
                    })
                })
                .ok_or("ownership_denied: actor absent from real coordinator")?;
            if owner["generation"] != *generation
                || owner["claim_state"] != "active"
                || owner["declaration"]["access"] != "edit"
                || owner["ended"] == 1
            {
                return Err("ownership_denied: generation/active edit claim changed".into());
            }
            let root = context::local(worktree)?;
            if context::local(Path::new(
                owner["worktree"]
                    .as_str()
                    .ok_or("coordinator worktree missing")?,
            ))? != root
            {
                return Err("ownership_denied: coordinator worktree mismatch".into());
            }
            let source: Submit =
                serde_json::from_value(intent["source"].clone()).map_err(|e| e.to_string())?;
            if !context::local(Path::new(&source.interpretation.scope.cwd))?.starts_with(&root) {
                return Err("ownership_denied: command context outside owned worktree".into());
            }
            for target in &source.interpretation.scope.write {
                let target = context::local(Path::new(target))?;
                let authorized = owner["declaration"]["scopes"]
                    .as_array()
                    .is_some_and(|scopes| {
                        scopes.iter().any(|scope| {
                            let Some(p) = scope["path"].as_str() else {
                                return false;
                            };
                            let path = root.join(p);
                            let path = crate::files::dunce_canonical(&path);
                            if p.ends_with('/') {
                                target.starts_with(path)
                            } else {
                                target == path
                            }
                        })
                    });
                if !authorized {
                    return Err("ownership_denied: write target outside exact active scopes".into());
                }
            }
            json!({"kind":"coordinator_status","script":script,"owner":owner,"coverage":"live registered ownership only; actor caller authenticity unverified"})
        }
        NativeGate::Updates {
            script,
            config,
            host,
            session_id,
        } => {
            script.verify()?;
            config.verify()?;
            let raw = context::read(&config.path, 256 * 1024)?;
            let policy: toml::Value =
                toml::from_str(std::str::from_utf8(&raw).map_err(|e| e.to_string())?)
                    .map_err(|e| e.to_string())?;
            if policy
                .get("policy")
                .and_then(|v| v.get("enabled"))
                .and_then(toml::Value::as_bool)
                != Some(true)
            {
                return Err("updates_denied: configured updater disabled".into());
            }
            let mut reports = Vec::new();
            let commands = if let Some(child) = binding.get("child") {
                vec![child.clone()]
            } else {
                intent["job"]["batch"]["commands"]
                    .as_array()
                    .ok_or("backend commands missing")?
                    .clone()
            };
            for command in &commands {
                let payload = json!({"session_id":session_id,"tool_name":"mcp__kritic__cli_run","tool_input":{"program":command["program"],"args":command["args"],"cwd":command["cwd"]}});
                let report = native_json(
                    g,
                    &[
                        "-I".into(),
                        "-B".into(),
                        script.path.display().to_string(),
                        "--config".into(),
                        config.path.display().to_string(),
                        "hook".into(),
                        host.clone(),
                        "pretool".into(),
                    ],
                    &payload,
                )
                .await?;
                if report["hookSpecificOutput"]["permissionDecision"] == "deny"
                    || report["action"] == "block"
                    || report.get("error").is_some()
                {
                    return Err(format!(
                        "updates_denied: {report}; refresh with exact installed updater check --tool <enrolled-id>; do not replay unknown effects"
                    ));
                }
                reports.push(json!({"command_id":command["id"],"response":report}));
            }
            json!({"kind":"installed_update_hook","script":script,"config":config,"commands":reports,"coverage":"actual inner program/argv passed to enrolled updater; unenrolled tools and explicit exclusions retain updater coverage limits"})
        }
        NativeGate::Resources {
            root,
            peak_disk_bytes,
            outstanding_disk_bytes,
            floor_disk_bytes,
            peak_commit_bytes,
            floor_commit_bytes,
            physical_bytes,
        } => {
            if !cfg!(windows) {
                return Err("resource_gate_unavailable: actual global commit measurement requires Windows adapter".into());
            }
            let root = context::local(root)?;
            let code = "import ctypes,json,shutil,sys\nclass M(ctypes.Structure):\n _fields_=[('length',ctypes.c_ulong),('load',ctypes.c_ulong)]+[(k,ctypes.c_ulonglong) for k in ['physical','free_physical','commit_limit','free_commit','virtual','free_virtual','extended']]\nm=M();m.length=ctypes.sizeof(m)\nif not ctypes.windll.kernel32.GlobalMemoryStatusEx(ctypes.byref(m)): raise RuntimeError('GlobalMemoryStatusEx failed')\nprint(json.dumps({'disk_free':shutil.disk_usage(sys.argv[1]).free,'free_commit':m.free_commit,'free_physical':m.free_physical}))";
            let measured = native_json(
                g,
                &[
                    "-I".into(),
                    "-B".into(),
                    "-c".into(),
                    code.into(),
                    root.display().to_string(),
                ],
                &json!({}),
            )
            .await?;
            let disk = measured["disk_free"]
                .as_u64()
                .ok_or("disk metric missing")?;
            let commit = measured["free_commit"]
                .as_u64()
                .ok_or("commit metric missing")?;
            let physical = measured["free_physical"]
                .as_u64()
                .ok_or("physical metric missing")?;
            if disk
                .saturating_sub(*outstanding_disk_bytes)
                .saturating_sub(*peak_disk_bytes)
                < *floor_disk_bytes
                || commit.saturating_sub(*peak_commit_bytes) < *floor_commit_bytes
                || physical < *physical_bytes
            {
                return Err(format!("resource_budget_denied: {measured}"));
            }
            json!({"kind":"measured_windows_resource_budget","measured":measured,"budget":n,"reservation_coverage":"operator supplied outstanding reservations; cooperative, not atomic reservation or quota"})
        }
    };
    Ok(
        json!({"name":g.name,"binding_sha256":binding["binding_sha256"],"allowed":true,"receipt":receipt}),
    )
}
/// Called by the durable worker immediately before command orchestration.
pub async fn launch_check(cfg: &Config, plan: &jobs::Plan) -> Result<(), String> {
    let Some(id) = plan.authorization.strip_prefix("pipeline:") else {
        return Ok(());
    };
    let path = super::journal::existing(cfg, id)?.ok_or("pipeline launch journal missing")?;
    let j = Journal::load(&path)?;
    let i = load(cfg, &j)?;
    if store::hash(plan)? != store::hash(&i.job)? {
        return Err("pipeline backend plan changed".into());
    }
    recheck(&i)?;
    let hash = store::hash(&i)?;
    let binding = json!({"binding_sha256":hash,"intent":i,"phase":"launch"});
    let mut receipts = Vec::new();
    for g in &i.gates {
        receipts.push(gate(g, &binding).await?);
    }
    store::atomic_json(
        &path
            .parent()
            .ok_or("pipeline parent missing")?
            .join("launch-gates.json"),
        &json!({"intent_sha256":hash,"receipts":receipts,"coverage":"configured cooperative adapters; native caller identity and OS enforcement unverified"}),
    )
}
/// Runtime-only callback: it cannot be reconstructed from caller batch JSON.
struct CommandGate {
    cfg: Config,
    plan: jobs::Plan,
}
pub(crate) fn command_gate(
    cfg: &Config,
    plan: &jobs::Plan,
) -> Result<Option<std::sync::Arc<dyn crate::clirun::LaunchGate>>, String> {
    if !plan.authorization.starts_with("pipeline:") {
        return Ok(None);
    }
    Ok(Some(std::sync::Arc::new(CommandGate {
        cfg: cfg.clone(),
        plan: plan.clone(),
    })))
}
fn child_binding(i: &Intent, child: &crate::clirun::LaunchCommand) -> Result<Value, String> {
    let command = i.job["batch"]["commands"]
        .as_array()
        .and_then(|v| v.iter().find(|c| c["id"] == child.id))
        .ok_or("command_gate_integrity: unknown child ID")?;
    if context::local(Path::new(
        command["program"].as_str().ok_or("child program missing")?,
    ))? != context::local(&child.program)?
        || command["args"] != json!(child.args)
        || context::local(Path::new(
            command["cwd"].as_str().ok_or("child cwd missing")?,
        ))? != context::local(&child.cwd)?
    {
        return Err(
            "command_gate_integrity: resolved program/argv/cwd differs from admitted child".into(),
        );
    }
    let payload = json!({"intent_sha256":store::hash(i)?,"plan_sha256":store::hash(&i.job)?,"child":child,"phase":"child_launch"});
    Ok(
        json!({"binding_sha256":store::hash(&payload)?,"intent":i,"child":child,"phase":"child_launch","payload":payload}),
    )
}
impl crate::clirun::LaunchGate for CommandGate {
    fn check(
        &self,
        child: crate::clirun::LaunchCommand,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Pin, String>> + Send + '_>> {
        Box::pin(async move {
            let id = self
                .plan
                .authorization
                .strip_prefix("pipeline:")
                .ok_or("missing pipeline callback authority")?;
            let journal = super::journal::existing(&self.cfg, id)?
                .ok_or("pipeline launch journal missing")?;
            let i = load(&self.cfg, &Journal::load(&journal)?)?;
            if store::hash(&self.plan)? != store::hash(&i.job)? {
                return Err("command_gate_integrity: immutable plan differs".into());
            }
            let expected = self
                .cfg
                .runs_dir
                .join("jobs")
                .join(&self.plan.job_id)
                .join("batch")
                .join(&child.id);
            if context::local(&child.evidence_dir)? != context::local(&expected)? {
                return Err("command_gate_integrity: child evidence escaped backend".into());
            }
            let binding = child_binding(&i, &child)?;
            let mut receipts = Vec::new();
            let mut mutation_revision = Value::Null;
            let checked: Result<(), String> = async {
                backend_binding(&self.cfg, &i)?;
                super::mutation::before_child(&i, Some(&child.id))?;
                let mut current = self.plan.clone();
                jobs::canonicalize(&self.cfg, &mut current)?;
                if store::hash(&current)? != store::hash(&self.plan)? {
                    return Err(
                        "command_gate_integrity: current execution enrollment differs".into(),
                    );
                }
                for g in &i.gates {
                    receipts.push(gate(g, &binding).await?);
                }
                // Refuse controls/program drift while authority adapters were running.
                super::mutation::before_child(&i, Some(&child.id))?;
                mutation_revision =
                    super::mutation::observe(&i, Some(&child.id), &child.evidence_dir)?;
                Ok(())
            }
            .await;
            let path = child.evidence_dir.join(if checked.is_ok() {
                "launch-gate.json"
            } else {
                "launch-denied.json"
            });
            let value = json!({"binding":binding,"receipts":receipts,"allowed":checked.is_ok(),"mutation_revision":mutation_revision,"error":checked.as_ref().err(),"coverage":"configured top-level cooperative callbacks only; opaque descendants and caller authenticity unverified"});
            let raw = serde_json::to_vec_pretty(&value).map_err(|e| e.to_string())?;
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
                .map_err(|e| {
                    format!("command gate receipt unavailable: {e}; no command started")
                })?;
            file.write_all(&raw)
                .and_then(|_| file.sync_all())
                .map_err(|e| e.to_string())?;
            checked?;
            Ok(Pin {
                path,
                sha256: context::digest(&raw),
            })
        })
    }
}
/// Validate every successful child against its immutable admitted operation and
/// the exact receipt returned by the final pre-spawn callback.
fn child_receipts(cfg: &Config, i: &Intent) -> Result<Vec<Pin>, String> {
    let backend = cfg
        .runs_dir
        .join("jobs")
        .join(i.job["job_id"].as_str().ok_or("backend ID missing")?);
    let receipt: Value =
        serde_json::from_slice(&context::read(&backend.join("receipt.json"), 1024 * 1024)?)
            .map_err(|e| e.to_string())?;
    let outcomes = receipt["commands"]
        .as_array()
        .ok_or("command_gate_integrity: command outcomes missing")?;
    let mut pins = Vec::new();
    for command in i.job["batch"]["commands"]
        .as_array()
        .ok_or("commands missing")?
    {
        let outcome = outcomes
            .iter()
            .find(|o| o["id"] == command["id"])
            .ok_or("command_gate_integrity: outcome missing")?;
        if outcome["launch_gate"].is_null() {
            if outcome["status"] == "succeeded" {
                return Err(
                    "command_gate_integrity: successful child lacks required callback receipt"
                        .into(),
                );
            }
            continue;
        }
        let pin: Pin =
            serde_json::from_value(outcome["launch_gate"].clone()).map_err(|e| e.to_string())?;
        let dir = backend
            .join("batch")
            .join(command["id"].as_str().ok_or("child ID missing")?);
        if context::local(&pin.path)? != context::local(&dir.join("launch-gate.json"))? {
            return Err("command_gate_integrity: receipt path differs".into());
        }
        pin.verify()
            .map_err(|e| format!("command_gate_integrity: {e}"))?;
        let value: Value = serde_json::from_slice(&context::read(&pin.path, 256 * 1024)?)
            .map_err(|e| e.to_string())?;
        let child = crate::clirun::LaunchCommand {
            id: command["id"].as_str().ok_or("child ID missing")?.into(),
            program: PathBuf::from(command["program"].as_str().ok_or("program missing")?),
            args: serde_json::from_value(command["args"].clone()).map_err(|e| e.to_string())?,
            cwd: PathBuf::from(command["cwd"].as_str().ok_or("cwd missing")?),
            evidence_dir: dir,
        };
        let expected = child_binding(i, &child)?;
        super::mutation::verify_observation(
            i,
            &child.id,
            &child.evidence_dir,
            &value["mutation_revision"],
        )?;
        if value["allowed"] != true || value["binding"] != expected {
            return Err("command_gate_integrity: bound child receipt differs".into());
        }
        validate_receipts(
            i,
            &value["receipts"],
            expected["binding_sha256"]
                .as_str()
                .ok_or("binding hash missing")?,
        )?;
        pins.push(pin);
    }
    Ok(pins)
}
fn validate_receipts(i: &Intent, receipts: &Value, hash: &str) -> Result<(), String> {
    let receipts = receipts
        .as_array()
        .ok_or("launch_receipt_integrity: gate receipts missing")?;
    if receipts.len() != i.gates.len() {
        return Err("launch_receipt_integrity: required receipt count differs".into());
    }
    for (receipt, gate) in receipts.iter().zip(&i.gates) {
        let allowed = if gate.native.is_some() {
            receipt["allowed"] == true && receipt["binding_sha256"] == hash
        } else {
            receipt["response"]["allowed"] == true && receipt["response"]["binding_sha256"] == hash
        };
        if receipt["name"] != gate.name || !allowed {
            return Err("launch_receipt_integrity: gate binding differs".into());
        }
    }
    Ok(())
}
pub(super) fn recheck_builder(
    i: &Intent,
    transition: Option<crate::builder::SourceTransition<'_>>,
) -> Result<(), String> {
    if let Some(receipt) = &i.builder_review {
        receipt.recheck(&i.source.interpretation.goal, transition)?;
    }
    Ok(())
}

pub fn recheck(i: &Intent) -> Result<(), String> {
    if i.mutation.is_some() {
        return super::mutation::before_child(i, i.job["batch"]["commands"][0]["id"].as_str());
    }
    recheck_builder(i, None)?;
    for p in &i.dependencies {
        p.verify()?;
    }
    let current = memory(&i.memory_request)?;
    if current["memory_sha256"] != i.memory["memory_sha256"]
        || current["generation"] != i.memory["generation"]
    {
        return Err("stale_memory: activated memory changed".into());
    }
    Ok(())
}
pub fn job(i: &Intent) -> Result<jobs::Plan, String> {
    serde_json::from_value(i.job.clone()).map_err(|e| e.to_string())
}
/// Immutable backend identity remains sufficient for observation/cancellation even
/// when mutable source/profile freshness has changed. It never permits execution.
pub fn backend_binding(cfg: &Config, i: &Intent) -> Result<(), String> {
    let id = i.job["job_id"].as_str().ok_or("backend ID missing")?;
    store::id(id)?;
    let dir = cfg.runs_dir.join("jobs").join(id);
    let plan: jobs::Plan =
        serde_json::from_slice(&context::read(&dir.join("plan.json"), 256 * 1024)?)
            .map_err(|e| e.to_string())?;
    let admission: Value =
        serde_json::from_slice(&context::read(&dir.join("admission.json"), 65536)?)
            .map_err(|e| e.to_string())?;
    let fingerprint = store::hash(&i.job)?;
    if plan.job_id != id
        || store::hash(&plan)? != fingerprint
        || admission["fingerprint"] != fingerprint
    {
        return Err("backend_identity_conflict: immutable admitted ID/plan differs; never cancel or replay an unrelated job".into());
    }
    Ok(())
}
/// Check currently applicable live ownership/host authority without requiring
/// unrelated source, update or resource freshness merely to stop existing work.
pub async fn authority(i: &Intent, phase: &str) -> Result<Value, String> {
    let binding = json!({"binding_sha256":store::hash(i)?,"intent":i,"phase":phase});
    let mut receipts = Vec::new();
    for g in &i.gates {
        if matches!(g.native, Some(NativeGate::Coordinator { .. }))
            || (g.native.is_none()
                && matches!(g.name.as_str(), "host_permissions" | "cancel_permissions"))
        {
            receipts.push(gate(g, &binding).await?);
        }
    }
    Ok(
        json!({"phase":phase,"receipts":receipts,"coverage":"current configured ownership/host adapters; otherwise original local operator policy; caller authenticity unverified"}),
    )
}
/// Revalidate controlling bytes without reacquiring a changed project-memory
/// projection after this pipeline's own idempotent terminal import.
pub fn controls(i: &Intent) -> Result<(), String> {
    if let Some(m) = &i.mutation {
        return m.check(i, None);
    }
    for pin in &i.dependencies {
        pin.verify()?;
    }
    Ok(())
}
pub async fn status(cfg: &Config, i: &Intent, wait_ms: u64) -> Result<Value, String> {
    backend_binding(cfg, i)?;
    let id = i.job["job_id"]
        .as_str()
        .ok_or("backend ID missing")?
        .to_owned();
    let mut packet = jobs::run(cfg, jobs::Request::Status { job_id: id.clone() }).await?;
    // A process-started/progress delta is not a terminal result. Keep observing
    // within this one immutable wait budget; deltas never renew the deadline.
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_millis(wait_ms);
    while packet["terminal"] != true && wait_ms > 0 {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            break;
        }
        packet = jobs::run(
            cfg,
            jobs::Request::Wait {
                job_id: id.clone(),
                after: packet["cursor"]
                    .as_str()
                    .ok_or("backend cursor missing")?
                    .into(),
                wait_ms: (remaining.as_millis() as u64).clamp(1, 60000),
            },
        )
        .await?;
    }
    Ok(packet)
}
/// Bind actual launch authority receipts to the immutable admitted intent.
pub fn launch_receipt(cfg: &Config, i: &Intent) -> Result<Pin, String> {
    let path = intent_path(cfg, &i.pipeline_id)?.with_file_name("launch-gates.json");
    let raw = context::read(&path, 256 * 1024)?;
    let value: Value = serde_json::from_slice(&raw).map_err(|e| e.to_string())?;
    let hash = store::hash(i)?;
    if value["intent_sha256"] != hash {
        return Err("launch_receipt_integrity: intent or required receipt count differs".into());
    }
    validate_receipts(i, &value["receipts"], &hash)?;
    child_receipts(cfg, i)?;
    Ok(Pin {
        path,
        sha256: context::digest(&raw),
    })
}
fn terminal_bytes(cfg: &Config, i: &Intent, packet: &Value) -> Result<(Vec<u8>, Value), String> {
    if packet["job_id"] != i.job["job_id"] || packet["terminal"] != true {
        return Err("receipt_integrity: terminal packet binding differs".into());
    }
    let backend = cfg
        .runs_dir
        .join("jobs")
        .join(i.job["job_id"].as_str().ok_or("backend ID missing")?);
    let raw = context::read(&backend.join("receipt.json"), 1024 * 1024)?;
    let receipt: Value = serde_json::from_slice(&raw).map_err(|e| e.to_string())?;
    if receipt["plan_fingerprint"] != store::hash(&i.job)?
        || receipt["job_id"] != i.job["job_id"]
        || receipt["job_status"] != packet["status"]
        || receipt["success"] != (packet["status"] == "succeeded")
    {
        return Err("receipt_integrity: terminal binding differs".into());
    }
    Ok((raw, receipt))
}

fn retain_terminal(cfg: &Config, i: &Intent, name: &str, raw: &[u8]) -> Result<Value, String> {
    let path = intent_path(cfg, &i.pipeline_id)?.with_file_name(name);
    if path.exists() {
        if context::read(&path, 1024 * 1024)? != raw {
            return Err("receipt_integrity: immutable terminal receipt changed".into());
        }
    } else {
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(|e| e.to_string())?;
        f.write_all(raw)
            .and_then(|_| f.sync_all())
            .map_err(|e| e.to_string())?;
    }
    Ok(json!({"path":path,"sha256":context::digest(raw)}))
}

/// Copy and pin the successful terminal command receipt.
pub fn terminal(cfg: &Config, i: &Intent, packet: &Value) -> Result<Value, String> {
    if packet["status"] != "succeeded" {
        return Err(format!(
            "backend_not_succeeded: {}; no replay",
            packet["status"]
        ));
    }
    let (raw, _) = terminal_bytes(cfg, i, packet)?;
    retain_terminal(cfg, i, "verified-receipt.json", &raw)
}

/// A completed mutation followed by a real nonzero exit can refresh its post-state.
pub(super) fn failed_mutation_terminal(
    cfg: &Config,
    i: &Intent,
    packet: &Value,
) -> Result<Option<Value>, String> {
    let Some(mutation) = &i.mutation else {
        return Ok(None);
    };
    if packet["status"] != "failed" || packet["receipt_path"].is_null() {
        return Ok(None);
    }
    let (raw, receipt) = terminal_bytes(cfg, i, packet)?;
    let commands = receipt["commands"]
        .as_array()
        .ok_or("receipt_integrity: terminal outcomes missing")?;
    if receipt["commands"] != packet["commands"] {
        return Err("receipt_integrity: observed terminal outcomes differ".into());
    }
    if receipt["complete"] != true
        || !receipt["orchestration_error"].is_null()
        || commands.iter().any(|c| c["outcome_unknown"] != false)
    {
        return Ok(None);
    }

    let mut after_mutations = 0;
    for step in &mutation.plan.steps {
        let Some((position, command)) = commands
            .iter()
            .enumerate()
            .find(|(_, c)| c["id"] == step.command_id)
        else {
            return Err("receipt_integrity: terminal mutation outcome missing".into());
        };
        if command["status"] != "succeeded"
            || command["exit_code"] != 0
            || command["capture_complete"] != true
            || !command["error"].is_null()
        {
            return Ok(None);
        }
        after_mutations = after_mutations.max(position + 1);
    }
    let verifier_failed = commands[after_mutations..].iter().any(|c| {
        c["status"] == "failed"
            && c["exit_code"].as_i64().is_some_and(|code| code != 0)
            && c["timed_out"] == false
            && c["capture_complete"] == true
            && !c["launch_gate"].is_null()
    });
    if !verifier_failed {
        return Ok(None);
    }
    launch_receipt(cfg, i)?;
    retain_terminal(cfg, i, "failed-mutation-receipt.json", &raw).map(Some)
}

/// Grade exact captured bytes against typed criteria; exits alone are insufficient.
pub fn verify(cfg: &Config, i: &Intent, packet: &Value) -> Result<Value, String> {
    let terminal_receipt = terminal(cfg, i, packet)?;
    let backend = cfg
        .runs_dir
        .join("jobs")
        .join(i.job["job_id"].as_str().ok_or("backend ID missing")?);
    let raw = context::read(&backend.join("receipt.json"), 1024 * 1024)?;
    let receipt: Value = serde_json::from_slice(&raw).map_err(|e| e.to_string())?;
    let mut criteria = Vec::new();
    for c in &i.criteria {
        match c {
            Criterion::StdoutSha256 {
                description,
                command_id,
                sha256,
            } => {
                let command = receipt["commands"]
                    .as_array()
                    .and_then(|v| v.iter().find(|v| v["id"] == *command_id))
                    .ok_or("criterion command receipt missing")?;
                if command["status"] != "succeeded"
                    || command["exit_code"] != 0
                    || command["capture_complete"] != true
                    || !command["error"].is_null()
                {
                    return Err("criterion has incomplete command evidence".into());
                }
                let dir = context::local(Path::new(
                    command["evidence_dir"]
                        .as_str()
                        .ok_or("criterion evidence directory missing")?,
                ))?;
                if !dir.starts_with(context::local(&backend.join("batch"))?) {
                    return Err("receipt_integrity: command capture escaped backend".into());
                }
                let out = dir.join("stdout.txt");
                let actual = context::digest(&context::read(&out, 32 * 1024 * 1024)?);
                if &actual != sha256 {
                    return Err(format!(
                        "criterion_unmet: {description}; actual stdout sha256={actual}"
                    ));
                }
                criteria.push(json!({"kind":"stdout_sha256","description":description,"command_id":command_id,"evidence":Pin{path:out,sha256:actual},"passed":true}));
            }
        }
    }
    Ok(
        json!({"goal_verified":true,"criteria":criteria,"launch_gates":launch_receipt(cfg,i)?,"child_launch_gates":child_receipts(cfg,i)?,"terminal_receipt":terminal_receipt,"backend_terminal_receipt":Pin{path:backend.join("receipt.json"),sha256:context::digest(&raw)},"backend_job_id":i.job["job_id"],"intent_sha256":store::hash(i)?,"mutation_lineage":super::mutation::lineage(cfg,i)?}),
    )
}

/// A changed memory revision is compatible only when removing this exact
/// predeclared self-produced episode reconstructs the original entire snapshot.
/// This is an in-memory comparison using the canonical graph API, never a write.
pub fn compatible_memory(cfg: &Config, j: &Journal, i: &Intent) -> Result<(), String> {
    use crate::ungrep::acs_graph::MemoryGraph;
    let current = crate::ungrep::memory_context::execute(&i.memory_request)?;
    let initial = i.memory["generation"]
        .as_u64()
        .ok_or("initial memory generation missing")?;
    if current.generation == initial && i.memory["memory_sha256"] == current.memory_sha256 {
        if current.planning_blocked
            || !current.unknown_operations.is_empty()
            || !current.complete_within_requested_scope
            || super::mutation::model_snapshot(i) != current.model_snapshot
            || serde_json::to_value(&current.records).map_err(|e| e.to_string())?
                != i.memory["records"]
            || serde_json::to_value(&current.associations).map_err(|e| e.to_string())?
                != i.memory["associations"]
        {
            return Err("stale_memory: source applicability or mandatory context changed without a store revision".into());
        }
        return Ok(());
    }
    if current.generation != initial.checked_add(1).ok_or("memory generation overflow")? {
        return Err(
            "stale_memory: external revision differs from original or one exact pipeline import"
                .into(),
        );
    }
    let projection = j.project(j.events.len() as u64)?;
    if !projection.goal_verified && !projection.terminal {
        return Err("stale_memory: no finalized self-produced outcome can explain revision".into());
    }
    for outcome in [
        "goal_verified",
        "criterion_failed",
        "process_failed",
        "unknown",
    ] {
        let path = intent_path(cfg, &i.pipeline_id)?
            .with_file_name(format!("capture-intent-{outcome}.json"));
        if !path.exists() {
            continue;
        }
        let capture: Value = serde_json::from_slice(&context::read(&path, 1024 * 1024)?)
            .map_err(|e| e.to_string())?;
        if capture["intent_sha256"] != store::hash(i)?
            || capture["baseline_memory_sha256"] != i.memory["memory_sha256"]
            || capture["baseline_generation"] != initial
        {
            return Err(
                "capture_intent_integrity: original memory/operation binding differs".into(),
            );
        }
        let record: crate::ungrep::memory_records::Record =
            serde_json::from_value(capture["record"].clone()).map_err(|e| e.to_string())?;
        if record.id.to_string() != format!("pipeline-{}-{outcome}", j.job_id)
            || record.task.to_string() != j.job_id
        {
            return Err("capture_intent_integrity: outcome identity differs".into());
        }
        let root = context::local(Path::new(&i.memory_request.base_dir))?;
        let snapshot = root
            .join(".kritic/ungrep-memory")
            .join(format!("{}.json", current.memory_sha256));
        let raw = context::read(&snapshot, 4 * 1024 * 1024)?;
        if context::digest(&raw) != current.memory_sha256 {
            return Err("stale_memory: snapshot changed during recovery check".into());
        }
        let mut restored: crate::ungrep::memory::Snapshot =
            serde_json::from_slice(&raw).map_err(|e| e.to_string())?;
        restored.validate()?;
        if restored.records.get(&record.id) != Some(&record) {
            continue;
        }
        let own_unknown = matches!(
            record.content,
            crate::ungrep::memory_records::Content::Episodic {
                outcome: crate::ungrep::memory_records::Outcome::Unknown,
                ..
            }
        );
        let own = current
            .records
            .iter()
            .find(|selected| selected.record.id == record.id)
            .ok_or("stale_memory: self-produced outcome is absent from bounded reconstruction")?;
        if !matches!(
            own.applicability,
            crate::ungrep::memory_context::Applicability::SourceVerified
        ) && !(own_unknown
            && matches!(
                own.applicability,
                crate::ungrep::memory_context::Applicability::Unknown
            ))
        {
            return Err("stale_memory: self-produced outcome evidence no longer verifies".into());
        }
        let baseline: Vec<_> = current
            .records
            .iter()
            .filter(|selected| selected.record.id != record.id)
            .collect();
        let unknowns_match = current
            .unknown_operations
            .iter()
            .all(|id| own_unknown && Some(id.as_str()) == i.job["job_id"].as_str());
        if !current.complete_within_requested_scope
            || !unknowns_match
            || (!own_unknown && current.planning_blocked)
            || super::mutation::model_snapshot(i) != current.model_snapshot
            || serde_json::to_value(&baseline).map_err(|e| e.to_string())? != i.memory["records"]
            || serde_json::to_value(&current.associations).map_err(|e| e.to_string())?
                != i.memory["associations"]
        {
            return Err(
                "stale_memory: original contextual projection or external evidence changed".into(),
            );
        }
        restored.records.remove(&record.id);
        restored
            .graph
            .prune(&std::collections::BTreeSet::from([record.id.clone()]))
            .map_err(|e| e.to_string())?;
        restored.generation = initial;
        restored.validate()?;
        let original_empty = initial == 0
            && i.memory["memory_sha256"] == context::digest(b"empty-memory-v1")
            && restored.records.is_empty()
            && restored.associations.is_empty()
            && restored.graph.nodes().is_empty()
            && restored.graph.edges().is_empty();
        if original_empty || i.memory["memory_sha256"] == store::hash(&restored)? {
            return Ok(());
        }
    }
    Err("stale_memory: changed store is not the exact predeclared self-produced outcome over the original snapshot".into())
}

/// Project validated terminal outcomes into explicitly enabled project memory.
/// The import is idempotent; this never grants replay authority or profile memory.
pub fn capture(
    cfg: &Config,
    j: &Journal,
    outcome: &str,
    evidence: &Value,
) -> Result<Value, String> {
    let i = load(cfg, j)?;
    if !i.capture_outcomes {
        return Ok(
            json!({"captured":false,"reason":"project outcome capture not enabled in exact execution policy"}),
        );
    }
    let root = context::local(Path::new(&i.memory_request.base_dir))?;
    let parent = root.join(".kritic");
    context::local(&parent)?;
    let authorized = i
        .source
        .interpretation
        .scope
        .write
        .iter()
        .any(|p| context::local(Path::new(p)).is_ok_and(|p| parent.starts_with(p)));
    if !authorized {
        return Err(
            "memory_capture_denied: explicit write scope must cover project .kritic memory roots"
                .into(),
        );
    }
    let policy_path = parent.join("ungrep-memory-policy.json");
    let policy: crate::ungrep::memory::CapturePolicy =
        serde_json::from_slice(&context::read(&policy_path, 65536)?).map_err(|e| e.to_string())?;
    if !policy.capture_enabled || !policy.allowed_scopes.contains(&i.memory_request.scope) {
        return Err("memory_capture_denied: enabled project scope policy required".into());
    }
    let dir = parent.join("pipeline-memory").join(&j.job_id);
    // Check existing ancestors before creating project-owned immutable evidence.
    let mut ancestor = dir.as_path();
    while !ancestor.exists() {
        ancestor = ancestor.parent().ok_or("memory capture ancestor missing")?;
    }
    context::local(ancestor)?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let source = dir.join("source.json");
    let result = dir.join(format!("{outcome}.json"));
    for (path, value) in [
        (
            &source,
            serde_json::to_value(&i.source).map_err(|e| e.to_string())?,
        ),
        (
            &result,
            json!({"pipeline_id":j.job_id,"outcome":outcome,"intent_sha256":store::hash(&i)?,"evidence":evidence,"mutation_lineage":if i.mutation.is_some(){super::mutation::lineage(cfg,&i).ok()}else{None}}),
        ),
    ] {
        if path.exists() {
            let old: Value = serde_json::from_slice(&context::read(path, 1024 * 1024)?)
                .map_err(|e| e.to_string())?;
            if old != value {
                return Err("memory_capture_conflict: immutable outcome differs".into());
            }
        } else {
            store::atomic_json(path, &value)?;
        }
    }
    let binding = |path: &Path| -> Result<Value, String> {
        let bytes = context::read(path, 1024 * 1024)?;
        let relative = path
            .strip_prefix(&root)
            .map_err(|e| e.to_string())?
            .to_string_lossy()
            .replace('\\', "/");
        Ok(json!({"path":relative,"sha256":context::digest(&bytes),"start":0,"end":bytes.len()}))
    };
    let now = chrono::Utc::now().to_rfc3339();
    // Stable source-derived recording time makes interrupted import retries exact.
    let recorded = j
        .events
        .first()
        .map(|e| e.observed_at.as_str())
        .unwrap_or(&now);
    let recorded = chrono::DateTime::parse_from_rfc3339(recorded)
        .map_err(|e| e.to_string())?
        .with_timezone(&chrono::Utc)
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let status = if outcome == "goal_verified" {
        "pass"
    } else if outcome == "unknown" {
        "unknown"
    } else {
        "fail"
    };
    let criteria: Vec<_> = j
        .source
        .interpretation
        .completion_criteria
        .iter()
        .map(|name| Ok(json!({"name":name,"status":status,"evidence":binding(&result)?})))
        .collect::<Result<_, String>>()?;
    let record = json!({"schema_revision":1,"id":format!("pipeline-{}-{outcome}",j.job_id),"project":policy.project,"scope":i.memory_request.scope,"task":j.job_id,"compartment":i.memory_request.compartments.iter().next().ok_or("memory compartment missing")?,"additional_compartments":[],"source_envelope":binding(&source)?,"observed_at":{"availability":"known","utc":recorded},"recorded_at":{"availability":"known","utc":recorded},"provenance":{"origin":{"Engine":{"id":"kritic-pipeline-evidence"}},"sequence":1,"parents":[]},"summary":format!("Pipeline {} terminal {outcome}; effect replay never authorized by memory",j.job_id),"evidence":[binding(&result)?],"preconditions":i.memory_request.current_preconditions,"verified_snapshot":super::mutation::model_snapshot(&i),"external_freshness_required":false,"entities":[],"content":{"kind":"episodic","trace":j.job_id,"operation":i.job["job_id"],"attempt":format!("{}-attempt-1",j.job_id),"action":"Bound once-only durable command plan; inspect pinned intent for exact argv","outcome":outcome,"criteria":criteria}});
    let capture_path =
        intent_path(cfg, &j.job_id)?.with_file_name(format!("capture-intent-{outcome}.json"));
    let capture_intent = json!({"intent_sha256":store::hash(&i)?,"baseline_memory_sha256":i.memory["memory_sha256"],"baseline_generation":i.memory["generation"],"record":record});
    if capture_path.exists() {
        let old: Value = serde_json::from_slice(&context::read(&capture_path, 1024 * 1024)?)
            .map_err(|e| e.to_string())?;
        if old != capture_intent {
            return Err("capture_intent_conflict: immutable episode differs".into());
        }
    } else {
        let raw = serde_json::to_vec(&capture_intent).map_err(|e| e.to_string())?;
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&capture_path)
            .map_err(|e| e.to_string())?;
        f.write_all(&raw)
            .and_then(|_| f.sync_all())
            .map_err(|e| e.to_string())?;
    }
    compatible_memory(cfg, j, &i)?;
    let current = crate::ungrep::memory_context::execute(&i.memory_request)?;
    let request=serde_json::from_value(json!({"base_dir":root,"records":[record],"associations":[],"expected_generation":current.generation})).map_err(|e|e.to_string())?;
    let recovery = i
        .mutation
        .as_ref()
        .and_then(|m| m.plan.memory_lock_recovery.as_ref())
        .map(|p| crate::companions::Pin {
            path: p.path.clone(),
            sha256: p.sha256.clone(),
        });
    let imported = crate::ungrep::memory::import_with_recovery(&request, recovery.as_ref())?;
    Ok(
        json!({"captured":true,"capture_intent":Pin{sha256:context::digest(&context::read(&capture_path,1024*1024)?),path:capture_path},"source":binding(&source)?,"evidence":binding(&result)?,"import":imported,"scope":"project typed ACS memory only"}),
    )
}
