//! Ungrep maintains evidence-backed responsibility beliefs; it does not retrieve code.
pub mod acs_graph;
pub mod context;
pub mod continuity;
pub(crate) mod extract;
mod infer;
pub mod memory;
pub mod memory_context;
pub mod memory_records;
mod mind;
mod relationship_resolver;
pub mod relationships;
mod research;
mod store;
mod style;
pub mod trace;
mod types;
use crate::kev::Decider;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};
pub use types::*;

pub(crate) fn hash(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Inputs to the snapshot ID shared by publication and mutation planning.
pub(crate) struct SnapshotInputs<'a> {
    pub config_hash: &'a str,
    pub catalog_hash: &'a str,
    pub source_inventory: &'a BTreeMap<String, String>,
    pub previous_snapshot: Option<&'a str>,
    pub sequence: u64,
    pub use_kev: bool,
    pub rebaseline_reason: Option<&'a str>,
}

impl SnapshotInputs<'_> {
    pub(crate) fn id(&self) -> String {
        // Preserve the on-disk identity format, including inventory key ordering.
        let sources: Vec<_> = self.source_inventory.iter().collect();
        hash(
            format!(
                "{}:{}:{}:{}:{sources:?}:{:?}:{}:{}:{:?}",
                store::EXTRACTOR,
                store::ANALYSIS_REVISION,
                self.config_hash,
                self.catalog_hash,
                self.previous_snapshot,
                self.sequence,
                self.use_kev,
                self.rebaseline_reason
            )
            .as_bytes(),
        )
    }
}

struct Prepared {
    storage: store::Storage,
    manifest: Manifest,
    model: Model,
    observations: Vec<Observation>,
    noop: bool,
}

fn validate(m: &Manifest) -> Result<(), String> {
    if !(128..=50000).contains(&m.max_observations) {
        return Err("Ungrep max_observations must be 128..50000 (default 20000); use an explicit bounded corpus".into());
    }
    if !(1024..=1024 * 1024).contains(&m.max_file_bytes) {
        return Err(
            "Ungrep max_file_bytes must be 1024..1048576; total corpus remains capped at 4 MiB"
                .into(),
        );
    }
    if m.version != 1
        || m.corpus.is_empty()
        || m.corpus.len() > 32
        || m.layers.len() > 32
        || m.resources.len() > 64
    {
        return Err("Ungrep manifest version must be 1 with 1..32 corpus paths, <=32 layers and <=64 resources".into());
    }
    if !(2..=100).contains(&m.min_support)
        || !m.confidence_threshold.is_finite()
        || !(0.5..=1.0).contains(&m.confidence_threshold)
    {
        return Err(
            "Ungrep min_support must be 2..100; confidence_threshold must be 0.5..1".into(),
        );
    }
    let mut ids = BTreeSet::new();
    for l in &m.layers {
        if l.id.is_empty() || l.id.len() > 64 || !ids.insert(&l.id) || l.paths.is_empty() {
            return Err("Ungrep layers require unique nonempty IDs and paths".into());
        }
        for p in &l.paths {
            store::relative(p.trim_end_matches('/'))?;
        }
    }
    for boundary in &m.forbidden_dependencies {
        if !ids.contains(&boundary.from) || !ids.contains(&boundary.to) {
            return Err("Ungrep dependency rule references unknown layer".into());
        }
    }
    let mut resources = BTreeSet::new();
    for r in &m.resources {
        if r.id.is_empty()
            || r.id.len() > 64
            || !resources.insert(&r.id)
            || r.label.is_empty()
            || r.label.len() > 160
            || r.writer_functions.is_empty() && r.state_types.is_empty()
        {
            return Err("Ungrep resources require unique IDs, labels and concrete writer_functions/state_types".into());
        }
        if r.allowed_layers.iter().any(|l| !ids.contains(l)) {
            return Err("Ungrep resource references unknown layer".into());
        }
        if r.writer_functions.iter().chain(&r.state_types).any(|p| {
            p.len() > 256
                || !p
                    .split("::")
                    .all(|s| !s.is_empty() && s.chars().all(|c| c.is_alphanumeric() || c == '_'))
        }) {
            return Err("Ungrep bindings must be exact Rust paths, not patterns".into());
        }
    }
    Ok(())
}
fn prepare(request: &Request, research: research::Validated) -> Result<Prepared, String> {
    let root = PathBuf::from(&request.base_dir)
        .canonicalize()
        .map_err(|e| format!("Ungrep base_dir: {e}"))?;
    if !root.is_dir() {
        return Err("Ungrep base_dir must be a directory".into());
    }
    let config = request
        .config_path
        .as_deref()
        .unwrap_or(".kritic/ungrep.toml");
    store::relative(config)?;
    let config_path = root.join(config);
    store::contained(&root, &config_path)?;
    let bytes=store::read(&config_path,65536).map_err(|e|format!("{e}; create explicit corpus/layer/resource bindings using docs/ungrep.md or examples/ungrep"))?;
    let mut manifest: Manifest =
        toml::from_str(std::str::from_utf8(&bytes).map_err(|e| e.to_string())?)
            .map_err(|e| format!("Ungrep manifest: {e}"))?;
    validate(&manifest)?;
    if request
        .rebaseline_reason
        .as_ref()
        .is_some_and(|s| s.trim().is_empty() || s.len() > 1000)
    {
        return Err("Ungrep rebaseline_reason must contain 1..1000 characters".into());
    }
    let config_hash = hash(&bytes);
    let mut coverage = Coverage {
        complete: true,
        observations_complete: true,
        ..Coverage::default()
    };
    let paths = store::collect(&root, &manifest, &mut coverage)?;
    let mut sources = BTreeMap::new();
    let mut remaining = store::MAX_BYTES;
    for path in paths {
        let bytes = store::read(&path, remaining.min(manifest.max_file_bytes))?;
        remaining = remaining.saturating_sub(bytes.len() as u64);
        let name = path
            .strip_prefix(&root)
            .map_err(|e| e.to_string())?
            .to_string_lossy()
            .replace('\\', "/");
        let matches = manifest
            .layers
            .iter()
            .filter(|l| {
                l.paths.iter().any(|p| {
                    name == p.trim_end_matches('/')
                        || name.starts_with(&format!("{}/", p.trim_end_matches('/')))
                })
            })
            .count();
        if matches > 1 {
            return Err(format!(
                "Ungrep file has overlapping layer declarations: {name}"
            ));
        }
        if matches == 0 {
            coverage.gaps.push(format!(
                "No declared layer for {name}; layer findings unavailable"
            ));
        }
        let text = String::from_utf8(bytes.clone())
            .map_err(|e| format!("Ungrep source {name} is not UTF-8: {e}"))?;
        sources.insert(name, (hash(&bytes), text));
    }
    research.sources(&root, &config_hash, &sources)?;
    let storage = store::Storage::open(&root)?;
    if storage
        .previous
        .as_ref()
        .is_some_and(|p| p.config_hash != config_hash)
        && request.rebaseline_reason.is_none()
    {
        return Err("Ungrep manifest changed; review its semantics and supply rebaseline_reason explicitly. Previous snapshots retained.".into());
    }
    coverage.files = sources.len();
    let same = storage.previous.as_ref().is_some_and(|old| {
        store::current_analysis(old)
            && old.research.as_ref() == Some(&research.binding)
            && old.config_hash == config_hash
            && old.files.len() == sources.len()
            && sources
                .iter()
                .all(|(p, (h, _))| old.files.get(p).is_some_and(|f| &f.sha256 == h))
    });
    if same
        && coverage.complete
        && storage.previous.as_ref().is_some_and(|m| {
            m.report.coverage.complete && m.classification_requested == request.use_kev
        })
        && request.rebaseline_reason.is_none()
    {
        let mut model = storage
            .previous
            .as_ref()
            .ok_or("Ungrep previous model disappeared")?
            .clone();
        model.report.coverage.reused_files = coverage.files;
        model.report.coverage.parsed_files = 0;
        model.report.coverage.reused_compartments = model.report.compartments.len();
        model.report.new_contradictions.clear();
        return Ok(Prepared {
            storage,
            manifest,
            model,
            observations: Vec::new(),
            noop: true,
        });
    }
    let mut parsed = Vec::new();
    for (path, (_, source)) in &sources {
        if path.ends_with(".md") {
            coverage.parsed_files += 1;
            continue;
        }
        match syn::parse_file(source) {
            Ok(ast) => {
                coverage.parsed_files += 1;
                parsed.push((path.clone(), ast));
            }
            Err(e) => {
                coverage.complete = false;
                coverage.unanalysed_files.push(path.clone());
                coverage.gaps.push(format!(
                    "{path}: parse failed: {e}; old observations retracted"
                ));
            }
        }
    }
    let catalog = extract::Catalog::build(&parsed)?;
    let catalog_hash = hash(&serde_json::to_vec(&catalog).map_err(|e| e.to_string())?);
    let mut files = BTreeMap::new();
    for (path, ast) in &parsed {
        let (sha, source) = &sources[path];
        let cached = storage
            .previous
            .as_ref()
            .filter(|old| {
                store::current_analysis(old)
                    && old.config_hash == config_hash
                    && old.catalog_hash == catalog_hash
            })
            .and_then(|old| old.files.get(path))
            .filter(|f| &f.sha256 == sha);
        let file = if let Some(file) = cached {
            coverage.reused_files += 1;
            file.clone()
        } else {
            extract::extract(path, sha, source, ast, &catalog)
        };
        files.insert(path.clone(), file);
    }
    for (path, (sha, source)) in sources.iter().filter(|(p, _)| p.ends_with(".md")) {
        let cached = storage
            .previous
            .as_ref()
            .filter(|old| store::current_analysis(old) && old.config_hash == config_hash)
            .and_then(|old| old.files.get(path))
            .filter(|f| &f.sha256 == sha);
        let file = if let Some(file) = cached {
            coverage.reused_files += 1;
            file.clone()
        } else {
            style::markdown(path, sha, source)
        };
        files.insert(path.clone(), file);
    }
    let observations: Vec<_> = files
        .values()
        .flat_map(|f| f.observations.clone())
        .collect();
    let mut inferred_resources = Vec::new();
    if manifest.automatic_state_ownership {
        let mut inferred: BTreeMap<String, Resource> = storage
            .previous
            .as_ref()
            .filter(|m| m.config_hash == config_hash)
            .into_iter()
            .flat_map(|m| m.inferred_resources.clone())
            .map(|r| (r.id.clone(), r))
            .collect();
        for target in observations
            .iter()
            .filter(|o| o.kind == ObservationKind::StateWrite && !o.conditional && !o.test_only)
            .filter_map(|o| o.target.as_ref())
            .filter(|t| t.starts_with("crate::"))
        {
            if manifest
                .resources
                .iter()
                .any(|r| r.state_types.contains(target))
            {
                continue;
            }
            let id = format!("observed-state-{}", &hash(target.as_bytes())[..16]);
            inferred.entry(id.clone()).or_insert_with(|| Resource {
                id,
                label: format!("writes to declared state type {target}"),
                concept: Concept::Ownership,
                writer_functions: Vec::new(),
                state_types: vec![target.clone()],
                allowed_layers: Vec::new(),
            });
        }
        inferred_resources = inferred.into_values().collect();
        manifest.resources.extend(inferred_resources.clone());
    }
    if observations.len() > manifest.max_observations {
        return Err(format!(
            "Ungrep observation budget exceeded ({} > {}); narrow corpus or explicitly set max_observations up to 50000; source/model byte limits still apply",
            observations.len(),
            manifest.max_observations
        ));
    }
    coverage.observations = observations.len();
    coverage.unresolved_calls = observations
        .iter()
        .filter(|o| o.kind == ObservationKind::Call && o.target.is_none())
        .count();
    for (path, file) in &files {
        if !file.observations_complete {
            coverage.observations_complete = false;
            coverage.unanalysed_files.push(path.clone());
        }
        coverage.gaps.extend(file.gaps.clone());
    }
    coverage.observations_complete &= coverage.complete;
    let uncertain_files: BTreeSet<_> = coverage.unanalysed_files.iter().cloned().collect();
    coverage.gaps.sort();
    coverage.gaps.dedup();
    coverage.gaps.truncate(128);
    if request.rebaseline_reason.is_some() && !coverage.complete {
        return Err(
            "Ungrep cannot accept a baseline with failed/unsupported source coverage".into(),
        );
    }
    let previous = storage.previous.as_ref();
    let bootstrap = previous.is_none_or(|m| m.baseline_snapshot.is_none())
        || request.rebaseline_reason.is_some();
    let compartments = mind::discover(
        &files,
        &root.to_string_lossy(),
        previous.map(|p| &p.report.repository_mind),
    );
    let mut proposed = infer::beliefs(&manifest, &observations);
    mind::scope_beliefs(&mut proposed, &observations, &compartments);
    let styles = style::beliefs(
        &compartments,
        &observations,
        manifest.min_support,
        manifest.confidence_threshold,
    );
    proposed.extend(styles.clone());
    let baseline = if bootstrap && coverage.complete {
        proposed.clone()
    } else {
        previous.map(|m| m.baseline.clone()).unwrap_or_default()
    };
    let baseline_edges = if bootstrap && coverage.complete {
        infer::edges(&observations)
    } else {
        previous
            .map(|m| m.baseline_edges.clone())
            .unwrap_or_default()
    };
    let current_writes: Vec<_> = observations
        .iter()
        .filter(|o| o.kind == ObservationKind::StateWrite && !o.conditional && !o.test_only)
        .filter_map(|o| Some((o.owner.clone(), o.target.clone()?)))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let baseline_writes = if bootstrap && coverage.complete {
        current_writes
    } else {
        previous
            .map(|m| m.baseline_writes.clone())
            .unwrap_or_default()
    };
    let (mut beliefs, mut drift) = infer::review(
        &manifest,
        &observations,
        &baseline,
        &baseline_edges,
        !bootstrap,
    );
    // Placement can evolve without changing an accepted responsibility's identity.
    for belief in &mut beliefs {
        let homes: BTreeSet<_> = observations
            .iter()
            .filter(|o| belief.supporting_evidence.contains(&o.id))
            .filter_map(|o| mind::membership(&compartments, &o.file))
            .collect();
        if homes.len() == 1 {
            belief.compartment = homes.into_iter().next().unwrap_or_default().into();
        } else {
            coverage.gaps.push(format!(
                "Accepted ownership scope unverified for {}; historical placement retained",
                belief.id
            ));
        }
    }
    let (style_beliefs, style_findings) = style::review(&baseline, &styles, &observations);
    beliefs.extend(style_beliefs);
    drift.extend(style_findings);
    if !bootstrap {
        drift.extend(mind::boundary_findings(
            &compartments,
            &observations,
            &baseline_writes,
            &baseline_edges,
        ));
    }
    for mut belief in proposed {
        if !beliefs.iter().any(|b| {
            b.id == belief.id
                || (!belief.resource.starts_with("style:")
                    && b.resource == belief.resource
                    && b.owner == belief.owner)
        }) {
            belief.status = "new_pattern_not_baseline".into();
            beliefs.push(belief);
        }
    }
    let mut grouped: BTreeMap<String, Finding> = BTreeMap::new();
    for finding in drift {
        let key = hash(
            format!(
                "{}:{:?}:{}:{:?}",
                finding.kind, finding.belief_id, finding.title, finding.compartment
            )
            .as_bytes(),
        );
        if let Some(existing) = grouped.get_mut(&key) {
            existing.evidence.extend(finding.evidence);
            existing.evidence.sort();
            existing.evidence.dedup();
        } else {
            grouped.insert(key, finding);
        }
    }
    let mut drift: Vec<_> = grouped.into_values().collect();
    let priority = |kind: &str| match kind {
        "ownership_violation"
        | "cross_boundary_write"
        | "responsibility_leak"
        | "duplicate_ownership" => 0,
        "layer_boundary_violation" | "continuity_violation" => 1,
        _ => 2,
    };
    drift.sort_by(|a, b| {
        priority(&a.kind)
            .cmp(&priority(&b.kind))
            .then(b.confidence.total_cmp(&a.confidence))
            .then(a.id.cmp(&b.id))
    });
    let sequence = previous.map_or(1, |m| m.report.repository_mind.sequence + 1);
    let source_inventory = sources
        .into_iter()
        .map(|(path, (sha256, _))| (path, sha256))
        .collect();
    let snapshot = SnapshotInputs {
        config_hash: &config_hash,
        catalog_hash: &catalog_hash,
        source_inventory: &source_inventory,
        previous_snapshot: previous.map(|m| m.snapshot.as_str()),
        sequence,
        use_kev: request.use_kev,
        rebaseline_reason: request.rebaseline_reason.as_deref(),
    }
    .id();
    let (repository_mind, new_contradictions) = mind::build(
        mind::Revision {
            root: &root.to_string_lossy(),
            snapshot: &snapshot,
            sequence,
        },
        compartments,
        &beliefs,
        &mut drift,
        &observations,
        previous.map(|p| &p.report.repository_mind),
        &uncertain_files,
    )?;
    coverage.reused_compartments = previous.map_or(0, |p| {
        repository_mind
            .compartments
            .iter()
            .filter(|c| {
                p.report
                    .repository_mind
                    .compartments
                    .iter()
                    .any(|old| old == *c)
            })
            .count()
    });
    let baseline_snapshot = if bootstrap && coverage.complete {
        Some(snapshot.clone())
    } else {
        previous.and_then(|m| m.baseline_snapshot.clone())
    };
    let report=Report{tool:"architecture_critic".into(),advisory:true,approval_effect:"none".into(),snapshot:snapshot.clone(),previous_snapshot:previous.map(|m|m.snapshot.clone()),baseline_snapshot:baseline_snapshot.clone(),
        beliefs,compartments:repository_mind.compartments.clone(),compartment_confidence:repository_mind.compartments.iter().map(|c|(c.id.to_string(),c.confidence)).collect(),
        new_contradictions,boundary_violations:drift.iter().filter(|f|matches!(f.kind.as_str(),"layer_boundary_violation"|"cross_layer_dependency"|"cross_boundary_write"|"unexpected_dependency")).cloned().collect(),repository_mind,
        top_contradictions:drift.iter().take(10).cloned().collect(),architectural_drift:drift,coverage,classification_gaps:Vec::new(),model_dir:storage.directory.to_string_lossy().into(),
        full_result:storage.directory.join("snapshots").join(&snapshot).join("architecture_report.json").to_string_lossy().into(),confidence_basis:"Resource evidence strength = distinct supporting functions / (distinct functions writing that specific resource + 1). Style strength = local pattern frequency. Neither is a calibrated probability. Contradictions use accepted baseline strength; unrelated resources do not enter the denominator.".into(),omitted:BTreeMap::new()};
    let model = Model {
        analysis_revision: store::ANALYSIS_REVISION,
        version: 1,
        extractor: store::EXTRACTOR.into(),
        root: root.to_string_lossy().into(),
        config_hash,
        manifest_path: config.into(),
        catalog_hash,
        snapshot,
        baseline_snapshot,
        baseline,
        baseline_edges,
        baseline_writes,
        files,
        source_inventory,
        research: Some(research.binding),
        classifications: Vec::new(),
        classification_requested: request.use_kev,
        inferred_resources,
        report,
    };
    Ok(Prepared {
        storage,
        manifest,
        model,
        observations,
        noop: false,
    })
}

pub async fn execute<D: Decider>(request: Request, decider: &D) -> Result<Report, String> {
    execute_with_home(request, decider, &crate::config::Config::load().home).await
}
async fn execute_with_home<D: Decider>(
    request: Request,
    decider: &D,
    home: &std::path::Path,
) -> Result<Report, String> {
    execute_research(request, decider, home, None).await
}

/// Explicit immutable research override; manifest and historical authority remain unchanged.
pub async fn execute_research<D: Decider>(
    request: Request,
    decider: &D,
    home: &std::path::Path,
    plan: Option<&crate::companions::Pin>,
) -> Result<Report, String> {
    execute_research_checkpoint(request, decider, home, plan, None).await
}
/// Durable candidate-byte commitment before publication, owned by the caller's
/// admitted controller. This is not an authentication or source-truth shortcut.
pub(crate) struct PublicationCheckpoint {
    pub path: PathBuf,
    pub binding_sha256: String,
}
pub(crate) async fn execute_research_checkpoint<D: Decider>(
    request: Request,
    decider: &D,
    home: &std::path::Path,
    plan: Option<&crate::companions::Pin>,
    checkpoint: Option<PublicationCheckpoint>,
) -> Result<Report, String> {
    let research = if let Some(plan) = plan {
        research::load_with_plan(&request, home, Some(plan)).await?
    } else {
        research::load(&request, home).await?
    };
    let copied = request.clone();
    let mut p = crate::telemetry::spawn_blocking(move || prepare(&copied, research))
        .await
        .map_err(|e| format!("Ungrep extractor worker: {e}"))??;
    if p.noop {
        return Ok(p.model.report);
    }
    classify(&mut p, &request, decider).await;
    crate::telemetry::stage(
        "ungrep",
        "complete",
        &serde_json::json!({"rows":p.observations.len(),"count":p.model.report.architectural_drift.len()}),
    );
    crate::telemetry::spawn_blocking(move || {
        research::recheck(p.model.research.as_ref())?;
        if let Some(checkpoint)=checkpoint {
            let bytes=serde_json::to_vec(&p.model).map_err(|e|e.to_string())?;
            let index=relationships::Index::build(&p.model,p.storage.relationships.as_ref())?;
            let index=serde_json::to_vec(&index).map_err(|e|e.to_string())?;
            let value=serde_json::json!({"binding_sha256":checkpoint.binding_sha256,"snapshot":p.model.snapshot,"model_sha256":hash(&bytes),"relationship_index_sha256":hash(&index),"previous_snapshot":p.model.report.previous_snapshot});
            if checkpoint.path.exists(){let old:serde_json::Value=serde_json::from_slice(&std::fs::read(&checkpoint.path).map_err(|e|e.to_string())?).map_err(|e|e.to_string())?;
                if old!=value{return Err("Ungrep publication candidate commitment conflict".into());}
            }else{crate::jobs::store::atomic_json(&checkpoint.path,&value)?;}
        }
        p.storage.commit(&p.model)?;
        Ok(p.model.report)
    })
    .await
    .map_err(|e| format!("Ungrep model worker: {e}"))?
}

async fn classify<D: Decider>(p: &mut Prepared, r: &Request, d: &D) {
    let mut annotated = BTreeMap::new();
    if r.use_kev {
        let spec =
            match crate::spec::load(include_str!("../../specs/architecture_observation.json")) {
                Ok(s) => s,
                Err(e) => {
                    p.model
                        .report
                        .classification_gaps
                        .push(format!("Kev classification spec: {e:?}"));
                    return;
                }
            };
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(20);
        for o in p.observations.iter().take(32) {
            let state=match spec.state(&[("observation",serde_json::json!({"id":o.id,"kind":o.kind,"owner":o.owner,"target":o.target,"test_only":o.test_only}).to_string())]){Ok(s)=>s,Err(e)=>{p.model.report.classification_gaps.push(e);break;}};
            match tokio::time::timeout_at(deadline, d.decide(&state, &spec.wire())).await {
                Ok(Ok(answer)) => {
                    if let Some(a) = answer.answers.get("concept").filter(|a| {
                        a.value.is_finite()
                            && (0.0..=1.0).contains(&a.value)
                            && a.confidence.is_finite()
                            && (0.0..=1.0).contains(&a.confidence)
                    }) {
                        if let Some(concept) = a.choice.as_ref().and_then(|c| {
                            serde_json::from_value::<Concept>(serde_json::Value::String(c.clone()))
                                .ok()
                        }) {
                            let choices = [
                                Concept::Ownership,
                                Concept::Dependency,
                                Concept::Coordination,
                                Concept::Presentation,
                                Concept::Persistence,
                                Concept::BusinessLogic,
                                Concept::Security,
                                Concept::TestOnly,
                                Concept::Utility,
                            ]
                            .into_iter()
                            .map(|c| {
                                let key = serde_json::to_value(c)
                                    .expect("enum serialization")
                                    .as_str()
                                    .expect("string enum")
                                    .to_string();
                                (
                                    cognitive_core::Id::new(key)
                                        .expect("fixed classifier identifier"),
                                    format!("{c:?}"),
                                )
                            })
                            .collect();
                            let contract = cognitive_core::CognitiveRequest {
                                purpose: cognitive_core::CognitivePurpose::Classify,
                                context: o.id.clone(),
                                choices,
                            };
                            let response = cognitive_core::CognitiveResponse {
                                choice: cognitive_core::Id::new(
                                    a.choice.clone().unwrap_or_default(),
                                )
                                .expect("validated concept identifier"),
                                confidence: a.confidence,
                            };
                            if contract
                                .validate()
                                .and_then(|()| response.validate(&contract))
                                .is_err()
                            {
                                p.model.report.classification_gaps.push(
                                    "ACS classification contract rejected model annotation".into(),
                                );
                                continue;
                            }
                            annotated.insert(
                                o.id.clone(),
                                Classification {
                                    observation_id: o.id.clone(),
                                    concept,
                                    score: a.value,
                                    confidence: Some(a.confidence),
                                    source: format!(
                                        "kev:{}",
                                        d.model_identity()
                                            .unwrap_or_else(|| "unverified-model".into())
                                    ),
                                },
                            );
                        } else {
                            p.model
                                .report
                                .classification_gaps
                                .push("Kev returned invalid concept; observation unchanged".into());
                        }
                    } else {
                        p.model.report.classification_gaps.push(
                            "Kev classification missing/invalid score; observation unchanged"
                                .into(),
                        );
                    }
                }
                Ok(Err(e)) => {
                    p.model
                        .report
                        .classification_gaps
                        .push(format!("Kev unavailable: {e}"));
                    break;
                }
                Err(_) => {
                    p.model.report.classification_gaps.push("Kev classification deadline exceeded (20s); remote cancellation unconfirmed".into());
                    break;
                }
            }
        }
        if p.observations.len() > 32 {
            p.model.report.classification_gaps.push("Kev annotations limited to 32 observations per run; deterministic annotations retained for the remainder".into());
        }
    }
    for o in &p.observations {
        let concept = if o.test_only {
            Concept::TestOnly
        } else {
            match o.kind {
                ObservationKind::ModuleImport => Concept::Dependency,
                ObservationKind::StateWrite => Concept::Ownership,
                ObservationKind::Serialize
                | ObservationKind::Deserialize
                | ObservationKind::FilesystemAccess
                | ObservationKind::DatabaseAccess => Concept::Persistence,
                ObservationKind::UiAction => Concept::Presentation,
                ObservationKind::NetworkAccess => Concept::Coordination,
                _ => p
                    .manifest
                    .resources
                    .iter()
                    .find(|r| {
                        o.target
                            .as_ref()
                            .is_some_and(|t| r.writer_functions.contains(t))
                    })
                    .map_or(Concept::Utility, |r| r.concept),
            }
        };
        p.model
            .classifications
            .push(annotated.remove(&o.id).unwrap_or_else(|| Classification {
                observation_id: o.id.clone(),
                concept,
                score: 1.0,
                confidence: None,
                source: "deterministic_syntax_or_declared_binding".into(),
            }));
    }
}

#[cfg(test)]
mod tests;

/// Compact client view; immutable full model/report retain all evidence and history.
pub fn compact(mut r: Report) -> Report {
    let cap = |name: &str, len: usize, limit: usize, omitted: &mut BTreeMap<String, usize>| {
        if len > limit {
            omitted.insert(name.into(), len - limit);
        }
    };
    cap("beliefs", r.beliefs.len(), 16, &mut r.omitted);
    r.beliefs.truncate(16);
    for b in &mut r.beliefs {
        b.supporting_evidence.truncate(4);
        b.contradictory_evidence.truncate(4);
    }
    r.compartments.sort_by(|a, b| {
        b.contradictions
            .len()
            .cmp(&a.contradictions.len())
            .then(b.beliefs.len().cmp(&a.beliefs.len()))
            .then(a.name.cmp(&b.name))
    });
    cap("compartments", r.compartments.len(), 16, &mut r.omitted);
    r.compartments.truncate(16);
    for c in &mut r.compartments {
        c.members.truncate(8);
        c.observations.truncate(4);
        c.beliefs.truncate(4);
        c.contradictions.truncate(4);
        c.predecessors.truncate(4);
    }
    r.compartment_confidence
        .retain(|id, _| r.compartments.iter().any(|c| c.id.as_str() == id));
    cap("drift", r.architectural_drift.len(), 10, &mut r.omitted);
    r.architectural_drift.truncate(10);
    r.boundary_violations.truncate(10);
    r.new_contradictions.truncate(10);
    for f in r
        .architectural_drift
        .iter_mut()
        .chain(&mut r.top_contradictions)
        .chain(&mut r.boundary_violations)
    {
        f.evidence.truncate(4);
    }
    for c in &mut r.new_contradictions {
        c.observation_ids.truncate(4);
        c.evidence_snapshots.truncate(2);
    }
    r.repository_mind.compartments = r.compartments.clone();
    cap(
        "contradiction_history",
        r.repository_mind.contradiction_history.len(),
        10,
        &mut r.omitted,
    );
    r.repository_mind.contradiction_history.truncate(10);
    for c in &mut r.repository_mind.contradiction_history {
        c.observation_ids.truncate(4);
        c.evidence_snapshots.truncate(2);
    }
    r.repository_mind.boundaries.truncate(10);
    for b in &mut r.repository_mind.boundaries {
        b.observation_ids.truncate(4);
    }
    cap("coverage_gaps", r.coverage.gaps.len(), 16, &mut r.omitted);
    r.coverage.gaps.truncate(16);
    r.classification_gaps.truncate(8);
    r
}

/// Read exact manifest corpus without claiming model freshness. Mutation controllers
/// must compare the entire returned inventory to an explicitly admitted revision.
pub fn source_inventory(
    root: &std::path::Path,
    manifest_path: &str,
) -> Result<BTreeMap<String, String>, String> {
    store::relative(manifest_path)?;
    store::contained(root, &root.join(manifest_path))?;
    let raw = store::read(&root.join(manifest_path), 65536)?;
    let manifest: Manifest = toml::from_str(std::str::from_utf8(&raw).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    validate(&manifest)?;
    let mut coverage = Coverage {
        complete: true,
        ..Coverage::default()
    };
    let paths = store::collect(root, &manifest, &mut coverage)?;
    if !coverage.complete {
        return Err("mutation_inventory_incomplete".into());
    }
    let mut inventory = BTreeMap::new();
    let mut remaining = store::MAX_BYTES;
    for path in paths {
        let raw = store::read(&path, remaining.min(manifest.max_file_bytes))?;
        remaining = remaining.saturating_sub(raw.len() as u64);
        inventory.insert(
            path.strip_prefix(root)
                .map_err(|e| e.to_string())?
                .to_string_lossy()
                .replace('\\', "/"),
            hash(&raw),
        );
    }
    Ok(inventory)
}
/// Existing verifier remains the authority for consumers outside mutation reconciliation.
pub fn verified_model(base_dir: &str) -> Result<Model, String> {
    store::verified_model(base_dir)
}
