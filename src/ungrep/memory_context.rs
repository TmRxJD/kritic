//! Bounded explicit-scope working-set projection. Eviction never edits durable memory.
use super::{
    memory::{self, Snapshot},
    memory_records::*,
    store,
};
use cognitive_core::Id;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    path::Path,
};
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub base_dir: String,
    pub scope: String,
    pub compartments: BTreeSet<Id>,
    #[serde(default)]
    pub seeds: Vec<Id>,
    #[serde(default)]
    pub current_preconditions: BTreeSet<String>,
    pub max_records: usize,
    pub max_examined: usize,
    pub max_depth: usize,
    pub max_bytes: usize,
}
#[derive(Debug, Serialize)]
pub struct Coverage {
    pub kind: Kind,
    pub supported: bool,
    pub queried: bool,
    pub available: usize,
    pub returned: usize,
    pub omitted: usize,
    pub verification_gaps: usize,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Applicability {
    SourceVerified,
    Historical,
    Stale,
    Unknown,
    Superseded,
}
#[derive(Debug, Serialize)]
pub struct Selected {
    pub record: Record,
    pub applicability: Applicability,
    pub reasons: Vec<String>,
    pub selected_by: String,
}
#[derive(Debug, Serialize)]
pub struct AssociationProjection {
    pub association: Association,
    pub applicability: Applicability,
    pub reason: Option<String>,
}
#[derive(Debug, Serialize)]
pub struct Report {
    pub schema_revision: u32,
    pub generation: u64,
    pub memory_sha256: String,
    pub model_snapshot: String,
    pub selected_compartments: BTreeSet<Id>,
    pub records: Vec<Selected>,
    pub coverage: Vec<Coverage>,
    pub associations: Vec<AssociationProjection>,
    pub association_verification_gaps: usize,
    pub examined: usize,
    pub associations_examined: usize,
    pub omitted_associations: usize,
    pub planning_blocked: bool,
    pub blocked_reasons: BTreeSet<String>,
    pub unknown_operations: BTreeSet<Id>,
    pub effects_executed: usize,
    pub complete_within_requested_scope: bool,
    pub limitation: String,
}
fn in_scope(r: &Record, q: &Request) -> bool {
    r.scope == q.scope
        && (q.compartments.contains(&r.compartment)
            || !q.compartments.is_disjoint(&r.additional_compartments))
}
fn mandatory(r: &Record) -> bool {
    matches!(
        r.content,
        Content::Corrective { .. }
            | Content::Prospective {
                status: OpenStatus::Open | OpenStatus::Blocked,
                ..
            }
            | Content::Hypothesis {
                status: OpenStatus::Open | OpenStatus::Blocked,
                ..
            }
            | Content::Episodic {
                outcome: Outcome::ProcessFailed | Outcome::CriterionFailed | Outcome::Unknown,
                ..
            }
    )
}
fn applicability(
    root: &Path,
    r: &Record,
    q: &Request,
    snapshot: &str,
    superseded: &BTreeSet<Id>,
) -> (Applicability, Vec<String>) {
    let mut reasons = Vec::new();
    for binding in r.bindings() {
        if let Err(e) = binding.read(root) {
            reasons.push(e);
        }
    }
    if !reasons.is_empty() {
        return (Applicability::Stale, reasons);
    }
    if superseded.contains(&r.id) {
        return (
            Applicability::Superseded,
            vec!["Retained superseded interpretation; never current instruction".into()],
        );
    }
    if !r.preconditions.is_subset(&q.current_preconditions) {
        return (
            Applicability::Historical,
            vec!["Declared preconditions differ; prior result is historical only".into()],
        );
    }
    if r.external_freshness_required {
        return (
            Applicability::Unknown,
            vec!["External freshness requires a separately admitted current check".into()],
        );
    }
    if r.human_source().is_some() {
        return (
            Applicability::SourceVerified,
            vec!["Exact human source and current capture policy verified".into()],
        );
    }
    if r.verified_snapshot.as_deref() != Some(snapshot) {
        return (
            Applicability::Historical,
            vec!["No matching current source-model validation binding".into()],
        );
    }
    (Applicability::SourceVerified,vec!["Source hashes, declared preconditions and model snapshot match at invocation open; imported claim/outcome remains attributed".into()])
}
/// Read one immutable memory and source snapshot. No mutation replay or ownership inheritance.
pub fn execute(q: &Request) -> Result<Report, String> {
    if q.compartments.is_empty()
        || q.compartments.len() > 8
        || q.seeds.len() > 32
        || q.current_preconditions.len() > 16
        || q.max_records == 0
        || q.max_records > 64
        || q.max_examined == 0
        || q.max_examined > 8192
        || q.max_depth > 4
        || !(2000..=64000).contains(&q.max_bytes)
    {
        return Err("Memory activation requires explicit <=8 compartments, <=32 seeds, records1..64, examined1..8192, depth0..4 and bytes2000..64000".into());
    }
    let (root, policy, snapshot, digest, model) = open(q)?;
    reconstruct(&root, &policy, &snapshot, &digest, &model, q)
}

fn open(q: &Request) -> Result<Opened, String> {
    let root = Path::new(&q.base_dir)
        .canonicalize()
        .map_err(|e| e.to_string())?;
    let policy = memory::policy(&root)?;
    if !policy.allowed_scopes.contains(&q.scope) {
        return Err("Memory activation scope denied by capture policy".into());
    }
    let model = store::verified_model(&q.base_dir)?;
    for id in &q.compartments {
        if !model.report.compartments.iter().any(|c| &c.id == id) {
            return Err(format!("Activation compartment absent: {id}"));
        }
    }
    let (snapshot, digest) = memory::load(&root, &policy)?;
    Ok((root, policy, snapshot, digest, model.snapshot))
}

type Opened = (
    std::path::PathBuf,
    memory::CapturePolicy,
    Snapshot,
    String,
    String,
);

pub(crate) struct FocusSelection {
    pub generation: u64,
    pub memory_sha256: String,
    pub records: Vec<Selected>,
    pub gaps: Vec<String>,
}

/// Resolve explicitly selected human references before materializing content.
/// Unrelated historical complaints never consume this bounded working set.
pub(crate) fn focus_selection(q: &Request, task: &str) -> Result<FocusSelection, String> {
    let (root, policy, snapshot, digest, model) = open(q)?;
    let seeds: BTreeSet<_> = q.seeds.iter().collect();
    let mut result = FocusSelection {
        generation: snapshot.generation,
        memory_sha256: digest,
        records: Vec::new(),
        gaps: Vec::new(),
    };
    let mut superseded = BTreeSet::new();
    for record in snapshot
        .records
        .values()
        .filter(|record| memory::allowed(record, &policy) && record.scope == q.scope)
    {
        if let Content::Corrective { supersedes, .. } = &record.content
            && supersedes.iter().any(|id| seeds.contains(id))
            && record.preconditions.is_subset(&q.current_preconditions)
        {
            superseded.extend(supersedes.iter().cloned());
            if !in_scope(record, q) || memory::verify_human_source(&root, &policy, record).is_err()
            {
                result.gaps.push(
                    "A relevant correction lacks current authority or compartment coverage".into(),
                );
            }
        }
    }
    let mut open_count = 0;
    for record in snapshot.records.values().filter(|record| {
        in_scope(record, q) && memory::allowed(record, &policy) && record.task.as_str() == task
    }) {
        if matches!(
            record.content,
            Content::Prospective {
                status: OpenStatus::Open | OpenStatus::Blocked,
                ..
            }
        ) {
            if open_count == 8 {
                continue;
            }
            open_count += 1;
        } else if !seeds.contains(&record.id) {
            continue;
        }
        let (mut status, mut reasons) = applicability(&root, record, q, &model, &superseded);
        if memory::verify_human_source(&root, &policy, record).is_err() {
            status = Applicability::Stale;
            reasons.push("Human source authority was not verified".into());
        }
        result.records.push(Selected {
            record: record.clone(),
            applicability: status,
            reasons,
            selected_by: "exact_focus_record".into(),
        });
    }
    Ok(result)
}

fn reconstruct(
    root: &Path,
    policy: &memory::CapturePolicy,
    s: &Snapshot,
    digest: &str,
    model: &str,
    q: &Request,
) -> Result<Report, String> {
    // Store is bounded to2048 records/4096 associations. Count all inspected entries,
    // including unrelated records: a small caller budget must never conceal corrections.
    if s.records.len() + s.associations.len() > q.max_examined {
        return Err("Memory examination budget cannot establish mandatory correction/effect coverage; increase bounded budget or partition store".into());
    }
    let candidates: BTreeMap<_, _> = s
        .records
        .iter()
        .filter(|(_, r)| in_scope(r, q) && memory::allowed(r, policy))
        .collect();
    for r in s
        .records
        .values()
        .filter(|r| r.scope == q.scope && memory::allowed(r, policy))
    {
        if let Content::Corrective { supersedes, .. } = &r.content
            && !candidates.contains_key(&r.id)
            && supersedes.iter().any(|id| candidates.contains_key(id))
        {
            return Err("Required correction lies outside authorized compartments; explicitly authorize its compartment before planning".into());
        }
    }
    for r in candidates.values() {
        if let Content::Procedural {
            verified_episode, ..
        } = &r.content
            && !candidates.contains_key(verified_episode)
        {
            return Err("Required recipe episode lies outside authorized compartments; explicitly authorize its compartment and applicable corrections".into());
        }
    }
    let mut superseded = BTreeSet::new();
    let mut overlay = BTreeMap::<Id, Vec<Id>>::new();
    for r in candidates.values() {
        if r.human_source().is_some() {
            memory::verify_human_source(root, policy, r)?;
        }
        if let Content::Corrective { supersedes, .. } = &r.content {
            for id in supersedes {
                superseded.insert(id.clone());
                overlay.entry(id.clone()).or_default().push(r.id.clone());
            }
        }
    }
    let mandatory: BTreeSet<_> = candidates
        .values()
        .filter(|r| mandatory(r))
        .map(|r| r.id.clone())
        .collect();
    if mandatory.len() > q.max_records {
        return Err(
            "Mandatory memory exceeds record budget; narrow explicit scope or raise bounded budget"
                .into(),
        );
    }
    let mut association_errors = BTreeMap::new();
    let mut adjacency = BTreeMap::<Id, Vec<Id>>::new();
    for (index, a) in s.associations.iter().enumerate() {
        if candidates.contains_key(&a.from) && candidates.contains_key(&a.to) {
            if let Err(error) = a.evidence.read(root) {
                association_errors.insert(index, error);
                continue;
            }
            adjacency
                .entry(a.from.clone())
                .or_default()
                .push(a.to.clone());
        }
    }
    let mut selected = mandatory.clone();
    let mut queue = VecDeque::new();
    if q.seeds.is_empty() {
        for id in candidates.keys() {
            queue.push_back(((*id).clone(), 0));
        }
    } else {
        for id in &q.seeds {
            if !candidates.contains_key(id) {
                return Err("Memory seed absent from exact authorized compartment scope".into());
            }
            queue.push_back((id.clone(), 0));
        }
    }
    let mut visited = BTreeSet::new();
    let mut selected_by = BTreeMap::new();
    while let Some((id, depth)) = queue.pop_front() {
        if !visited.insert(id.clone()) {
            continue;
        }
        if selected.len() < q.max_records || selected.contains(&id) {
            selected.insert(id.clone());
            selected_by.insert(
                id.clone(),
                if depth == 0 {
                    "explicit_seed_or_compartment"
                } else {
                    "directed_memory_association"
                },
            );
        }
        if depth < q.max_depth
            && let Some(neighbors) = adjacency.get(&id)
        {
            for to in neighbors {
                queue.push_back((to.clone(), depth + 1));
            }
        }
    }
    let limitation = "Imported memory is attributed evidence, never runtime truth, permission or current ownership. SourceVerified means source/precondition checks only. No automatic recipe execution or effect replay. Trusted local policy/store are not authenticated against coordinated hostile rewrites. No transcript required.";
    let mut report = Report {
        schema_revision: 1,
        generation: s.generation,
        memory_sha256: digest.into(),
        model_snapshot: model.into(),
        selected_compartments: q.compartments.clone(),
        records: Vec::new(),
        coverage: Vec::new(),
        associations: Vec::new(),
        association_verification_gaps: association_errors.len(),
        examined: s.records.len(),
        associations_examined: s.associations.len(),
        omitted_associations: 0,
        planning_blocked: false,
        blocked_reasons: BTreeSet::new(),
        unknown_operations: BTreeSet::new(),
        effects_executed: 0,
        complete_within_requested_scope: false,
        limitation: limitation.into(),
    };
    for id in selected {
        let r = candidates.get(&id).ok_or("Selected memory absent")?;
        let (mut applicability, mut reasons) = applicability(root, r, q, model, &superseded);
        if let Content::Procedural {
            verified_episode, ..
        } = &r.content
        {
            let prior = s
                .records
                .get(verified_episode)
                .ok_or("Recipe episode missing")?;
            let (prior_status, prior_reasons) =
                self::applicability(root, prior, q, model, &superseded);
            if prior_status != Applicability::SourceVerified {
                applicability = prior_status;
                reasons.push("Supporting episode is not currently source verified".into());
                reasons.extend(prior_reasons);
            }
        }
        if let Content::Prospective {
            operation: Some(operation),
            effect_unknown: true,
            ..
        } = &r.content
        {
            report.unknown_operations.insert(operation.clone());
            report
                .blocked_reasons
                .insert("Unknown effect requires reconciliation; never replay".into());
        }
        if mandatory.contains(&id)
            && matches!(applicability, Applicability::Stale | Applicability::Unknown)
        {
            report.blocked_reasons.insert(format!(
                "Mandatory record {id} has unresolved applicability"
            ));
        }
        report.records.push(Selected {
            record: (**r).clone(),
            applicability,
            reasons,
            selected_by: if mandatory.contains(&id) {
                "mandatory_overlay".into()
            } else {
                selected_by
                    .get(&id)
                    .copied()
                    .unwrap_or("explicit_scope")
                    .into()
            },
        });
    }
    if s.associations
        .iter()
        .enumerate()
        .any(|(i, a)| a.kind == AssociationKind::Requires && association_errors.contains_key(&i))
    {
        report.blocked_reasons.insert(
            "Prerequisite association evidence is stale; revalidate before planning".into(),
        );
    }
    for (target, corrections) in overlay {
        if corrections
            .iter()
            .filter(|id| !superseded.contains(*id))
            .count()
            > 1
        {
            report.blocked_reasons.insert(format!(
                "Conflicting active corrections for {target}; resolve authority before planning"
            ));
        }
    }
    // Kahn's algorithm detects prerequisite cycles in O(records + associations).
    let mut degrees: BTreeMap<Id, usize> = candidates.keys().map(|id| ((*id).clone(), 0)).collect();
    let mut requires = BTreeMap::<Id, Vec<Id>>::new();
    for (index, a) in s.associations.iter().enumerate() {
        if !association_errors.contains_key(&index)
            && a.kind == AssociationKind::Requires
            && candidates.contains_key(&a.from)
            && candidates.contains_key(&a.to)
        {
            *degrees.entry(a.to.clone()).or_default() += 1;
            requires
                .entry(a.from.clone())
                .or_default()
                .push(a.to.clone());
        }
    }
    let mut ready: VecDeque<_> = degrees
        .iter()
        .filter(|(_, n)| **n == 0)
        .map(|(id, _)| id.clone())
        .collect();
    let mut processed = 0;
    while let Some(id) = ready.pop_front() {
        processed += 1;
        if let Some(next) = requires.get(&id) {
            for to in next {
                if let Some(n) = degrees.get_mut(to) {
                    *n -= 1;
                    if *n == 0 {
                        ready.push_back(to.clone());
                    }
                }
            }
        }
    }
    if processed < degrees.len() {
        report
            .blocked_reasons
            .insert("Cyclic requires claims block prerequisite scheduling".into());
    }
    let included: BTreeSet<_> = report.records.iter().map(|r| r.record.id.clone()).collect();
    report.associations = s
        .associations
        .iter()
        .enumerate()
        .filter(|(_, a)| included.contains(&a.from) && included.contains(&a.to))
        .map(|(index, a)| AssociationProjection {
            association: a.clone(),
            applicability: if association_errors.contains_key(&index) {
                Applicability::Stale
            } else {
                Applicability::SourceVerified
            },
            reason: association_errors.get(&index).cloned(),
        })
        .collect();
    update_coverage(&mut report, &candidates, s);
    report
        .records
        .sort_by_key(|r| (!mandatory.contains(&r.record.id), r.record.id.clone()));
    while serde_json::to_vec(&report)
        .map_err(|e| e.to_string())?
        .len()
        > q.max_bytes
    {
        if report.associations.pop().is_some() {
            update_coverage(&mut report, &candidates, s);
            continue;
        }
        let removable = report
            .records
            .iter()
            .rposition(|r| !mandatory.contains(&r.record.id));
        if let Some(i) = removable {
            report.records.remove(i);
            update_coverage(&mut report, &candidates, s);
        } else {
            return Err("Mandatory correction/effect/coverage packet exceeds byte budget; raise bounded budget".into());
        }
    }
    Ok(report)
}
fn update_coverage(report: &mut Report, candidates: &BTreeMap<&Id, &Record>, s: &Snapshot) {
    report.coverage = KINDS
        .iter()
        .map(|kind| {
            let available = candidates
                .values()
                .filter(|r| r.content.kind() == *kind)
                .count();
            let returned = report
                .records
                .iter()
                .filter(|r| r.record.content.kind() == *kind)
                .count();
            let verification_gaps = report
                .records
                .iter()
                .filter(|r| {
                    r.record.content.kind() == *kind
                        && matches!(
                            r.applicability,
                            Applicability::Stale
                                | Applicability::Unknown
                                | Applicability::Historical
                        )
                })
                .count();
            Coverage {
                kind: *kind,
                supported: true,
                queried: true,
                available,
                returned,
                omitted: available - returned,
                verification_gaps,
            }
        })
        .collect();
    let selected: BTreeSet<_> = report.records.iter().map(|r| &r.record.id).collect();
    report
        .associations
        .retain(|a| selected.contains(&a.association.from) && selected.contains(&a.association.to));
    report.omitted_associations = s
        .associations
        .iter()
        .filter(|a| candidates.contains_key(&a.from) && candidates.contains_key(&a.to))
        .count()
        - report.associations.len();
    report.planning_blocked = !report.blocked_reasons.is_empty();
    report.complete_within_requested_scope = report
        .coverage
        .iter()
        .all(|c| c.omitted == 0 && c.verification_gaps == 0)
        && !report.planning_blocked
        && report.omitted_associations == 0
        && report.association_verification_gaps == 0;
}
