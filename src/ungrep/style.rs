//! Literal local style observations; semantic tone and author intent remain unknown.
use super::{hash, types::*};
use std::collections::{BTreeMap, BTreeSet};
pub fn markdown(file: &str, sha: &str, text: &str) -> CachedFile {
    let lines: Vec<_> = text.lines().collect();
    let observations =
        super::continuity::markdown_observations(&lines, 0, lines.len().saturating_sub(1))
            .into_iter()
            .map(|item| {
                let kind = match item.dimension.as_str() {
                    "heading_depth" => ObservationKind::MarkdownHeading,
                    "heading_case" => ObservationKind::MarkdownHeadingCase,
                    _ => ObservationKind::CodeFence,
                };
                Observation {
                    id: hash(
                        format!("{file}:{sha}:{}:{kind:?}:{}", item.line, item.value).as_bytes(),
                    ),
                    file: file.into(),
                    file_sha256: sha.into(),
                    start_line: item.line,
                    end_line: item.line,
                    start_column: 0,
                    owner: format!("document::{file}"),
                    function: "document".into(),
                    lexical_scope: None,
                    kind,
                    target: Some(item.value),
                    target_file: None,
                    syntax: lines
                        .get(item.line.saturating_sub(1))
                        .unwrap_or(&"")
                        .chars()
                        .take(512)
                        .collect(),
                    resolution: "literal Markdown structure; same parser as continuity critic"
                        .into(),
                    conditional: false,
                    test_only: false,
                }
            })
            .collect();
    CachedFile {
        sha256: sha.into(),
        observations,
        gaps: vec![format!(
            "{file}: structural style evidence only; semantic tone and author intent remain unknown"
        )],
        observations_complete: true,
    }
}
fn belief(
    compartment: &Compartment,
    resource: &str,
    pattern: &str,
    statement: String,
    support: Vec<&Observation>,
    total: usize,
) -> RepositoryBelief {
    RepositoryBelief {
        id: hash(format!("style:{}:{resource}:{pattern}", compartment.id).as_bytes()),
        statement,
        resource: format!("style:{resource}:{pattern}"),
        owner: format!("style::{}", compartment.id),
        compartment: compartment.id.to_string(),
        confidence: support.len() as f64 / total.max(1) as f64,
        supporting_observations: support.len(),
        contradictory_observations: total.saturating_sub(support.len()),
        independent_functions: 0,
        supporting_evidence: support.iter().map(|o| o.id.clone()).collect(),
        contradictory_evidence: Vec::new(),
        status: "observed_local_style".into(),
    }
}
pub fn beliefs(
    compartments: &[Compartment],
    obs: &[Observation],
    minimum: usize,
    threshold: f64,
) -> Vec<RepositoryBelief> {
    let mut result = Vec::new();
    for c in compartments {
        let local: Vec<_> = obs
            .iter()
            .filter(|o| c.members.contains(&o.file) && !o.conditional && !o.test_only)
            .collect();
        if c.kind == CompartmentKind::DocumentationStyle {
            for (kind, name) in [
                (ObservationKind::MarkdownHeading, "heading_depth"),
                (ObservationKind::MarkdownHeadingCase, "heading_case"),
                (ObservationKind::CodeFence, "fence_language"),
            ] {
                let all: Vec<_> = local.iter().filter(|o| o.kind == kind).copied().collect();
                let mut patterns: BTreeMap<&str, Vec<&Observation>> = BTreeMap::new();
                for o in &all {
                    if let Some(target) = &o.target {
                        patterns.entry(target).or_default().push(o);
                    }
                }
                for (pattern, support) in patterns {
                    if support.len() >= minimum
                        && support.len() as f64 / all.len().max(1) as f64 >= threshold
                    {
                        result.push(belief(c,name,pattern,format!("{} commonly uses {name}={pattern}; observed local frequency, not a style mandate",c.name),support,all.len()));
                    }
                }
            }
        } else if c.kind == CompartmentKind::CodingStyle {
            let functions: BTreeSet<_> = local
                .iter()
                .filter(|o| o.kind == ObservationKind::FunctionDeclaration)
                .map(|o| o.function.as_str())
                .collect();
            let mut returns: BTreeMap<&str, &Observation> = BTreeMap::new();
            for o in local
                .iter()
                .filter(|o| o.kind == ObservationKind::ExplicitReturn)
            {
                returns.entry(&o.function).or_insert(o);
            }
            if returns.len() >= minimum
                && returns.len() as f64 / functions.len().max(1) as f64 >= threshold
            {
                result.push(belief(c,"explicit_return","present",format!("{} commonly contains explicit return statements; early-return intent is unverified",c.name),returns.into_values().collect(),functions.len()));
            }
        }
    }
    result
}
pub fn review(
    baseline: &[RepositoryBelief],
    current: &[RepositoryBelief],
    obs: &[Observation],
) -> (Vec<RepositoryBelief>, Vec<Finding>) {
    let mut beliefs = Vec::new();
    let mut findings = Vec::new();
    for prior in baseline.iter().filter(|b| b.resource.starts_with("style:")) {
        if let Some(now) = current.iter().find(|b| b.id == prior.id) {
            beliefs.push(now.clone());
            continue;
        }
        let dimension = format!(
            "{}:",
            prior
                .resource
                .splitn(3, ':')
                .take(2)
                .collect::<Vec<_>>()
                .join(":")
        );
        let relevant: Vec<_> = current
            .iter()
            .filter(|b| b.compartment == prior.compartment && b.resource.starts_with(&dimension))
            .collect();
        let evidence: Vec<_> = relevant
            .iter()
            .flat_map(|b| b.supporting_evidence.clone())
            .collect();
        let mut missing = prior.clone();
        missing.confidence = 0.0;
        missing.supporting_observations = 0;
        missing.supporting_evidence.clear();
        missing.status = "local_style_no_longer_supported".into();
        beliefs.push(missing);
        // Missing coverage alone is not evidence for a contrary local style.
        if !relevant.is_empty() {
            findings.push(Finding{id:hash(format!("continuity:{}",prior.id).as_bytes()),category:"architecture".into(),kind:"continuity_violation".into(),title:format!("Local style challenges: {}",prior.statement),severity:"medium".into(),confidence:prior.confidence,belief_id:Some(prior.id.clone()),compartment:Some(prior.compartment.clone()),evidence,detail:"A different repeated local pattern is now observed. Generic best practices were not used. Review whether the change is intentional.".into()});
        }
    }
    for b in current {
        if !beliefs.iter().any(|p| p.id == b.id) {
            beliefs.push(b.clone());
        }
    }
    let _ = obs;
    (beliefs, findings)
}
