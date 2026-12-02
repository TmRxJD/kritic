//! ACS-derived compartment scope, provenance and immutable contradiction lifecycle.
//! Source references and hashes: crates/cognitive-core/UPSTREAM.md and docs/ungrep.md.
use super::{hash, types::*};
use cognitive_core::{Id, Origin, Provenance};
use std::collections::{BTreeMap, BTreeSet};

fn region(path: &str) -> String {
    let p = path.strip_prefix("src/").unwrap_or(path);
    if let Some((directory, _)) = p.split_once('/') {
        return directory.into();
    }
    p.trim_end_matches(".rs")
        .split('_')
        .next()
        .unwrap_or("root")
        .into()
}

// Flat repositories often share infrastructural prefixes such as source_ or
// math_. Refine only oversized groups, using literal names rather than inferred
// business domains. Directory boundaries remain explicit structural regions.
fn partition(
    name: String,
    members: Vec<String>,
    depth: usize,
    out: &mut BTreeMap<String, Vec<String>>,
) {
    let flat = members
        .iter()
        .all(|p| !p.strip_prefix("src/").unwrap_or(p).contains('/'));
    if members.len() <= 16 || depth >= 4 || !flat {
        out.entry(name).or_default().extend(members);
        return;
    }
    let mut children: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for file in members {
        let stem = file
            .strip_prefix("src/")
            .unwrap_or(&file)
            .trim_end_matches(".rs");
        let prefix = stem
            .split('_')
            .take(depth + 1)
            .collect::<Vec<_>>()
            .join("_");
        children.entry(prefix).or_default().push(file);
    }
    if children.len() == 1 && children.contains_key(&name) {
        for (name, members) in children {
            out.entry(name).or_default().extend(members);
        }
        return;
    }
    for (prefix, members) in children {
        partition(prefix, members, depth + 1, out);
    }
}

fn same_discovered_region(compartments: &[Compartment], file: &str, unknown: &str) -> bool {
    let Some(scope) = compartments
        .iter()
        .find(|c| c.kind == CompartmentKind::Architecture && c.members.iter().any(|p| p == file))
    else {
        return false;
    };
    if let Some(actual) = membership(compartments, unknown) {
        return actual == scope.id.as_str();
    }
    let relative = unknown.strip_prefix("src/").unwrap_or(unknown);
    let stem = relative.trim_end_matches(".rs");
    compartments
        .iter()
        .filter(|c| c.kind == CompartmentKind::Architecture && !c.members.is_empty())
        .filter(|c| match relative.split_once('/') {
            Some((directory, _)) => c.name == directory,
            None => stem == c.name || stem.starts_with(&format!("{}_", c.name)),
        })
        .max_by_key(|c| c.name.len())
        .is_some_and(|c| c.id == scope.id)
}
pub fn discover(
    files: &BTreeMap<String, CachedFile>,
    root: &str,
    previous: Option<&RepositoryMind>,
) -> Vec<Compartment> {
    let mut groups: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for file in files.keys().filter(|p| !p.ends_with(".md")) {
        groups.entry(region(file)).or_default().push(file.clone());
    }
    let mut refined = BTreeMap::new();
    for (name, members) in groups {
        partition(name, members, 1, &mut refined);
    }
    let mut used = BTreeSet::new();
    let mut result = Vec::new();
    for (name, mut members) in refined {
        members.sort();
        members.dedup();
        let predecessors: Vec<_> = previous
            .into_iter()
            .flat_map(|m| &m.compartments)
            .filter(|c| {
                c.kind == CompartmentKind::Architecture
                    && c.members.iter().any(|p| members.contains(p))
            })
            .collect();
        let inherited = predecessors
            .iter()
            .filter(|c| {
                !used.contains(c.id.as_str())
                    && c.members.iter().filter(|p| members.contains(p)).count() * 2
                        > members.len().max(c.members.len())
            })
            .max_by_key(|c| c.members.iter().filter(|p| members.contains(p)).count());
        let id = inherited.map(|c| c.id.clone()).unwrap_or_else(|| {
            Id::new(hash(format!("{root}:architecture:{name}").as_bytes()))
                .expect("SHA256 is a valid ACS identifier")
        });
        used.insert(id.as_str().to_string());
        let observations = members
            .iter()
            .flat_map(|p| files[p].observations.iter().map(|o| o.id.clone()))
            .collect();
        let lineage = predecessors
            .iter()
            .filter(|c| c.id != id)
            .map(|c| c.id.clone())
            .collect();
        let oversized = members.len() > 16;
        result.push(Compartment{id,name,kind:CompartmentKind::Architecture,members,observations,beliefs:Vec::new(),contradictions:Vec::new(),confidence:None,
            discovery_basis:format!("Observed directory/module stem and underscore naming cohesion; oversized flat groups refine to at most four tokens; provisional structural region, not asserted semantic domain{}",if oversized { "; oversized group retained: no further supported structural split" } else { "" }),predecessors:lineage});
    }
    let code_styles: Vec<_> = result
        .iter()
        .map(|c| Compartment {
            id: Id::new(hash(format!("coding-style:{}", c.id).as_bytes()))
                .expect("SHA256 identifier"),
            name: format!("CodingStyle::{}", c.name),
            kind: CompartmentKind::CodingStyle,
            members: c.members.clone(),
            observations: c
                .members
                .iter()
                .flat_map(|p| &files[p].observations)
                .filter(|o| {
                    matches!(
                        o.kind,
                        ObservationKind::FunctionDeclaration | ObservationKind::ExplicitReturn
                    )
                })
                .map(|o| o.id.clone())
                .collect(),
            beliefs: Vec::new(),
            contradictions: Vec::new(),
            confidence: None,
            discovery_basis: "Local Rust syntax culture; no inferred author intent".into(),
            predecessors: Vec::new(),
        })
        .collect();
    result.extend(code_styles);
    for (file, cache) in files.iter().filter(|(p, _)| p.ends_with(".md")) {
        result.push(Compartment{id:Id::new(hash(format!("{root}:documentation-style:{file}").as_bytes())).expect("SHA256 identifier"),name:format!("DocumentationStyle::{file}"),kind:CompartmentKind::DocumentationStyle,members:vec![file.clone()],observations:cache.observations.iter().map(|o|o.id.clone()).collect(),beliefs:Vec::new(),contradictions:Vec::new(),confidence:None,discovery_basis:"Single-document structural observations; no global style or tone assumption".into(),predecessors:Vec::new()});
    }
    for prior in previous.into_iter().flat_map(|p| &p.compartments) {
        if !result.iter().any(|c| c.id == prior.id) {
            let mut retired = prior.clone();
            retired.members.clear();
            retired.observations.clear();
            retired.confidence = None;
            retired.discovery_basis="Retired structural region; historical beliefs/contradictions retained, no current members".into();
            result.push(retired);
        }
    }
    result
}

pub fn membership<'a>(compartments: &'a [Compartment], file: &str) -> Option<&'a str> {
    compartments
        .iter()
        .find(|c| c.kind == CompartmentKind::Architecture && c.members.iter().any(|p| p == file))
        .map(|c| c.id.as_str())
}
pub fn scope_beliefs(
    beliefs: &mut [RepositoryBelief],
    obs: &[Observation],
    compartments: &[Compartment],
) {
    for b in beliefs {
        if b.compartment.is_empty() {
            b.compartment = obs
                .iter()
                .find(|o| o.owner == b.owner && b.supporting_evidence.contains(&o.id))
                .and_then(|o| membership(compartments, &o.file))
                .unwrap_or("unknown")
                .into();
        }
        b.id = hash(format!("ownership:{}:{}:{}", b.compartment, b.resource, b.owner).as_bytes());
    }
}
pub struct Revision<'a> {
    pub root: &'a str,
    pub snapshot: &'a str,
    pub sequence: u64,
}
pub fn build(
    revision: Revision<'_>,
    mut compartments: Vec<Compartment>,
    beliefs: &[RepositoryBelief],
    findings: &mut [Finding],
    obs: &[Observation],
    previous: Option<&RepositoryMind>,
    uncertain_files: &BTreeSet<String>,
) -> Result<(RepositoryMind, Vec<Contradiction>), String> {
    let Revision {
        root,
        snapshot,
        sequence,
    } = revision;
    let lookup: BTreeMap<_, _> = obs.iter().map(|o| (o.id.as_str(), o)).collect();
    let prior_boundaries: BTreeSet<_> = previous
        .into_iter()
        .flat_map(|p| &p.boundaries)
        .map(|b| b.id.clone())
        .collect();
    let mut boundaries: BTreeMap<String, DiscoveredBoundary> = BTreeMap::new();
    for o in obs.iter().filter(|o| !o.conditional && !o.test_only) {
        let (Some(from), Some(to)) = (
            membership(&compartments, &o.file),
            o.target_file
                .as_ref()
                .and_then(|f| membership(&compartments, f)),
        ) else {
            continue;
        };
        if from == to {
            continue;
        }
        let id = hash(format!("boundary:{from}:{to}").as_bytes());
        let b = boundaries
            .entry(id.clone())
            .or_insert_with(|| DiscoveredBoundary {
                id: id.clone(),
                from: from.into(),
                to: to.into(),
                observation_ids: Vec::new(),
                writes: 0,
                dependencies: 0,
                new_since_baseline: previous.is_some() && !prior_boundaries.contains(&id),
            });
        b.observation_ids.push(o.id.clone());
        if o.kind == ObservationKind::StateWrite {
            b.writes += 1;
        } else {
            b.dependencies += 1;
        }
    }
    let mut history: BTreeMap<String, Contradiction> = previous
        .into_iter()
        .flat_map(|p| &p.contradiction_history)
        .map(|c| (c.id.clone(), c.clone()))
        .collect();
    let mut active = BTreeSet::new();
    let mut fresh = Vec::new();
    for f in findings {
        let home = f
            .compartment
            .clone()
            .or_else(|| {
                f.belief_id
                    .as_ref()
                    .and_then(|id| beliefs.iter().find(|b| &b.id == id))
                    .map(|b| b.compartment.clone())
            })
            .or_else(|| {
                f.evidence.iter().find_map(|id| {
                    lookup
                        .get(id.as_str())
                        .and_then(|o| membership(&compartments, &o.file))
                        .map(str::to_owned)
                })
            })
            .unwrap_or_else(|| "unknown".into());
        f.compartment = Some(home.clone());
        let sites: BTreeSet<_> = f
            .evidence
            .iter()
            .filter_map(|id| {
                lookup
                    .get(id.as_str())
                    .map(|o| format!("{}:{}:{:?}", o.file, o.owner, o.target))
            })
            .collect();
        let generated_id = hash(format!("{}:{home}:{}:{sites:?}", f.kind, f.title).as_bytes());
        let site_list: Vec<_> = sites.into_iter().collect();
        let matches: Vec<_> = history
            .values()
            .filter(|c| {
                f.belief_id.is_some()
                    && c.belief_id == f.belief_id
                    && c.kind == f.kind
                    && ((!site_list.is_empty() && c.evidence_sites == site_list)
                        || (!f.evidence.is_empty()
                            && c.observation_ids.iter().collect::<BTreeSet<_>>()
                                == f.evidence.iter().collect::<BTreeSet<_>>()))
            })
            .collect();
        let id = if history.contains_key(&generated_id) {
            generated_id
        } else if matches.len() == 1 {
            matches[0].id.clone()
        } else {
            generated_id
        };
        active.insert(id.clone());
        let prior = history.get(&id);
        let is_new = prior.is_none_or(|c| c.status != "active");
        let impact = f
            .belief_id
            .as_ref()
            .and_then(|id| beliefs.iter().find(|b| &b.id == id))
            .map_or(0.0, |b| -(f.confidence - b.confidence).max(0.0));
        let mut snapshots = prior
            .map(|c| c.evidence_snapshots.clone())
            .unwrap_or_default();
        if snapshots.last().is_none_or(|s| s != snapshot) {
            snapshots.push(snapshot.into());
        }
        let c = Contradiction {
            id: id.clone(),
            belief_id: f.belief_id.clone(),
            compartment: home,
            kind: f.kind.clone(),
            observation_ids: f.evidence.clone(),
            evidence_files: f
                .evidence
                .iter()
                .filter_map(|id| lookup.get(id.as_str()).map(|o| o.file.clone()))
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect(),
            evidence_sites: site_list,
            severity: f.severity.clone(),
            impact,
            first_seen: prior.map_or(sequence, |c| c.first_seen),
            last_seen: sequence,
            status: "active".into(),
            evidence_snapshots: snapshots,
        };
        if is_new {
            fresh.push(c.clone());
        }
        history.insert(id, c);
    }
    let historical_scopes: Vec<_> = compartments
        .iter()
        .chain(previous.into_iter().flat_map(|p| &p.compartments))
        .cloned()
        .collect();
    for (id, c) in &mut history {
        if !active.contains(id) && matches!(c.status.as_str(), "active" | "not_observed_incomplete")
        {
            let members: Vec<_> = compartments
                .iter()
                .chain(previous.into_iter().flat_map(|p| &p.compartments))
                .filter(|scope| scope.id.as_str() == c.compartment)
                .flat_map(|scope| &scope.members)
                .chain(&c.evidence_files)
                .collect();
            let affected = uncertain_files.iter().any(|unknown| {
                members.iter().any(|file| {
                    *file == unknown
                        || std::path::Path::new(file).with_extension("")
                            == std::path::Path::new(unknown).with_extension("")
                        || file.starts_with(&format!("{unknown}/"))
                        || same_discovered_region(&historical_scopes, file, unknown)
                })
            });
            c.status = if affected {
                "not_observed_incomplete"
            } else {
                "resolved"
            }
            .into();
        }
    }
    for c in &mut compartments {
        c.beliefs = beliefs
            .iter()
            .filter(|b| b.compartment == c.id.as_str())
            .map(|b| b.id.clone())
            .collect();
        c.contradictions = history
            .values()
            .filter(|h| h.compartment == c.id.as_str())
            .map(|h| h.id.clone())
            .collect();
        c.confidence = beliefs
            .iter()
            .filter(|b| b.compartment == c.id.as_str())
            .map(|b| b.confidence)
            .reduce(f64::min);
        if history
            .values()
            .any(|h| h.compartment == c.id.as_str() && h.status == "not_observed_incomplete")
        {
            c.confidence = None;
        }
    }
    let parents = previous
        .and_then(|p| p.provenance.as_ref())
        .and_then(|p| match &p.origin {
            Origin::Repo { revision, .. } => Id::new(revision.clone()).ok(),
            _ => None,
        })
        .into_iter()
        .collect();
    let provenance = Provenance {
        origin: Origin::Repo {
            repository: root.into(),
            revision: snapshot.into(),
        },
        sequence,
        parents,
    };
    provenance.validate().map_err(|e| e.to_string())?;
    Ok((
        RepositoryMind {
            sequence,
            compartments,
            boundaries: boundaries.into_values().collect(),
            contradiction_history: history.into_values().collect(),
            provenance: Some(provenance),
        },
        fresh,
    ))
}

pub fn boundary_findings(
    compartments: &[Compartment],
    obs: &[Observation],
    baseline_writes: &[(String, String)],
    baseline_edges: &[(String, String)],
) -> Vec<Finding> {
    let mut result = Vec::new();
    for o in obs.iter().filter(|o| !o.conditional && !o.test_only) {
        let (Some(from), Some(to)) = (
            membership(compartments, &o.file),
            o.target_file
                .as_ref()
                .and_then(|p| membership(compartments, p)),
        ) else {
            continue;
        };
        if from == to {
            continue;
        }
        let kind = if o.kind == ObservationKind::StateWrite
            && o.target
                .as_ref()
                .is_some_and(|target| !baseline_writes.contains(&(o.owner.clone(), target.clone())))
        {
            "cross_boundary_write"
        } else if matches!(
            o.kind,
            ObservationKind::Call | ObservationKind::ModuleImport
        ) && o
            .target_file
            .as_ref()
            .is_some_and(|target| !baseline_edges.contains(&(o.file.clone(), target.clone())))
        {
            "unexpected_dependency"
        } else {
            continue;
        };
        result.push(Finding{id:hash(format!("{kind}:{}:{:?}",o.owner,o.target).as_bytes()),category:"architecture".into(),kind:kind.into(),title:format!("{} crosses an observed compartment boundary",o.owner),severity:"medium".into(),confidence:1.0,belief_id:None,compartment:Some(if kind=="cross_boundary_write"{to}else{from}.into()),evidence:vec![o.id.clone()],detail:"This syntax relationship is new relative to the accepted baseline. Structural compartment boundaries are provisional; intentional redesign may explain it.".into()});
    }
    result
}

#[cfg(test)]
mod discovery_tests {
    use super::*;

    #[test]
    fn directory_and_refined_prefix_collisions_never_drop_members() {
        let mut names: Vec<_> = ["source_circle", "source_projectile"]
            .iter()
            .flat_map(|prefix| (0..9).map(move |i| format!("{prefix}_{i}")))
            .collect();
        names.push("source_circle/member".into());
        let input = files(&names);
        let regions = discover(&input, "fixture", None);
        let members: BTreeSet<_> = regions
            .iter()
            .filter(|c| c.kind == CompartmentKind::Architecture)
            .flat_map(|c| c.members.iter().cloned())
            .collect();
        assert_eq!(members, input.keys().cloned().collect());
        assert_eq!(
            regions
                .iter()
                .find(|c| c.name == "source_circle")
                .unwrap()
                .members
                .len(),
            10
        );
    }

    fn files(names: &[String]) -> BTreeMap<String, CachedFile> {
        names
            .iter()
            .map(|name| {
                (
                    format!("src/{name}.rs"),
                    CachedFile {
                        sha256: "fixture".into(),
                        observations: vec![],
                        gaps: vec![],
                        observations_complete: true,
                    },
                )
            })
            .collect()
    }

    #[test]
    fn oversized_prefixes_refine_without_inventing_domains() {
        let names: Vec<_> = [
            "source_circle",
            "source_projectile",
            "math_combat_hit",
            "math_combat_tick",
        ]
        .iter()
        .flat_map(|prefix| (0..9).map(move |i| format!("{prefix}_{i}")))
        .collect();
        let discovered = discover(&files(&names), "fixture", None);
        let regions: Vec<_> = discovered
            .iter()
            .filter(|c| c.kind == CompartmentKind::Architecture)
            .collect();
        assert_eq!(regions.len(), 4);
        assert!(regions.iter().all(|c| c.members.len() == 9));
        assert_eq!(
            regions.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(),
            vec![
                "math_combat_hit",
                "math_combat_tick",
                "source_circle",
                "source_projectile"
            ]
        );
        assert!(!same_discovered_region(
            &discovered,
            "src/source_circle_0.rs",
            "src/source_projectile_unknown.rs"
        ));
        assert!(same_discovered_region(
            &discovered,
            "src/source_circle_0.rs",
            "src/source_circle_unknown.rs"
        ));
        assert_eq!(
            discovered,
            discover(
                &files(&names.into_iter().rev().collect::<Vec<_>>()),
                "fixture",
                None
            )
        );
    }

    #[test]
    fn threshold_split_retains_lineage_and_majority_identity() {
        let mut names: Vec<_> = (0..9)
            .map(|i| format!("source_circle_{i}"))
            .chain((0..7).map(|i| format!("source_projectile_{i}")))
            .collect();
        let before = discover(&files(&names), "fixture", None);
        let original = before
            .iter()
            .find(|c| c.kind == CompartmentKind::Architecture)
            .unwrap()
            .id
            .clone();
        let (previous, _) = build(
            Revision {
                root: "fixture",
                snapshot: "before",
                sequence: 1,
            },
            before,
            &[],
            &mut [],
            &[],
            None,
            &BTreeSet::new(),
        )
        .unwrap();
        names.push("source_circle_9".into());
        let after = discover(&files(&names), "fixture", Some(&previous));
        let circle = after.iter().find(|c| c.name == "source_circle").unwrap();
        let projectile = after
            .iter()
            .find(|c| c.name == "source_projectile")
            .unwrap();
        assert_eq!(circle.id, original);
        assert!(projectile.predecessors.contains(&original));
    }

    #[test]
    fn small_and_unsplittable_regions_keep_explicit_limits() {
        let small = discover(
            &files(&[
                "inventory_ui".into(),
                "inventory_service".into(),
                "persistence".into(),
            ]),
            "fixture",
            None,
        );
        assert_eq!(
            small
                .iter()
                .filter(|c| c.kind == CompartmentKind::Architecture)
                .count(),
            2
        );
        let names: Vec<_> = (0..20)
            .map(|i| format!("source_exact_same_prefix_{i}"))
            .collect();
        let large = discover(&files(&names), "fixture", None);
        let scope = large
            .iter()
            .find(|c| c.kind == CompartmentKind::Architecture)
            .unwrap();
        assert_eq!(scope.name, "source_exact_same_prefix");
        assert_eq!(scope.members.len(), 20);
        assert!(scope.discovery_basis.contains("oversized group retained"));
    }
}
