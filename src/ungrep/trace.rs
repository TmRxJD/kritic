//! Purpose-bound static relation traces using the ported ACS graph runtime.
//! No repository-wide graph is built: each frontier scans the verified observations.
#[cfg(test)]
use super::LexicalScope;
use super::{
    acs_graph::{Artifact, Edge, Graph, MemoryGraph, Node, Relation},
    relationship_resolver::{Symbol, membership, relation_kind, source, target},
    store,
    types::{Compartment, CompartmentKind, Model, Observation, ObservationKind},
};
use cognitive_core::{Id, Origin, Provenance};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    fs,
    io::Write,
    path::Path,
};

const VERSION: &str = "acs-static-trace-v3";
const OUTPUT_LIMIT: usize = 256 * 1024;

/// Readable default for agents; the full ACS graph remains in evidence_path.
pub fn summary(report: &Report) -> Result<serde_json::Value, String> {
    let routes: Vec<_> = report
        .observed_relations
        .iter()
        .take(8)
        .map(|edge| {
            serde_json::json!({
                "from":report.graph.nodes().get(&edge.from).map(|n|&n.summary),
                "to":report.graph.nodes().get(&edge.to).map(|n|&n.summary),
                "relationship":edge.kind,"observation_id":edge.observation_id,
                "source":edge.source_file,"source_sha256":edge.source_sha256,"line":edge.start_line,
            })
        })
        .collect();
    let mut value = serde_json::json!({"tool":report.tool,"advisory":true,"approval_effect":"none","snapshot":report.snapshot,"seed":report.seed,"scope":report.scope,
        "graph_summary":{"nodes":report.graph.nodes().len(),"edges":report.graph.edges().len()},"excluded_observations":report.excluded_observations,"routes":routes,
        "omitted_routes":report.observed_relations.len().saturating_sub(8),"blocked_boundary_observations":report.blocked_boundary_observations,
        "budget_limits_reached":report.budget_limits_reached,"depth_limit_reached":report.depth_limit_reached,
        "coverage_complete":report.model_coverage_complete,"coverage_gaps":report.coverage_gaps.iter().take(4).collect::<Vec<_>>(),
        "belief_references":report.belief_references.iter().take(4).collect::<Vec<_>>(),"contradiction_references":report.contradiction_references.iter().take(4).collect::<Vec<_>>(),
        "trace_id":report.trace_id,"evidence_path":report.evidence_path,"next_step":report.next_step,"selection_basis":"seed incoming/outgoing representatives, assignments, incoming calls, distinct relationships and source proximity; not execution order","evidence_kind":"static syntax; runtime execution and absence of other behavior unproven"});
    while serde_json::to_vec(&value).map_err(|e| e.to_string())?.len() > 8000 {
        if value["routes"]
            .as_array_mut()
            .is_some_and(|a| a.pop().is_some())
        {
            value["omitted_routes"] =
                serde_json::json!(value["omitted_routes"].as_u64().unwrap_or(0) + 1);
        } else {
            return Err("Trace scope metadata exceeds compact response budget; select fewer compartments. Full evidence retained.".into());
        }
    }
    Ok(value)
}
fn default_depth() -> usize {
    2
}
fn default_nodes() -> usize {
    32
}
fn default_edges() -> usize {
    64
}

#[derive(Debug, Clone, Copy, Default, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    Callers,
    Callees,
    #[default]
    Both,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub base_dir: String,
    /// Exact observed function/type or returned lexical closure/local symbol.
    pub symbol: String,
    /// Exact architecture compartment IDs or names. Empty selects only the seed's compartment.
    #[serde(default)]
    pub compartments: Vec<String>,
    #[serde(default)]
    pub direction: Direction,
    /// Maximum expansion depth, 0..4 (default 2); not execution order.
    #[serde(default = "default_depth")]
    #[schemars(range(min = 0, max = 4))]
    pub max_depth: usize,
    /// Includes symbol AND evidence nodes; each observation normally adds one evidence node.
    #[serde(default = "default_nodes")]
    #[schemars(range(min = 1, max = 64))]
    pub max_nodes: usize,
    /// Each supported observation creates two ACS links, including recursive calls.
    #[serde(default = "default_edges")]
    #[schemars(range(min = 1, max = 128))]
    pub max_edges: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct ObservedRelation {
    pub observation_id: String,
    pub evidence_node: Id,
    pub from: Id,
    pub to: Id,
    pub kind: String,
    pub source_file: String,
    pub source_sha256: String,
    pub start_line: usize,
    pub end_line: usize,
    pub resolution: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Reference {
    pub id: String,
    pub status: String,
    pub compartment: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Report {
    pub version: String,
    pub tool: String,
    pub advisory: bool,
    pub approval_effect: String,
    pub snapshot: String,
    pub seed: String,
    pub seed_node: Id,
    pub direction: Direction,
    pub scope: BTreeMap<String, String>,
    pub max_depth: usize,
    pub max_nodes: usize,
    pub max_edges: usize,
    pub graph: Graph,
    pub observed_relations: Vec<ObservedRelation>,
    pub blocked_boundary_observations: usize,
    pub excluded_observations: BTreeMap<String, usize>,
    pub depth_limit_reached: bool,
    pub budget_limits_reached: BTreeSet<String>,
    pub model_coverage_complete: bool,
    pub coverage_gaps: Vec<String>,
    pub omitted_coverage_gaps: usize,
    pub belief_references: Vec<Reference>,
    pub contradiction_references: Vec<Reference>,
    pub omitted_references: usize,
    pub next_step: String,
    pub trace_id: String,
    pub evidence_path: String,
    pub reused_evidence: bool,
}

fn id(parts: &[&str]) -> Result<Id, String> {
    Id::new(super::hash(
        &serde_json::to_vec(parts).map_err(|error| error.to_string())?,
    ))
    .map_err(|error| error.to_string())
}
fn symbol_id(model: &Model, symbol: &Symbol) -> Result<Id, String> {
    id(&["symbol", &model.root, &symbol.file, &symbol.name])
}

fn declares(observation: &Observation, name: &str) -> bool {
    match observation.kind {
        ObservationKind::FunctionDeclaration => observation.function == name,
        ObservationKind::NamedClosureDeclaration
        | ObservationKind::ImmediateClosureDeclaration
        | ObservationKind::LocalBindingDeclaration => observation.target.as_deref() == Some(name),
        _ => false,
    }
}
fn seed(model: &Model, name: &str) -> Result<Symbol, String> {
    let mut locations = BTreeSet::new();
    for observation in model.files.values().flat_map(|file| &file.observations) {
        if declares(observation, name) {
            locations.insert(observation.file.clone());
        }
        if relation_kind(observation.kind).is_some()
            && observation.target.as_deref() == Some(name)
            && let Some(file) = &observation.target_file
        {
            locations.insert(file.clone());
        }
    }
    if locations.is_empty() {
        return Err("Trace seed is not an observed canonical function/type or lexical closure/local declaration; unresolved or unobserved symbols cannot be traced".into());
    }
    if locations.len() != 1 {
        return Err(
            "Trace seed is ambiguous across source files; repair canonical symbol evidence first"
                .into(),
        );
    }
    Ok(Symbol {
        name: name.into(),
        file: locations.into_iter().next().ok_or("Trace seed missing")?,
    })
}

fn scope<'a>(
    model: &'a Model,
    request: &Request,
    seed: &Symbol,
) -> Result<BTreeMap<String, &'a Compartment>, String> {
    let home = membership(model, &seed.file)?
        .ok_or("Trace seed has no observed architecture compartment")?;
    let mut result = BTreeMap::new();
    if request.compartments.is_empty() {
        result.insert(home.id.to_string(), home);
    }
    for selector in &request.compartments {
        let matches: Vec<_> = model
            .report
            .compartments
            .iter()
            .filter(|compartment| {
                compartment.kind == CompartmentKind::Architecture
                    && (compartment.id.as_str() == selector || compartment.name == *selector)
            })
            .collect();
        if matches.len() != 1 {
            return Err(format!(
                "Trace compartment selector must identify one observed architecture compartment: {selector}"
            ));
        }
        let compartment = matches[0];
        result.insert(compartment.id.to_string(), compartment);
    }
    if !result.contains_key(home.id.as_str()) {
        return Err(
            "Trace explicit scope excludes the seed compartment; include it explicitly".into(),
        );
    }
    Ok(result)
}

fn provenance(model: &Model, observation: Option<&Observation>) -> Result<Provenance, String> {
    let parents = observation
        .map(|observation| Id::new(observation.id.clone()).map_err(|error| error.to_string()))
        .transpose()?
        .into_iter()
        .collect();
    let provenance = Provenance {
        origin: Origin::Repo {
            repository: model.root.clone(),
            revision: model.snapshot.clone(),
        },
        sequence: model.report.repository_mind.sequence,
        parents,
    };
    provenance.validate().map_err(|error| error.to_string())?;
    Ok(provenance)
}

fn insert_symbol(
    graph: &mut Graph,
    model: &Model,
    symbol: &Symbol,
    observation: Option<&Observation>,
) -> Result<Id, String> {
    let identity = symbol_id(model, symbol)?;
    if graph.get(&identity).is_some() {
        return Ok(identity);
    }
    let compartment = membership(model, &symbol.file)?
        .ok_or("Trace symbol has no observed architecture compartment")?;
    let file = model
        .files
        .get(&symbol.file)
        .ok_or("Trace symbol's source is missing from verified observations")?;
    let node = Node {
        id: identity.clone(),
        compartment: compartment.id.clone(),
        canonical_key: format!("symbol {identity}"),
        summary: symbol.name.clone(),
        artifact: Artifact::Map(BTreeMap::from([
            ("node_kind".into(), "observed_symbol".into()),
            ("symbol".into(), symbol.name.clone()),
            ("file".into(), symbol.file.clone()),
            ("source_sha256".into(), file.sha256.clone()),
        ])),
        tags: BTreeSet::from(["static symbol".into()]),
        provenance: BTreeSet::from([provenance(model, observation)?]),
        embedding: None,
        sequence: model.report.repository_mind.sequence,
    };
    graph
        .canonical_insert(node)
        .map_err(|error| error.to_string())
}

fn add_relation(
    graph: &mut Graph,
    model: &Model,
    observation: &Observation,
    from: &Symbol,
    to: &Symbol,
) -> Result<ObservedRelation, String> {
    let from_id = insert_symbol(graph, model, from, Some(observation))?;
    let to_id = insert_symbol(graph, model, to, Some(observation))?;
    let evidence_id = id(&["observation", &model.snapshot, &observation.id])?;
    let compartment =
        membership(model, &observation.file)?.ok_or("Trace observation has no compartment")?;
    let kind = relation_kind(observation.kind).ok_or("Trace relation kind is unsupported")?;
    let origin = provenance(model, Some(observation))?;
    graph
        .canonical_insert(Node {
            id: evidence_id.clone(),
            compartment: compartment.id.clone(),
            canonical_key: format!("evidence {evidence_id}"),
            summary: format!("{kind}: {} to {}", from.name, to.name),
            artifact: Artifact::Map(BTreeMap::from([
                ("node_kind".into(), "syntax_observation".into()),
                ("observation_id".into(), observation.id.clone()),
                ("relation_kind".into(), kind.into()),
                ("file".into(), observation.file.clone()),
                ("source_sha256".into(), observation.file_sha256.clone()),
                ("start_line".into(), observation.start_line.to_string()),
                ("end_line".into(), observation.end_line.to_string()),
            ])),
            tags: BTreeSet::from(["static evidence".into()]),
            provenance: BTreeSet::from([origin.clone()]),
            embedding: None,
            sequence: model.report.repository_mind.sequence,
        })
        .map_err(|error| error.to_string())?;
    // Related means a backed static relation, not ContextFlow or a runtime ordering claim.
    graph
        .link(Edge {
            from: from_id.clone(),
            to: evidence_id.clone(),
            relation: Relation::Related,
            provenance: origin.clone(),
        })
        .map_err(|error| error.to_string())?;
    graph
        .link(Edge {
            from: evidence_id.clone(),
            to: to_id.clone(),
            relation: Relation::Related,
            provenance: origin,
        })
        .map_err(|error| error.to_string())?;
    Ok(ObservedRelation {
        observation_id: observation.id.clone(),
        evidence_node: evidence_id,
        from: from_id,
        to: to_id,
        kind: kind.into(),
        source_file: observation.file.clone(),
        source_sha256: observation.file_sha256.clone(),
        start_line: observation.start_line,
        end_line: observation.end_line,
        resolution: observation.resolution.clone(),
    })
}

/// Evidence roles describe syntax, not execution order or exclusive ownership.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum SeedEvidenceRole {
    Assignment,
    Call,
    Reference,
    Other,
}

fn seed_evidence_role(kind: ObservationKind) -> SeedEvidenceRole {
    match kind {
        ObservationKind::StateWrite | ObservationKind::LocalBindingWrite => {
            SeedEvidenceRole::Assignment
        }
        ObservationKind::StateRead | ObservationKind::LocalBindingRead => {
            SeedEvidenceRole::Reference
        }
        kind if relation_kind(kind) == Some("syntactic_call") => SeedEvidenceRole::Call,
        _ => SeedEvidenceRole::Other,
    }
}

/// Promote one eligible representative for each available direction before filling
/// the seed budget. The pre-existing stable locality order breaks equal-role ties.
fn prioritize_seed_roles(
    candidates: &mut [(Symbol, Symbol, &Observation)],
    seed: &Symbol,
    model: &Model,
    allowed: &BTreeMap<String, &Compartment>,
) -> Result<(), String> {
    let mut incoming: Option<(SeedEvidenceRole, String)> = None;
    let mut outgoing: Option<(SeedEvidenceRole, String)> = None;
    for (from, to, observation) in candidates.iter() {
        let mut eligible = true;
        for endpoint in [from, to] {
            if !model.files.contains_key(&endpoint.file)
                || !membership(model, &endpoint.file)?
                    .is_some_and(|compartment| allowed.contains_key(compartment.id.as_str()))
            {
                eligible = false;
            }
        }
        if !eligible {
            continue;
        }
        let role = seed_evidence_role(observation.kind);
        if to == seed
            && incoming
                .as_ref()
                .is_none_or(|(previous, _)| role < *previous)
        {
            incoming = Some((role, observation.id.clone()));
        }
        if from == seed
            && outgoing
                .as_ref()
                .is_none_or(|(previous, _)| role < *previous)
        {
            outgoing = Some((role, observation.id.clone()));
        }
    }
    let representatives: BTreeSet<_> = incoming
        .into_iter()
        .chain(outgoing)
        .map(|(_, id)| id)
        .collect();
    candidates.sort_by_key(|(_, to, observation)| {
        let role = seed_evidence_role(observation.kind);
        if representatives.contains(observation.id.as_str()) {
            0
        } else if to == seed && role == SeedEvidenceRole::Call {
            1
        } else if role == SeedEvidenceRole::Assignment {
            2
        } else if role == SeedEvidenceRole::Reference {
            4
        } else {
            3
        }
    });
    Ok(())
}
fn validate(request: &Request) -> Result<(), String> {
    if request.symbol.is_empty()
        || request.symbol.len() > 512
        || !request.symbol.starts_with("crate::")
        || request.symbol.chars().any(char::is_whitespace)
        || request.symbol.chars().any(char::is_control)
    {
        return Err(
            "Trace requires an exact observed crate:: canonical symbol, at most 512 bytes".into(),
        );
    }
    if request.max_depth > 4
        || !(1..=64).contains(&request.max_nodes)
        || !(1..=128).contains(&request.max_edges)
        || request.compartments.len() > 16
        || request.compartments.iter().any(|value| value.len() > 512)
    {
        return Err(
            "Trace bounds: depth 0..4, nodes 1..64, edges 1..128, at most 16 compartment selectors"
                .into(),
        );
    }
    Ok(())
}

fn build(model: &Model, request: &Request) -> Result<Report, String> {
    validate(request)?;
    let seed = seed(model, &request.symbol)?;
    let allowed = scope(model, request, &seed)?;
    let mut graph = Graph::default();
    let seed_evidence = model
        .files
        .values()
        .flat_map(|file| &file.observations)
        .filter(|observation| {
            (declares(observation, &seed.name) && observation.file == seed.file)
                || target(observation).as_ref() == Some(&seed)
        })
        .min_by(|a, b| a.id.cmp(&b.id));
    let seed_id = insert_symbol(&mut graph, model, &seed, seed_evidence)?;
    let mut pending = VecDeque::from([(seed.clone(), 0)]);
    let trace_seed = seed.clone();
    let mut visited = BTreeSet::from([seed]);
    let mut anchors: BTreeMap<Symbol, BTreeSet<usize>> = BTreeMap::new();
    let mut selected_pairs = BTreeSet::new();
    let mut deferred = VecDeque::new();
    let mut evidence = BTreeSet::new();
    let mut relations = Vec::new();
    let mut blocked = BTreeSet::new();
    let mut exclusions: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    let mut limits = BTreeSet::new();
    let mut depth_limit_reached = false;
    for declaration in model
        .files
        .values()
        .flat_map(|file| &file.observations)
        .filter(|item| declares(item, &trace_seed.name) && item.file == trace_seed.file)
    {
        anchors
            .entry(trace_seed.clone())
            .or_default()
            .insert(declaration.start_line);
    }
    // Expand distinct relationships before spending space on repeated sibling sites.
    // Deferred observations still pass the identical scope and evidence budget checks.
    while !pending.is_empty() || !deferred.is_empty() {
        let replaying = pending.is_empty();
        let mut candidates = Vec::new();
        let depth;
        if let Some((frontier, frontier_depth)) = pending.pop_front() {
            depth = frontier_depth;
            if depth >= request.max_depth {
                depth_limit_reached = true;
                continue;
            }
            // This is a bounded-model scan, not a persistent global adjacency index.
            for observation in model.files.values().flat_map(|file| &file.observations) {
                if relation_kind(observation.kind).is_none() {
                    continue;
                }
                let from = source(observation);
                let to = target(observation);
                let outgoing = !matches!(request.direction, Direction::Callers)
                    && from.as_ref() == Some(&frontier);
                let incoming = !matches!(request.direction, Direction::Callees)
                    && to.as_ref() == Some(&frontier);
                if !outgoing && !incoming {
                    continue;
                }
                if observation.conditional || observation.test_only {
                    exclusions
                        .entry(if observation.test_only {
                            "test_only"
                        } else {
                            "conditional"
                        })
                        .or_default()
                        .insert(&observation.id);
                    continue;
                }
                let (Some(from), Some(to)) = (from, to) else {
                    exclusions
                        .entry("unresolved_endpoint")
                        .or_default()
                        .insert(&observation.id);
                    continue;
                };
                candidates.push((from, to, observation));
            }
            // Proximity is lexical source evidence, never execution order or causation.
            candidates.sort_by_key(|(from, to, observation)| {
                let adjacent = from == &trace_seed || to == &trace_seed;
                let distance = anchors
                    .get(&frontier)
                    .filter(|_| observation.file == frontier.file)
                    .and_then(|lines| {
                        lines
                            .iter()
                            .map(|line| {
                                if *line < observation.start_line {
                                    observation.start_line - *line
                                } else {
                                    line.saturating_sub(observation.end_line)
                                }
                            })
                            .min()
                    })
                    .unwrap_or(usize::MAX);
                (
                    !adjacent,
                    distance,
                    from.clone(),
                    to.clone(),
                    observation.start_line,
                    observation.start_column,
                    observation.id.clone(),
                )
            });
            if frontier == trace_seed {
                prioritize_seed_roles(&mut candidates, &trace_seed, model, &allowed)?;
            }
        } else if let Some((from, to, observation, original_depth)) = deferred.pop_front() {
            depth = original_depth;
            candidates.push((from, to, observation));
        } else {
            break;
        }
        for (from, to, observation) in candidates {
            if evidence.contains(&observation.id) {
                continue;
            }
            let mut in_scope = true;
            for endpoint in [&from, &to] {
                match membership(model, &endpoint.file)? {
                    Some(compartment) if allowed.contains_key(compartment.id.as_str()) => {}
                    Some(_) => {
                        blocked.insert(observation.id.clone());
                        in_scope = false;
                    }
                    None => {
                        exclusions
                            .entry("unknown_compartment")
                            .or_default()
                            .insert(&observation.id);
                        in_scope = false;
                    }
                }
                if !model.files.contains_key(&endpoint.file) {
                    exclusions
                        .entry("missing_target_source")
                        .or_default()
                        .insert(&observation.id);
                    in_scope = false;
                }
            }
            if !in_scope {
                continue;
            }
            // Preserve observed incoming call sites to the seed. Other repeated
            // endpoint/role pairs, including seed reads, wait for role diversity.
            let incoming_seed_call =
                to == trace_seed && seed_evidence_role(observation.kind) == SeedEvidenceRole::Call;
            if !replaying
                && !incoming_seed_call
                && !selected_pairs.insert((
                    from.clone(),
                    to.clone(),
                    relation_kind(observation.kind).unwrap_or("unknown"),
                ))
            {
                deferred.push_back((from, to, observation, depth));
                continue;
            }
            let new_symbols: BTreeSet<_> = [&from, &to]
                .into_iter()
                .map(|symbol| symbol_id(model, symbol))
                .collect::<Result<BTreeSet<_>, _>>()?
                .into_iter()
                .filter(|identity| graph.get(identity).is_none())
                .collect();
            if graph.nodes().len() + new_symbols.len() + 1 > request.max_nodes {
                limits.insert("max_nodes".into());
                exclusions
                    .entry("budget_omitted_observation")
                    .or_default()
                    .insert(&observation.id);
                continue;
            }
            if graph.edges().len() + 2 > request.max_edges {
                limits.insert("max_edges".into());
                exclusions
                    .entry("budget_omitted_observation")
                    .or_default()
                    .insert(&observation.id);
                continue;
            }
            // Enforce the serialized graph budget before committing this candidate.
            let mut next = graph.clone();
            let relation = add_relation(&mut next, model, observation, &from, &to)?;
            if serde_json::to_vec(&next)
                .map_err(|error| error.to_string())?
                .len()
                > OUTPUT_LIMIT / 2
            {
                limits.insert("graph_bytes".into());
                exclusions
                    .entry("budget_omitted_observation")
                    .or_default()
                    .insert(&observation.id);
                continue;
            }
            graph = next;
            evidence.insert(observation.id.clone());
            relations.push(relation);
            anchors
                .entry(from.clone())
                .or_default()
                .insert(observation.start_line);
            // Caller anchors are observed call sites. Callees start at their own
            // declaration, never at a caller's unrelated source-line number.
            for declaration in model
                .files
                .values()
                .flat_map(|file| &file.observations)
                .filter(|item| declares(item, &to.name) && item.file == to.file)
            {
                anchors
                    .entry(to.clone())
                    .or_default()
                    .insert(declaration.start_line);
            }
            for symbol in [from, to] {
                if visited.insert(symbol.clone()) {
                    pending.push_back((symbol, depth + 1));
                }
            }
        }
    }
    graph.validate().map_err(|error| error.to_string())?;
    // Deterministic selection order also keeps compact routes seed-first.
    let names: BTreeSet<_> = visited.iter().map(|symbol| symbol.name.as_str()).collect();
    let mut belief_references: Vec<_> = model
        .report
        .beliefs
        .iter()
        .filter(|belief| {
            allowed.contains_key(&belief.compartment)
                && (names.contains(belief.owner.as_str())
                    || belief
                        .supporting_evidence
                        .iter()
                        .chain(&belief.contradictory_evidence)
                        .any(|id| evidence.contains(id)))
        })
        .map(|belief| Reference {
            id: belief.id.clone(),
            status: belief.status.clone(),
            compartment: belief.compartment.clone(),
        })
        .collect();
    belief_references.sort_by(|a, b| a.id.cmp(&b.id));
    let relevant_beliefs: BTreeSet<_> = belief_references
        .iter()
        .map(|belief| belief.id.as_str())
        .collect();
    let mut contradiction_references: Vec<_> = model
        .report
        .repository_mind
        .contradiction_history
        .iter()
        .filter(|contradiction| {
            allowed.contains_key(&contradiction.compartment)
                && (contradiction
                    .observation_ids
                    .iter()
                    .any(|id| evidence.contains(id))
                    || contradiction
                        .belief_id
                        .as_deref()
                        .is_some_and(|id| relevant_beliefs.contains(id)))
        })
        .map(|contradiction| Reference {
            id: contradiction.id.clone(),
            status: contradiction.status.clone(),
            compartment: contradiction.compartment.clone(),
        })
        .collect();
    contradiction_references.sort_by(|a, b| a.id.cmp(&b.id));
    let omitted_references = belief_references.len().saturating_sub(32)
        + contradiction_references.len().saturating_sub(32);
    belief_references.truncate(32);
    contradiction_references.truncate(32);
    let mut coverage_gaps: Vec<_> = model
        .report
        .coverage
        .gaps
        .iter()
        .take(16)
        .map(|gap| gap.chars().take(512).collect())
        .collect();
    coverage_gaps.push("Selection promotes representative incoming/outgoing seed evidence when budgets permit, assignments before references, then distinct relationships and observed source proximity before repeated sites. Writer scopes remain distinct; this establishes neither execution order nor exclusive ownership.".into());
    coverage_gaps.push("Edges are syntactic observations only: no execution order, return values, dynamic dispatch, transitive state flow or absence claims. Type seeds show observed accesses, not implicit method invocation. Closure/local-binding edges are lexical facts only; anonymous/nested unsupported closure regions do not produce enclosing-function edges.".into());
    coverage_gaps.push("Scope and depth/node/edge/byte budgets bound this trace. Graph nodes include evidence nodes; each observation uses two Related links. Conditional/test-only and unresolved endpoints are excluded explicitly.".into());
    let report = Report { version: VERSION.into(), tool: "architecture_trace".into(), advisory: true, approval_effect: "none".into(),
        snapshot: model.snapshot.clone(), seed: request.symbol.clone(), seed_node: seed_id, direction: request.direction,
        scope: allowed.iter().map(|(id, compartment)| (id.clone(), compartment.name.clone())).collect(),
        max_depth: request.max_depth, max_nodes: request.max_nodes, max_edges: request.max_edges, graph, observed_relations: relations,
        blocked_boundary_observations: blocked.len(), excluded_observations: exclusions.into_iter().map(|(kind, observations)| (kind.into(), observations.len())).collect(),
        depth_limit_reached, budget_limits_reached: limits, model_coverage_complete: model.report.coverage.complete && model.report.coverage.observations_complete,
        omitted_coverage_gaps: model.report.coverage.gaps.len().saturating_sub(16), coverage_gaps, belief_references, contradiction_references, omitted_references,
        next_step: if blocked.is_empty() { "Review source evidence and coverage limits; this trace is not runtime proof." }
            else { "Boundary observations were withheld. Request an explicit scope expansion with the intended compartment IDs/names to inspect them." }.into(),
        trace_id: String::new(), evidence_path: String::new(), reused_evidence: false };
    if serde_json::to_vec(&report)
        .map_err(|error| error.to_string())?
        .len()
        > OUTPUT_LIMIT - 4096
    {
        return Err("Trace output exceeds 256 KiB; narrow depth/node/edge limits".into());
    }
    Ok(report)
}

fn persist(model: &Model, report: &mut Report) -> Result<(), String> {
    let root = Path::new(&model.root);
    let digest = super::hash(&serde_json::to_vec(report).map_err(|error| error.to_string())?);
    let directory = root.join(".kritic/ungrep/traces");
    store::contained(root, &directory)?;
    fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
    let path = directory.join(format!("{digest}.json"));
    store::contained(root, &path)?;
    report.trace_id = digest;
    report.evidence_path = path.to_string_lossy().into_owned();
    let bytes = serde_json::to_vec(report).map_err(|error| error.to_string())?;
    if bytes.len() > OUTPUT_LIMIT {
        return Err("Trace persisted output exceeds 256 KiB".into());
    }
    let verify = || -> Result<(), String> {
        if store::read(&path, OUTPUT_LIMIT as u64)? != bytes {
            return Err("Trace immutable evidence collision; prior evidence preserved".into());
        }
        Ok(())
    };
    if path.exists() {
        verify()?;
        report.reused_evidence = true;
        return Ok(());
    }
    let mut temporary =
        tempfile::NamedTempFile::new_in(directory).map_err(|error| error.to_string())?;
    temporary
        .write_all(&bytes)
        .and_then(|()| temporary.as_file().sync_all())
        .map_err(|error| error.to_string())?;
    match temporary.persist_noclobber(&path) {
        Ok(file) => file.sync_all().map_err(|error| error.to_string())?,
        Err(error) if error.error.kind() == std::io::ErrorKind::AlreadyExists => {
            verify()?;
            report.reused_evidence = true;
        }
        Err(error) => return Err(error.error.to_string()),
    }
    Ok(())
}

/// Trace a bounded static neighborhood from a source-verified repository mind.
/// Errors on stale models, invalid or ambiguous symbols/scopes, budgets and persistence failures.
pub fn execute(request: &Request) -> Result<Report, String> {
    validate(request)?;
    let model = store::verified_model(&request.base_dir)?;
    let mut report = build(&model, request)?;
    persist(&model, &mut report)?;
    Ok(report)
}

#[cfg(test)]
#[path = "trace_tests.rs"]
mod tests;
