//! Explicit authorized project-memory import over ACS; no operation executor or ambient capture.
use super::{
    Model,
    acs_graph::{Artifact, Edge, Graph, MemoryGraph, Node, Relation},
    hash,
    memory_records::*,
    store,
};
use cognitive_core::Id;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
};

const LIMIT: u64 = 4 * 1024 * 1024;
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CapturePolicy {
    pub schema_revision: u32,
    pub capture_enabled: bool,
    pub project: String,
    pub allowed_scopes: BTreeSet<String>,
    /// Exact immutable user-envelope bindings trusted by the local policy owner.
    pub authority_sources: BTreeSet<Binding>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportRequest {
    pub base_dir: String,
    pub records: Vec<Record>,
    #[serde(default)]
    pub associations: Vec<Association>,
    /// Optimistic generation guard. Required even for initial publication (zero).
    pub expected_generation: u64,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    pub schema_revision: u32,
    pub project: String,
    pub root: String,
    pub generation: u64,
    pub graph: Graph,
    pub records: BTreeMap<Id, Record>,
    pub associations: Vec<Association>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Pointer {
    schema_revision: u32,
    generation: u64,
    sha256: String,
}
#[derive(Debug, Serialize)]
pub struct ImportReport {
    pub generation: u64,
    pub snapshot_sha256: String,
    pub inserted: usize,
    pub idempotent: bool,
    pub effects_executed: usize,
}
pub(crate) fn policy(root: &Path) -> Result<CapturePolicy, String> {
    let path = root.join(".kritic/ungrep-memory-policy.json");
    store::contained(root, &path)?;
    let policy: CapturePolicy =
        serde_json::from_slice(&store::read(&path, 65536)?).map_err(|e| e.to_string())?;
    if policy.schema_revision != 1
        || !policy.capture_enabled
        || policy.project.trim().is_empty()
        || policy.allowed_scopes.is_empty()
        || policy.allowed_scopes.len() > 32
        || policy.authority_sources.len() > 64
    {
        return Err(
            "Project memory requires explicit enabled schema1 capture policy and bounded scopes"
                .into(),
        );
    }
    Ok(policy)
}
pub(crate) fn verify_human_source(
    root: &Path,
    policy: &CapturePolicy,
    record: &Record,
) -> Result<(), String> {
    let Some((text, binding)) = record.human_source() else {
        return Ok(());
    };
    let corrective = matches!(&record.content, Content::Corrective { .. });
    let error = || {
        let kind = if corrective {
            "Correction"
        } else {
            "Human intent"
        };
        format!("{kind} authority/text absent from exact trusted policy binding")
    };
    if !policy.authority_sources.contains(binding) {
        return Err(error());
    }
    let source = binding.read(root)?;
    if corrective && source == text {
        return Ok(());
    }
    if let Content::HumanIntent { occurrence, .. } = &record.content
        && binding.start == 0
        && let Ok(event) = serde_json::from_str::<serde_json::Value>(&source)
        && event["hook_event_name"] == "UserPromptSubmit"
        && let Some(native) = crate::continuity::CodexHookOccurrence::from_focus_receipt(&event)
        && native.turn == occurrence.turn
        && native.matches(&occurrence.thread, occurrence.actor.as_deref())
        && event["focus_scope"]["project"] == record.project
        && event["focus_scope"]["task"].as_str() == Some(record.task.as_str())
        && event["cwd"]
            .as_str()
            .and_then(|value| Path::new(value).canonicalize().ok())
            .is_some_and(|cwd| cwd.starts_with(root))
        && event["prompt"].as_str() == Some(text)
    {
        return Ok(());
    }
    Err(error())
}

fn node(record: &Record) -> Result<Node, String> {
    Ok(Node {
        id: record.id.clone(),
        compartment: record.compartment.clone(),
        canonical_key: format!("memory-{}", hash(record.id.as_str().as_bytes())),
        summary: record.summary.clone(),
        artifact: Artifact::Section {
            artifact: record.source_envelope.path.clone(),
            section: record.id.to_string(),
            body: serde_json::to_string(record).map_err(|e| e.to_string())?,
        },
        tags: BTreeSet::from(["typed-memory-v1".into()]),
        provenance: BTreeSet::from([record.provenance.clone()]),
        embedding: None,
        sequence: record.provenance.sequence,
    })
}
pub(crate) fn allowed(record: &Record, policy: &CapturePolicy) -> bool {
    record.project == policy.project && policy.allowed_scopes.contains(&record.scope)
}
impl Snapshot {
    fn empty(root: &Path, project: String) -> Self {
        Self {
            schema_revision: 1,
            project,
            root: root.to_string_lossy().into_owned(),
            generation: 0,
            graph: Graph::default(),
            records: BTreeMap::new(),
            associations: Vec::new(),
        }
    }
    pub fn validate(&self) -> Result<(), String> {
        if self.schema_revision != 1
            || self.records.len() > 2048
            || self.associations.len() > 4096
            || self.records.len() != self.graph.nodes().len()
        {
            return Err("Invalid memory snapshot schema/cardinality".into());
        }
        self.graph.validate().map_err(|e| e.to_string())?;
        for (id, r) in &self.records {
            r.validate()?;
            if id != &r.id
                || r.project != self.project
                || self.graph.nodes().get(id) != Some(&node(r)?)
            {
                return Err("Memory record/ACS node binding mismatch".into());
            }
            match &r.content {
                Content::Corrective { supersedes, .. } => {
                    for target in supersedes {
                        let old = self
                            .records
                            .get(target)
                            .ok_or("Correction target missing")?;
                        if old.scope != r.scope || old.id == r.id {
                            return Err("Correction scope mismatch or self correction".into());
                        }
                    }
                }
                Content::Procedural {
                    verified_episode, ..
                } => {
                    let prior = self
                        .records
                        .get(verified_episode)
                        .ok_or("Procedure requires verified source episode")?;
                    if prior.scope != r.scope
                        || !matches!(
                            prior.content,
                            Content::Episodic {
                                outcome: Outcome::GoalVerified,
                                ..
                            }
                        )
                        || prior.preconditions != r.preconditions
                    {
                        return Err("Procedure requires goal-verified episode with identical scope/preconditions".into());
                    }
                }
                _ => {}
            }
        }
        for a in &self.associations {
            let from = self
                .records
                .get(&a.from)
                .ok_or("Memory association source missing")?;
            let to = self
                .records
                .get(&a.to)
                .ok_or("Memory association target missing")?;
            if from.scope != to.scope
                || a.from == a.to
                || a.explanation.trim().is_empty()
                || a.explanation.len() > 2000
            {
                return Err(
                    "Memory association requires same scope, distinct endpoints and explanation"
                        .into(),
                );
            }
            if a.kind == AssociationKind::CorrectedBy
                && !matches!(&to.content,Content::Corrective{supersedes,..} if supersedes.contains(&from.id))
            {
                return Err(
                    "corrected_by must point from superseded interpretation to exact correction"
                        .into(),
                );
            }
            if a.kind == AssociationKind::CausalHypothesis
                && (a.basis != AnnotationBasis::Inferred
                    || !matches!(to.content, Content::Hypothesis { .. }))
            {
                return Err(
                    "Causal association must remain inferred and point to a testable hypothesis"
                        .into(),
                );
            }
        }
        let mut pending: BTreeMap<Id, usize> =
            self.records.keys().map(|id| (id.clone(), 0)).collect();
        let mut corrections = BTreeMap::<Id, Vec<Id>>::new();
        for a in self
            .associations
            .iter()
            .filter(|a| a.kind == AssociationKind::CorrectedBy)
        {
            *pending.entry(a.to.clone()).or_default() += 1;
            corrections
                .entry(a.from.clone())
                .or_default()
                .push(a.to.clone());
        }
        let mut ready: Vec<_> = pending
            .iter()
            .filter(|(_, n)| **n == 0)
            .map(|(id, _)| id.clone())
            .collect();
        let mut count = 0;
        while let Some(id) = ready.pop() {
            count += 1;
            if let Some(next) = corrections.get(&id) {
                for to in next {
                    if let Some(n) = pending.get_mut(to) {
                        *n -= 1;
                        if *n == 0 {
                            ready.push(to.clone());
                        }
                    }
                }
            }
        }
        if count != pending.len() {
            return Err("Cyclic correction supersession has no current interpretation".into());
        }
        Ok(())
    }
}
fn directory(root: &Path) -> Result<PathBuf, String> {
    let d = root.join(".kritic/ungrep-memory");
    store::contained(root, &d)?;
    Ok(d)
}
pub(crate) fn load(root: &Path, policy: &CapturePolicy) -> Result<(Snapshot, String), String> {
    let d = directory(root)?;
    let pointer = d.join("current.json");
    store::contained(root, &pointer)?;
    if !pointer.exists() {
        return Ok((
            Snapshot::empty(root, policy.project.clone()),
            hash(b"empty-memory-v1"),
        ));
    }
    let p: Pointer =
        serde_json::from_slice(&store::read(&pointer, 4096)?).map_err(|e| e.to_string())?;
    if p.schema_revision != 1
        || p.sha256.len() != 64
        || !p.sha256.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err("Invalid memory snapshot pointer".into());
    }
    let path = d.join(format!("{}.json", p.sha256));
    store::contained(root, &path)?;
    let bytes = store::read(&path, LIMIT)?;
    if hash(&bytes) != p.sha256 {
        return Err("Memory snapshot hash mismatch".into());
    }
    let snapshot: Snapshot = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    snapshot.validate()?;
    if snapshot.generation != p.generation
        || snapshot.root != root.to_string_lossy()
        || snapshot.project != policy.project
    {
        return Err("Memory snapshot generation/root/project mismatch".into());
    }
    Ok((snapshot, p.sha256))
}
fn publish(root: &Path, snapshot: &Snapshot) -> Result<String, String> {
    let d = directory(root)?;
    let bytes = serde_json::to_vec(snapshot).map_err(|e| e.to_string())?;
    if bytes.len() as u64 > LIMIT {
        return Err("Memory snapshot exceeds 4MiB; narrow project memory allocation".into());
    }
    let digest = hash(&bytes);
    let path = d.join(format!("{digest}.json"));
    // An interrupted immutable-file write cannot become current. Preserve any partial evidence.
    match OpenOptions::new().write(true).create_new(true).open(&path) {
        Ok(mut file) => file
            .write_all(&bytes)
            .and_then(|()| file.sync_all())
            .map_err(|e| e.to_string())?,
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            if store::read(&path, LIMIT)? != bytes {
                return Err("Conflicting pending memory snapshot; preserve and reconcile".into());
            }
        }
        Err(e) => return Err(e.to_string()),
    }
    let pointer = Pointer {
        schema_revision: 1,
        generation: snapshot.generation,
        sha256: digest.clone(),
    };
    let mut tmp = tempfile::NamedTempFile::new_in(&d).map_err(|e| e.to_string())?;
    tmp.write_all(&serde_json::to_vec(&pointer).map_err(|e| e.to_string())?)
        .and_then(|()| tmp.as_file().sync_all())
        .map_err(|e| e.to_string())?;
    tmp.persist(d.join("current.json"))
        .map_err(|e| e.to_string())?;
    Ok(digest)
}
fn check_compartments(record: &Record, model: &Model) -> Result<(), String> {
    for id in std::iter::once(&record.compartment).chain(&record.additional_compartments) {
        if !model.report.compartments.iter().any(|c| &c.id == id) {
            return Err(format!(
                "Memory compartment absent from current source model: {id}"
            ));
        }
    }
    if record
        .verified_snapshot
        .as_ref()
        .is_some_and(|s| s != &model.snapshot)
    {
        return Err("Memory import verified_snapshot differs from current verified model".into());
    }
    Ok(())
}
pub fn import(request: &ImportRequest) -> Result<ImportReport, String> {
    import_with_recovery(request, None)
}
/// Optional exact controller terminal receipt for a legacy create_new marker.
/// The enabled policy must trust the entire receipt as an authority binding.
/// No marker is deleted or renamed, and supplied terminality is cooperative.
pub fn import_with_recovery(
    request: &ImportRequest,
    recovery: Option<&crate::companions::Pin>,
) -> Result<ImportReport, String> {
    if request.records.is_empty() || request.records.len() > 64 || request.associations.len() > 128
    {
        return Err("Memory import requires 1..64 records and <=128 associations".into());
    }
    let root = Path::new(&request.base_dir)
        .canonicalize()
        .map_err(|e| e.to_string())?;
    let policy = policy(&root)?;
    let model = store::verified_model(&request.base_dir)?;
    let d = directory(&root)?;
    fs::create_dir_all(&d).map_err(|e| e.to_string())?;
    let legacy = d.join("writer.lock");
    if legacy.exists() {
        store::contained(&root, &legacy)?;
        let marker = store::read(&legacy, 4096)?;
        let receipt=recovery.ok_or("Memory legacy writer marker requires explicit bound terminal reconciliation; no lock stealing")?;
        let raw = receipt.read()?;
        let receipt_path = receipt.path.canonicalize().map_err(|e| e.to_string())?;
        let relative = receipt_path
            .strip_prefix(&root)
            .map_err(|_| "Memory lock recovery authority must be project owned")?
            .to_string_lossy()
            .replace('\\', "/");
        let authority = Binding {
            path: relative,
            sha256: hash(&raw),
            start: 0,
            end: raw.len(),
        };
        if !policy.authority_sources.contains(&authority) {
            return Err(
                "Memory lock recovery receipt is not trusted by exact project policy".into(),
            );
        }
        let value: serde_json::Value = serde_json::from_slice(&raw).map_err(|e| e.to_string())?;
        if value["schema_revision"] != 1
            || value["terminal"] != true
            || value["legacy_marker_sha256"] != hash(&marker)
            || value["writer_identity"]
                .as_str()
                .is_none_or(|s| s.trim().is_empty())
            || value["reason"].as_str().is_none_or(|s| s.trim().is_empty())
        {
            return Err("Memory lock recovery requires exact legacy marker and supplied known-terminal writer evidence".into());
        }
    }
    let lockpath = d.join("writer-v2.lock");
    store::contained(&root, &lockpath)?;
    if let Ok(meta) = fs::symlink_metadata(&lockpath) {
        if meta.file_type().is_symlink() {
            return Err("Memory writer lock is a symlink".into());
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if meta.file_attributes() & 0x400 != 0 {
                return Err("Memory writer lock is a reparse point".into());
            }
        }
    }
    let lockfile = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(&lockpath)
        .map_err(|e| format!("Memory writer lock unavailable: {e}"))?;
    lockfile
        .try_lock()
        .map_err(|e| format!("Memory writer busy: {e}"))?;
    let (mut next, old_hash) = load(&root, &policy)?;
    if request.expected_generation != next.generation {
        return Err(
            "Memory generation changed; inspect before retry; never replay unknown effects".into(),
        );
    }
    let mut inserted = 0;
    for r in &request.records {
        r.validate()?;
        if !allowed(r, &policy) {
            return Err("Memory capture scope/project denied by policy".into());
        }
        if let Some(old) = next.records.get(&r.id) {
            if old != r {
                return Err(format!("Conflicting immutable memory ID: {}", r.id));
            }
            continue;
        }
        check_compartments(r, &model)?;
        for binding in r.bindings() {
            binding.read(&root)?;
        }
        verify_human_source(&root, &policy, r)?;
        next.graph.insert(node(r)?).map_err(|e| e.to_string())?;
        next.records.insert(r.id.clone(), r.clone());
        inserted += 1;
    }
    for a in &request.associations {
        if next.associations.contains(a) {
            continue;
        }
        a.evidence.read(&root)?;
        next.associations.push(a.clone());
        let from = next
            .records
            .get(&a.from)
            .ok_or("Association source missing")?;
        let relation = match a.kind {
            AssociationKind::Contradicts => Relation::Contradicts,
            AssociationKind::CorrectedBy => Relation::DerivedFrom,
            _ => Relation::Related,
        };
        next.graph
            .link(Edge {
                from: a.from.clone(),
                to: a.to.clone(),
                relation,
                provenance: from.provenance.clone(),
            })
            .map_err(|e| e.to_string())?;
    }
    // Corrections always create directed typed associations; caller cannot omit the overlay.
    let corrections: Vec<_> = next
        .records
        .values()
        .filter_map(|r| {
            if let Content::Corrective {
                supersedes,
                authority,
                ..
            } = &r.content
            {
                Some((r.id.clone(), supersedes.clone(), authority.clone()))
            } else {
                None
            }
        })
        .collect();
    for (to, targets, evidence) in corrections {
        for from in targets {
            if !next
                .associations
                .iter()
                .any(|a| a.from == from && a.to == to && a.kind == AssociationKind::CorrectedBy)
            {
                next.associations.push(Association {
                    from: from.clone(),
                    to: to.clone(),
                    kind: AssociationKind::CorrectedBy,
                    basis: AnnotationBasis::ExplicitSource,
                    evidence: evidence.clone(),
                    explanation: "Exact user correction supersedes this interpretation".into(),
                });
                let provenance = next
                    .records
                    .get(&to)
                    .ok_or("Correction missing")?
                    .provenance
                    .clone();
                next.graph
                    .link(Edge {
                        from,
                        to: to.clone(),
                        relation: Relation::DerivedFrom,
                        provenance,
                    })
                    .map_err(|e| e.to_string())?;
            }
        }
    }
    next.validate()?;
    let (old, _) = load(&root, &policy)?;
    if next.records == old.records && next.associations == old.associations {
        return Ok(ImportReport {
            generation: next.generation,
            snapshot_sha256: old_hash,
            inserted: 0,
            idempotent: true,
            effects_executed: 0,
        });
    }
    next.generation = next
        .generation
        .checked_add(1)
        .ok_or("Memory generation overflow")?;
    let digest = publish(&root, &next)?;
    Ok(ImportReport {
        generation: next.generation,
        snapshot_sha256: digest,
        inserted,
        idempotent: false,
        effects_executed: 0,
    })
}
