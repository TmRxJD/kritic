//! Exact, explicitly authorized corpus transitions; never an edit executor.
use super::{
    context::{self, Pin, Policy, Receipt},
    execution::Intent,
    intake::Submit,
    journal::Journal,
};
use crate::{
    config::Config,
    jobs::{self, store},
    kev::{Decider, Decision, Question},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::io::Write;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Effect {
    pub path: String,
    pub before: Option<String>,
    pub after: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    pub command_id: String,
    pub writes: Vec<Effect>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    pub steps: Vec<Step>,
    pub research_plan: Pin,
    #[serde(default)]
    pub memory_lock_recovery: Option<Pin>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    pub plan: Plan,
    pub root: PathBuf,
    pub original_model: Pin,
    pub manifest: Pin,
    pub manifest_relative: String,
    pub inventory: BTreeMap<String, String>,
    pub preimages: Vec<Pin>,
    pub expected_snapshot: String,
}
fn state(cfg: &Config, i: &Intent, name: &str) -> Result<PathBuf, String> {
    Ok(super::journal::directory(cfg, &i.pipeline_id)?.join(name))
}
fn pin(path: PathBuf) -> Result<Pin, String> {
    Ok(Pin {
        sha256: context::digest(&context::read(&path, 32 * 1024 * 1024)?),
        path,
    })
}
fn immutable(path: &Path, value: &Value) -> Result<(), String> {
    if path.exists() {
        let old: Value = serde_json::from_slice(&context::read(path, 1024 * 1024)?)
            .map_err(|e| e.to_string())?;
        if old != *value {
            return Err("mutation_evidence_conflict: immutable checkpoint differs".into());
        }
    } else {
        store::atomic_json(path, value)?;
    }
    Ok(())
}
fn valid_hash(h: &str) -> bool {
    h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit())
}
fn apply(map: &mut BTreeMap<String, String>, step: &Step) -> Result<(), String> {
    for e in &step.writes {
        if map.get(&e.path) != e.before.as_ref() {
            return Err(format!("mutation_preimage_mismatch: {}", e.path));
        }
        match &e.after {
            Some(h) => {
                map.insert(e.path.clone(), h.clone());
            }
            None => {
                map.remove(&e.path);
            }
        }
    }
    Ok(())
}
pub fn prepare(
    cfg: &Config,
    s: &Submit,
    p: &Policy,
    j: &Journal,
    job: &jobs::Plan,
    plan: Plan,
) -> Result<Binding, String> {
    if job.batch.concurrency != 1 || plan.steps.is_empty() || plan.steps.len() > 16 {
        return Err("mutation_requires_serial_bounded_steps".into());
    }
    for pair in job.batch.commands.windows(2) {
        if !pair[1].depends_on.contains(&pair[0].id) {
            return Err("mutation_requires_ordered_child_dependencies".into());
        }
    }
    let root = context::local(&p.root)?;
    let c = j.context.as_ref().ok_or("context_missing")?;
    let original_model = pin(root
        .join(".kritic/ungrep/snapshots")
        .join(&c.snapshot)
        .join("model.json"))?;
    let model: crate::ungrep::Model =
        serde_json::from_slice(&context::read(&original_model.path, 32 * 1024 * 1024)?)
            .map_err(|e| e.to_string())?;
    let manifest = pin(root.join(&model.manifest_path))?;
    let mut expected = model.source_inventory.clone();
    let mut ids = BTreeSet::new();
    let mut count = 0;
    let mut preimages = Vec::new();
    let mut captured = BTreeSet::new();
    for step in &plan.steps {
        if !ids.insert(&step.command_id)
            || step.writes.is_empty()
            || !job.batch.commands.iter().any(|c| c.id == step.command_id)
        {
            return Err("mutation_invalid_step".into());
        }
    }
    // Apply in launch order rather than trusting caller step order.
    for command in &job.batch.commands {
        if let Some(step) = plan.steps.iter().find(|s| s.command_id == command.id) {
            let mut paths = BTreeSet::new();
            for e in &step.writes {
                count += 1;
                if count > 64
                    || e.path.is_empty()
                    || e.path.contains('\\')
                    || e.path
                        .split('/')
                        .any(|p| p.is_empty() || p == "." || p == "..")
                    || !e.path.ends_with(".rs")
                    || !paths.insert(&e.path)
                    || e.before == e.after
                    || e.before.iter().chain(&e.after).any(|h| !valid_hash(h))
                {
                    return Err("mutation_invalid_effect".into());
                }
                let path = root.join(&e.path);
                let parent = context::local(path.parent().ok_or("mutation parent missing")?)?;
                if !parent.starts_with(&root)
                    || !s.interpretation.scope.write.iter().any(|w| {
                        let w = Path::new(w);
                        context::local(w).is_ok_and(|w| path == w || parent.starts_with(w))
                            || (!w.exists()
                                && w.file_name() == path.file_name()
                                && w.parent()
                                    .is_some_and(|p| context::local(p).is_ok_and(|p| p == parent)))
                    })
                {
                    return Err("mutation_write_scope_denied".into());
                }
                if captured.insert(e.path.clone())
                    && let Some(h) = model.source_inventory.get(&e.path)
                {
                    let raw = context::read(&path, 512 * 1024)?;
                    if context::digest(&raw) != *h {
                        return Err("mutation_stale_preimage".into());
                    }
                    let pre = super::journal::directory(cfg, &s.job_id)?.join(format!(
                        "preimage-{}.bin",
                        context::digest(e.path.as_bytes())
                    ));
                    if pre.exists() {
                        if context::read(&pre, 512 * 1024)? != raw {
                            return Err("mutation_preimage_conflict".into());
                        }
                    } else {
                        let mut file = std::fs::OpenOptions::new()
                            .write(true)
                            .create_new(true)
                            .open(&pre)
                            .map_err(|e| e.to_string())?;
                        file.write_all(&raw)
                            .and_then(|_| file.sync_all())
                            .map_err(|e| e.to_string())?;
                    }
                    preimages.push(pin(pre)?);
                }
            }
            apply(&mut expected, step)?;
        }
    }
    plan.research_plan.verify()?;
    if expected == model.source_inventory {
        return Err("mutation_requires_final_source_change".into());
    }
    let sequence = model.report.repository_mind.sequence + 1;
    let pairs: Vec<_> = expected.iter().collect();
    let expected_snapshot = context::digest(
        format!(
            "{}:{}:{:?}:{:?}:{sequence}:false:{:?}",
            model.config_hash,
            model.catalog_hash,
            pairs,
            Some(model.snapshot.as_str()),
            Option::<String>::None
        )
        .as_bytes(),
    );
    Ok(Binding {
        plan,
        root,
        original_model,
        manifest,
        manifest_relative: model.manifest_path,
        inventory: model.source_inventory,
        preimages,
        expected_snapshot,
    })
}
impl Binding {
    pub fn expected(
        &self,
        i: &Intent,
        child: Option<&str>,
    ) -> Result<BTreeMap<String, String>, String> {
        let mut expected = self.inventory.clone();
        let mut found = child.is_none();
        for command in i.job["batch"]["commands"]
            .as_array()
            .ok_or("commands missing")?
        {
            let id = command["id"].as_str().ok_or("child missing")?;
            if Some(id) == child {
                found = true;
                break;
            }
            if let Some(step) = self.plan.steps.iter().find(|s| s.command_id == id) {
                apply(&mut expected, step)?;
            }
        }
        if !found {
            return Err("mutation_unknown_child".into());
        }
        Ok(expected)
    }
    pub fn controls(&self, i: &Intent) -> Result<(), String> {
        self.original_model.verify()?;
        self.manifest.verify()?;
        self.plan.research_plan.verify()?;
        if let Some(recovery) = &self.plan.memory_lock_recovery {
            recovery.verify()?;
        }
        for p in &self.preimages {
            p.verify()?;
        }
        let changed: BTreeSet<_> = self
            .plan
            .steps
            .iter()
            .flat_map(|s| &s.writes)
            .map(|e| self.root.join(&e.path))
            .collect();
        for p in &i.dependencies {
            if !changed.iter().any(|path| {
                path == &p.path
                    || (path.exists() && context::local(path).ok() == context::local(&p.path).ok())
            }) {
                p.verify()?;
            }
        }
        Ok(())
    }
    pub fn check(&self, i: &Intent, child: Option<&str>) -> Result<(), String> {
        self.controls(i)?;
        let expected = self.expected(i, child)?;
        super::execution::recheck_builder(
            i,
            Some(crate::builder::SourceTransition {
                baseline: &self.inventory,
                expected: &expected,
            }),
        )?;
        if crate::ungrep::source_inventory(&self.root, &self.manifest_relative)? != expected {
            return Err("mutation_effect_mismatch: actual corpus differs from admitted intermediate revision".into());
        }
        Ok(())
    }
}
/// Between mutation children the old source context is historical. Verify the raw
/// memory revision directly; never pretend the old model is currently applicable.
pub fn before_child(i: &Intent, child: Option<&str>) -> Result<(), String> {
    let Some(m) = &i.mutation else {
        return super::execution::recheck(i);
    };
    m.check(i, child)?;
    let policy = crate::ungrep::memory::policy(&m.root)?;
    let (snapshot, sha) = crate::ungrep::memory::load(&m.root, &policy)?;
    if i.memory["generation"] != snapshot.generation || i.memory["memory_sha256"] != sha {
        return Err("stale_memory: mutation launch baseline changed".into());
    }
    Ok(())
}
struct NoModels;
impl Decider for NoModels {
    async fn decide(&self, _: &Value, _: &BTreeMap<String, Question>) -> Result<Decision, String> {
        Err("mutation refresh never authorizes model inference".into())
    }
}
fn post_receipt(cfg: &Config, i: &Intent) -> Result<Option<Receipt>, String> {
    let path = state(cfg, i, "mutation-refresh.json")?;
    if !path.exists() {
        return Ok(None);
    }
    let v: Value =
        serde_json::from_slice(&context::read(&path, 1024 * 1024)?).map_err(|e| e.to_string())?;
    if v["intent_sha256"] != store::hash(i)? {
        return Err("mutation_refresh_integrity".into());
    }
    let c: Receipt =
        serde_json::from_value(v["after_context"].clone()).map_err(|e| e.to_string())?;
    for p in &c.dependency_pins {
        p.verify()?;
    }
    let pointer: Pin = serde_json::from_value(v["pointer"].clone()).map_err(|e| e.to_string())?;
    pointer.verify()?;
    let candidate: Pin =
        serde_json::from_value(v["candidate"].clone()).map_err(|e| e.to_string())?;
    candidate.verify()?;
    if Some(c.snapshot.as_str()) != i.mutation.as_ref().map(|m| m.expected_snapshot.as_str()) {
        return Err("mutation_refresh_snapshot_mismatch".into());
    }
    Ok(Some(c))
}
pub fn model_snapshot(i: &Intent) -> String {
    i.mutation.as_ref().map_or_else(
        || {
            i.memory["model_snapshot"]
                .as_str()
                .unwrap_or_default()
                .to_owned()
        },
        |m| m.expected_snapshot.clone(),
    )
}
pub fn lineage(cfg: &Config, i: &Intent) -> Result<Value, String> {
    if i.mutation.is_none() {
        return Ok(Value::Null);
    }
    let c = post_receipt(cfg, i)?.ok_or("mutation_refresh_pending")?;
    Ok(
        json!({"before_context":i.context_sha256,"before_model":i.memory["model_snapshot"],"after_context":c.sha256,"after_model":c.snapshot,"refresh":pin(state(cfg,i,"mutation-refresh.json")?)?}),
    )
}
/// Runs only after known terminal command completion, with live current authority.
/// A durable refresh intent permits recovery of the exact expected publication;
/// another model or memory revision is never adopted.
pub async fn refresh(cfg: &Config, j: &Journal, i: &Intent) -> Result<(), String> {
    let Some(m) = &i.mutation else { return Ok(()) };
    m.check(i, None)?;
    if post_receipt(cfg, i)?.is_some() {
        return Ok(());
    }
    super::execution::authority(i, "refresh_research_acs").await?;
    let observed = observe(i, None, &super::journal::directory(cfg, &i.pipeline_id)?)?;
    immutable(&state(cfg, i, "mutation-source-after.json")?, &observed)?;
    let path = state(cfg, i, "mutation-refresh-intent.json")?;
    let intent = json!({"intent_sha256":store::hash(i)?,"before_model":m.original_model,"before_context":j.context,"after_inventory":m.expected(i,None)?,"research_plan":m.plan.research_plan,"expected_snapshot":m.expected_snapshot});
    immutable(&path, &intent)?;
    let pointer = m.root.join(".kritic/ungrep/current.json");
    let current: Value =
        serde_json::from_slice(&context::read(&pointer, 4096)?).map_err(|e| e.to_string())?;
    if current["snapshot"] == j.context.as_ref().ok_or("context_missing")?.snapshot {
        crate::ungrep::execute_research_checkpoint(
            crate::ungrep::Request {
                base_dir: m.root.to_string_lossy().into(),
                config_path: Some(m.manifest_relative.clone()),
                rebaseline_reason: None,
                use_kev: false,
            },
            &NoModels,
            &cfg.home,
            Some(&crate::companions::Pin {
                path: m.plan.research_plan.path.clone(),
                sha256: m.plan.research_plan.sha256.clone(),
            }),
            Some(crate::ungrep::PublicationCheckpoint {
                path: state(cfg, i, "mutation-model-candidate.json")?,
                binding_sha256: store::hash(i)?,
            }),
        )
        .await?;
    }
    let candidate: Value = serde_json::from_slice(&context::read(
        &state(cfg, i, "mutation-model-candidate.json")?,
        4096,
    )?)
    .map_err(|e| e.to_string())?;
    let actual: Value =
        serde_json::from_slice(&context::read(&pointer, 4096)?).map_err(|e| e.to_string())?;
    if candidate["binding_sha256"] != store::hash(i)?
        || candidate["snapshot"] != m.expected_snapshot
        || candidate["model_sha256"] != actual["model_sha256"]
        || candidate["relationship_index_sha256"] != actual["relationship_index_sha256"]
    {
        return Err("mutation_refresh_uncommitted_or_foreign_model".into());
    }
    let model = crate::ungrep::verified_model(&m.root.to_string_lossy())?;
    if model.snapshot != m.expected_snapshot
        || model.source_inventory != m.expected(i, None)?
        || model.report.previous_snapshot.as_deref()
            != Some(&j.context.as_ref().ok_or("context_missing")?.snapshot)
        || model.research.as_ref().is_none_or(|r| {
            r.plan.sha256 != m.plan.research_plan.sha256 || r.plan.path != m.plan.research_plan.path
        })
    {
        return Err("mutation_refresh_foreign_publication".into());
    }
    let (p, pin_policy) = context::policy(cfg, &i.source)?;
    let after = context::reconstruct(&i.source, &p, pin_policy, &NoModels).await?;
    m.check(i, None)?;
    immutable(
        &state(cfg, i, "mutation-refresh.json")?,
        &json!({"intent_sha256":store::hash(i)?,"before_context":j.context,"after_context":after,"pointer":pin(pointer)?,"before_inventory":m.inventory,"after_inventory":model.source_inventory,"research_plan":m.plan.research_plan,"candidate":pin(state(cfg,i,"mutation-model-candidate.json")?)?}),
    )
}

/// Retain observed source bytes at each admitted intermediate/final revision.
/// Expected hashes alone are never presented as observed source evidence.
pub fn observe(i: &Intent, child: Option<&str>, directory: &Path) -> Result<Value, String> {
    let Some(m) = &i.mutation else {
        return Ok(Value::Null);
    };
    m.check(i, child)?;
    let expected = m.expected(i, child)?;
    let changed: BTreeSet<_> = m
        .plan
        .steps
        .iter()
        .flat_map(|s| &s.writes)
        .map(|e| e.path.as_str())
        .collect();
    let mut sources = Vec::new();
    for relative in changed {
        if let Some(hash) = expected.get(relative) {
            let raw = context::read(&m.root.join(relative), 512 * 1024)?;
            if context::digest(&raw) != *hash {
                return Err("mutation_observation_drift".into());
            }
            let path = directory.join(format!(
                "mutation-source-{}.bin",
                context::digest(relative.as_bytes())
            ));
            if path.exists() {
                if context::read(&path, 512 * 1024)? != raw {
                    return Err("mutation_observation_conflict".into());
                }
            } else {
                let mut f = std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&path)
                    .map_err(|e| e.to_string())?;
                f.write_all(&raw)
                    .and_then(|_| f.sync_all())
                    .map_err(|e| e.to_string())?;
            }
            sources.push(json!({"source_path":relative,"artifact":pin(path)?}));
        }
    }
    m.check(i, child)?;
    Ok(json!({"inventory":expected,"sources":sources,"intent_sha256":store::hash(i)?}))
}
pub fn verify_observation(
    i: &Intent,
    child: &str,
    directory: &Path,
    value: &Value,
) -> Result<(), String> {
    let Some(m) = &i.mutation else {
        if value.is_null() {
            return Ok(());
        }
        return Err("mutation_observation_unexpected".into());
    };
    let expected = m.expected(i, Some(child))?;
    if value["inventory"] != json!(expected) || value["intent_sha256"] != store::hash(i)? {
        return Err("mutation_observation_binding_mismatch".into());
    }
    let changed: BTreeSet<_> = m
        .plan
        .steps
        .iter()
        .flat_map(|s| &s.writes)
        .filter_map(|e| expected.contains_key(&e.path).then_some(e.path.as_str()))
        .collect();
    let mut observed = BTreeSet::new();
    for v in value["sources"]
        .as_array()
        .ok_or("mutation_observation_missing")?
    {
        let relative = v["source_path"]
            .as_str()
            .ok_or("mutation_observation_path_missing")?;
        let p: Pin = serde_json::from_value(v["artifact"].clone()).map_err(|e| e.to_string())?;
        let wanted = directory.join(format!(
            "mutation-source-{}.bin",
            context::digest(relative.as_bytes())
        ));
        if !changed.contains(relative)
            || !observed.insert(relative)
            || p.path != wanted
            || expected.get(relative) != Some(&p.sha256)
        {
            return Err("mutation_observation_artifact_mismatch".into());
        }
        p.verify()?;
    }
    if observed != changed {
        return Err("mutation_observation_coverage_mismatch".into());
    }
    Ok(())
}
