//! Bounded, read-only Rust function reuse review and planning evidence.
mod evidence;
mod model;

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const MAX_REQUEST_BYTES: usize = 32 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Contract {
    pub purpose: String,
    pub signature: String,
    pub inputs: String,
    pub defaults: String,
    pub output: String,
    pub errors: String,
    pub effects_and_ownership: String,
    pub call_example: String,
    /// Existing construction cases that actually need the same API. An empty list is valid.
    pub variants: Vec<String>,
}

impl Contract {
    fn validate(&self) -> Result<(), String> {
        let fields = [
            &self.purpose,
            &self.signature,
            &self.inputs,
            &self.defaults,
            &self.output,
            &self.errors,
            &self.effects_and_ownership,
            &self.call_example,
        ];
        if self.variants.len() > 6
            || fields
                .into_iter()
                .chain(&self.variants)
                .any(|text| text.trim().is_empty() || text.len() > 512)
        {
            return Err(
                "builder contract fields require 1-512 bytes and at most six variants".into(),
            );
        }
        syn::parse_str::<syn::Signature>(&self.signature)
            .map_err(|e| format!("proposed builder signature: {e}"))?;
        Ok(())
    }
}

/// Optional repository-owned location and existing constructor examples.
#[derive(Debug, Default, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Convention {
    pub owner: String,
    pub format: String,
    #[serde(default)]
    pub examples: Vec<String>,
}

impl Convention {
    pub(crate) fn validate(&self) -> Result<(), String> {
        if self.owner.trim().is_empty()
            || self.owner.len() > 512
            || self.format.trim().is_empty()
            || self.format.len() > 1024
            || self.examples.len() > 8
            || self
                .examples
                .iter()
                .any(|ex| ex.is_empty() || ex.len() > 512)
        {
            return Err("invalid repository builder owner, format, or examples".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum Review {
    BeforeEdit { contract: Box<Contract> },
    StagedDiff,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub base_dir: PathBuf,
    /// Literal repository-relative source files or directories.
    pub corpus: Vec<String>,
    pub goal: String,
    pub review: Review,
    #[serde(default)]
    pub use_local_model: bool,
}

impl Request {
    fn validate(&self) -> Result<(), String> {
        if !self.base_dir.is_absolute() || self.goal.trim().is_empty() || self.goal.len() > 2048 {
            return Err(
                "builder review requires an absolute worktree root and a goal of 1-2048 bytes"
                    .into(),
            );
        }
        if let Review::BeforeEdit { contract } = &self.review {
            contract.validate()?;
        }
        Ok(())
    }

    fn staged(&self) -> bool {
        matches!(self.review, Review::StagedDiff)
    }
}

pub fn schema() -> Value {
    json!({"builder_critic_version":1,"request":schemars::schema_for!(Request)})
}

/// A compact report with exact source locators and review coverage.
pub async fn execute(cfg: &crate::config::Config, request: Request) -> Result<Value, String> {
    request.validate()?;
    let local_model = request.use_local_model;
    let reviewed_request = request.clone();
    let mut analysis = crate::telemetry::spawn_blocking(move || analyze(&reviewed_request))
        .await
        .map_err(|e| format!("builder analysis worker: {e}"))??;
    if local_model {
        analysis.report["semantic"] = model::review(cfg, analysis.packet).await;
        let current = crate::telemetry::spawn_blocking(move || {
            snapshot(&request, &BTreeSet::new()).map(|s| s.sha256)
        })
        .await
        .map_err(|e| format!("builder source recheck worker: {e}"))??;
        if analysis.report["snapshot_sha256"] != current {
            return Err("stale_builder_source: selected source changed during local review".into());
        }
    }
    Ok(analysis.report)
}

struct Analysis {
    report: Value,
    packet: Option<Value>,
    dependencies: SourceDependencies,
    snapshot_sha256: String,
}

fn analyze(request: &Request) -> Result<Analysis, String> {
    let absent = BTreeSet::new();
    let current = snapshot(request, &absent)?;
    let convention = current.policy.as_ref().and_then(|p| p.builder.as_ref());
    let (mut report, packet) = evidence::review(request, &current.sources, convention)?;
    // A concurrent Git/index or working-tree change voids the evidence.
    if snapshot(request, &absent)?.sha256 != current.sha256 {
        return Err("stale_builder_source: selected source changed during review".into());
    }
    report["snapshot_sha256"] = json!(current.sha256);
    report["source_snapshot"] = json!(if request.staged() {
        "git_index"
    } else {
        "tracked_worktree"
    });
    report["semantic"] = json!({"status":"not_requested"});
    Ok(Analysis {
        report,
        packet,
        dependencies: current.dependencies,
        snapshot_sha256: current.sha256,
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SourceDependencies {
    policy_sha256: String,
    files: BTreeMap<String, String>,
}

struct Snapshot {
    policy: Option<crate::repository::RepositoryPolicy>,
    sources: crate::commit_policy::BuilderSources,
    dependencies: SourceDependencies,
    sha256: String,
}

fn encoded_hash(value: &impl Serialize) -> Result<String, String> {
    serde_json::to_vec(value)
        .map(|bytes| crate::ungrep::hash(&bytes))
        .map_err(|e| e.to_string())
}

fn snapshot(request: &Request, expected_absent: &BTreeSet<String>) -> Result<Snapshot, String> {
    let policy = crate::repository::load_optional(&request.base_dir, request.staged())?;
    let exclusions = policy
        .as_ref()
        .map_or(&[][..], |p| p.source_excludes.as_slice());
    let sources = crate::commit_policy::builder_sources(
        &request.base_dir,
        request.staged(),
        &request.corpus,
        exclusions,
        expected_absent,
    )?;
    let dependencies = SourceDependencies {
        policy_sha256: encoded_hash(&policy)?,
        files: sources
            .files
            .iter()
            .map(|(path, text)| (path.clone(), crate::ungrep::hash(text.as_bytes())))
            .collect(),
    };
    let sha256 = encoded_hash(&(
        &request.corpus,
        request.staged(),
        &dependencies,
        &sources.staged_edits,
        &sources.gaps,
        sources.excluded,
    ))?;
    Ok(Snapshot {
        policy,
        sources,
        dependencies,
        sha256,
    })
}

/// The existing mutation planner has already replayed the reviewed effects
/// through the child boundary. Both maps use exact path and byte digests.
pub(crate) struct SourceTransition<'a> {
    pub baseline: &'a BTreeMap<String, String>,
    pub expected: &'a BTreeMap<String, String>,
}

/// Operator-selected contract and corpus required by pipeline policy.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RequiredReview {
    pub corpus: Vec<String>,
    pub contract: Contract,
}

/// Created inside the execution planner from tracked sources and the policy-owned
/// contract. Deserializing this value does not create dispatch authority.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlanningReceipt {
    request: Request,
    snapshot_sha256: String,
    request_sha256: String,
    dependencies: SourceDependencies,
    pub report: Value,
}

impl RequiredReview {
    pub(crate) fn create(&self, base: &Path, goal: &str) -> Result<PlanningReceipt, String> {
        let request = Request {
            base_dir: base.to_path_buf(),
            corpus: self.corpus.clone(),
            goal: goal.into(),
            review: Review::BeforeEdit {
                contract: Box::new(self.contract.clone()),
            },
            use_local_model: false,
        };
        request.validate()?;
        let analysis = analyze(&request)?;
        if analysis.report["coverage"]["inventory_complete"] != true {
            return Err("builder_review_required: selected source inventory is incomplete".into());
        }
        Ok(PlanningReceipt {
            request_sha256: encoded_hash(&request)?,
            request,
            snapshot_sha256: analysis.snapshot_sha256,
            dependencies: analysis.dependencies,
            report: analysis.report,
        })
    }
}

impl PlanningReceipt {
    pub(crate) fn recheck(
        &self,
        goal: &str,
        transition: Option<SourceTransition<'_>>,
    ) -> Result<(), String> {
        if self.request.goal != goal
            || encoded_hash(&self.request)? != self.request_sha256
            || self.report["snapshot_sha256"] != self.snapshot_sha256
        {
            return Err("builder_receipt_integrity: plan and builder request differ".into());
        }
        let mut expected = self.dependencies.files.clone();
        let mut permitted_absent = BTreeSet::new();
        if let Some(change) = &transition {
            for (path, pinned) in &self.dependencies.files {
                let before = change.baseline.get(path);
                let after = change.expected.get(path);
                if before == after {
                    continue;
                }
                if before != Some(pinned) {
                    return Err(format!(
                        "builder_mutation_baseline: ACS and builder preimages differ for {path}"
                    ));
                }
                match after {
                    Some(sha) => {
                        expected.insert(path.clone(), sha.clone());
                    }
                    None => {
                        expected.remove(path);
                        permitted_absent.insert(path.clone());
                    }
                }
            }
        }
        let current = snapshot(&self.request, &permitted_absent)?;
        if let Some(change) = &transition {
            // A source addition may be outside Git until staged. If it has
            // entered the tracked view, only an admitted ACS addition may
            // expand the builder's source-dependency set.
            for (path, sha) in &current.dependencies.files {
                if !self.dependencies.files.contains_key(path)
                    && !change.baseline.contains_key(path)
                    && change.expected.get(path) == Some(sha)
                {
                    expected.insert(path.clone(), sha.clone());
                }
            }
        }
        if !current.sources.gaps.is_empty()
            || current.dependencies.policy_sha256 != self.dependencies.policy_sha256
            || current.dependencies.files != expected
            || transition.is_none() && current.sha256 != self.snapshot_sha256
        {
            return Err("stale_builder_source: selected source differs from planning receipt or admitted source transition".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
