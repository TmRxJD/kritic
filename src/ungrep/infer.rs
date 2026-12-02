//! All belief text and scores come from fixed rules over observed syntax.
use super::types::*;
use std::collections::{BTreeMap, BTreeSet};

pub fn layer<'a>(manifest: &'a Manifest, file: &str) -> Option<&'a str> {
    manifest
        .layers
        .iter()
        .find(|l| {
            l.paths.iter().any(|p| {
                file == p.trim_end_matches('/')
                    || file.starts_with(&format!("{}/", p.trim_end_matches('/')))
            })
        })
        .map(|l| l.id.as_str())
}
fn eligible(o: &Observation) -> bool {
    !o.conditional && !o.test_only
}
fn writes(o: &Observation, r: &Resource) -> bool {
    match o.kind {
        ObservationKind::StateWrite => o.target.as_ref().is_some_and(|t| r.state_types.contains(t)),
        ObservationKind::Call
        | ObservationKind::Serialize
        | ObservationKind::Deserialize
        | ObservationKind::FilesystemAccess
        | ObservationKind::NetworkAccess
        | ObservationKind::DatabaseAccess
        | ObservationKind::UiAction => o
            .target
            .as_ref()
            .is_some_and(|t| r.writer_functions.contains(t)),
        _ => false,
    }
}
pub fn beliefs(m: &Manifest, observations: &[Observation]) -> Vec<RepositoryBelief> {
    let mut result = Vec::new();
    for resource in &m.resources {
        let all: Vec<_> = observations
            .iter()
            .filter(|o| eligible(o) && writes(o, resource))
            .collect();
        let owners: BTreeSet<_> = all.iter().map(|o| o.owner.as_str()).collect();
        let total_functions: BTreeSet<_> = all.iter().map(|o| o.function.as_str()).collect();
        for owner in owners {
            let supporting: Vec<_> = all.iter().filter(|o| o.owner == owner).collect();
            let functions: BTreeSet<_> = supporting.iter().map(|o| o.function.as_str()).collect();
            let strength = functions.len() as f64 / (total_functions.len() + 1) as f64;
            if functions.len() < m.min_support || strength < m.confidence_threshold {
                continue;
            }
            result.push(RepositoryBelief {
                id: super::hash(format!("ownership:{}:{owner}", resource.id).as_bytes()),
                statement: format!(
                    "{owner} owns {} within the configured corpus",
                    resource.label
                ),
                resource: resource.id.clone(),
                owner: owner.into(),
                compartment: String::new(),
                confidence: strength,
                supporting_observations: supporting.len(),
                contradictory_observations: all.len() - supporting.len(),
                independent_functions: functions.len(),
                supporting_evidence: supporting.iter().map(|o| o.id.clone()).collect(),
                contradictory_evidence: all
                    .iter()
                    .filter(|o| o.owner != owner)
                    .map(|o| o.id.clone())
                    .collect(),
                status: "observed_pattern".into(),
            });
        }
    }
    result
}
pub fn edges(obs: &[Observation]) -> Vec<(String, String)> {
    obs.iter()
        .filter(|o| {
            eligible(o)
                && matches!(
                    o.kind,
                    ObservationKind::ModuleImport | ObservationKind::Call
                )
        })
        .filter_map(|o| Some((o.file.clone(), o.target_file.clone()?)))
        .filter(|(a, b)| a != b)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}
fn finding(
    kind: &str,
    title: String,
    detail: String,
    confidence: f64,
    belief: Option<String>,
    mut evidence: Vec<String>,
) -> Finding {
    evidence.sort();
    evidence.dedup();
    Finding {
        id: super::hash(format!("{kind}:{title}:{evidence:?}").as_bytes()),
        category: "architecture".into(),
        kind: kind.into(),
        title,
        severity: "medium".into(),
        confidence,
        belief_id: belief,
        compartment: None,
        evidence,
        detail,
    }
}
pub fn review(
    m: &Manifest,
    obs: &[Observation],
    baseline: &[RepositoryBelief],
    baseline_edges: &[(String, String)],
    has_baseline: bool,
) -> (Vec<RepositoryBelief>, Vec<Finding>) {
    let mut tracked = Vec::new();
    let mut findings = Vec::new();
    for prior in baseline {
        let Some(resource) = m.resources.iter().find(|r| r.id == prior.resource) else {
            continue;
        };
        let all: Vec<_> = obs
            .iter()
            .filter(|o| eligible(o) && writes(o, resource))
            .collect();
        let supporting: Vec<_> = all.iter().filter(|o| o.owner == prior.owner).collect();
        let opposing: Vec<_> = all.iter().filter(|o| o.owner != prior.owner).collect();
        let functions: BTreeSet<_> = supporting.iter().map(|o| o.function.as_str()).collect();
        let total_functions: BTreeSet<_> = all.iter().map(|o| o.function.as_str()).collect();
        let mut current = prior.clone();
        current.supporting_observations = supporting.len();
        current.contradictory_observations = opposing.len();
        current.independent_functions = functions.len();
        current.supporting_evidence = supporting.iter().map(|o| o.id.clone()).collect();
        current.contradictory_evidence = opposing.iter().map(|o| o.id.clone()).collect();
        current.confidence = functions.len() as f64 / (total_functions.len() + 1) as f64;
        current.status = if all.is_empty() {
            "evidence_missing"
        } else if opposing.is_empty() {
            "supported"
        } else {
            "challenged"
        }
        .into();
        if !opposing.is_empty() && prior.confidence >= m.confidence_threshold {
            for o in &opposing {
                findings.push(finding("ownership_violation",format!("{} challenges ownership of {}",o.owner,resource.id),
                    format!("Prior evidence supported {} (strength {:.3}); a current syntactic write/invocation occurs in another owner. Intentional redesign is possible; this is not a correctness verdict.",prior.owner,prior.confidence),prior.confidence,Some(prior.id.clone()),vec![o.id.clone()]));
            }
            if !supporting.is_empty() {
                findings.push(finding("duplicate_ownership",format!("Multiple observed writers for {}",resource.id),"Both the baseline owner and another owner currently contain matching operations; this does not establish concurrent runtime execution.".into(),prior.confidence,Some(prior.id.clone()),all.iter().map(|o|o.id.clone()).collect()));
            }
        }
        if supporting.is_empty() && !prior.supporting_evidence.is_empty() {
            findings.push(finding("responsibility_leak",format!("Observed ownership support disappeared: {}",resource.id),"Baseline support is absent from the current corpus (deletion, relocation or missing coverage). Previous evidence is retained in the baseline snapshot, not reused as fresh observations.".into(),prior.confidence,Some(prior.id.clone()),opposing.iter().map(|o|o.id.clone()).collect()));
        }
        tracked.push(current);
    }
    for resource in &m.resources {
        for o in obs.iter().filter(|o| eligible(o) && writes(o, resource)) {
            if let Some(actual) = layer(m, &o.file)
                && !resource.allowed_layers.is_empty()
                && !resource.allowed_layers.iter().any(|l| l == actual)
            {
                findings.push(finding("layer_boundary_violation",format!("{} operation outside declared layers",resource.id),format!("Observed in layer {actual}; allowed layers: {}. Boundary semantics were explicitly configured, not inferred from filenames.",resource.allowed_layers.join(", ")),1.0,None,vec![o.id.clone()]));
                findings.push(finding(
                    "responsibility_leak",
                    format!("{} responsibility appears in {actual}", resource.label),
                    format!(
                        "Declared {:?} operation is invoked/written outside its configured layer.",
                        resource.concept
                    ),
                    1.0,
                    None,
                    vec![o.id.clone()],
                ));
            }
        }
    }
    for o in obs.iter().filter(|o| {
        eligible(o)
            && matches!(
                o.kind,
                ObservationKind::ModuleImport | ObservationKind::Call
            )
    }) {
        let Some(target_file) = &o.target_file else {
            continue;
        };
        let (Some(from), Some(to)) = (layer(m, &o.file), layer(m, target_file)) else {
            continue;
        };
        if from == to {
            continue;
        }
        let forbidden = m
            .forbidden_dependencies
            .iter()
            .any(|b| b.from == from && b.to == to);
        let is_new =
            has_baseline && !baseline_edges.contains(&(o.file.clone(), target_file.clone()));
        if forbidden || is_new {
            findings.push(finding(if forbidden{"layer_boundary_violation"}else{"cross_layer_dependency"},format!("{from} → {to}: {}",o.file),
                if forbidden{"This dependency direction is explicitly forbidden by the repository manifest."}else{"This static dependency was absent from the accepted baseline; new dependency does not inherently mean a defect."}.into(),1.0,None,vec![o.id.clone()]));
        }
    }
    if has_baseline {
        let mut fanout: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
        for o in obs.iter().filter(|o| eligible(o)) {
            if let Some(target) = &o.target_file
                && target != &o.file
            {
                fanout.entry(&o.file).or_default().insert(target);
            }
        }
        for (file, targets) in fanout {
            let additions = targets
                .iter()
                .filter(|target| !baseline_edges.contains(&(file.into(), (**target).into())))
                .count();
            if targets.len() >= 3 && additions >= 2 {
                findings.push(finding("suspicious_coupling",format!("New dependency fan-out: {file}"),format!("{} distinct target files, {additions} absent from baseline; inspect whether responsibilities are spreading.",targets.len()),0.8,None,obs.iter().filter(|o|o.file==file&&o.target_file.is_some()).map(|o|o.id.clone()).collect()));
            }
        }
    }
    findings.sort_by(|a, b| b.confidence.total_cmp(&a.confidence).then(a.id.cmp(&b.id)));
    findings.dedup_by(|a, b| a.id == b.id);
    (tracked, findings)
}
