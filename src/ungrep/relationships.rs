//! Derived, evidence-backed static relationships. A verified handle is invocation-local.
use super::{
    CompartmentKind, Model, Observation, ObservationKind,
    relationship_resolver::{Symbol, source, target},
    store,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

const SEMANTICS: &str = "ungrep-relationships-v1";
fn depth() -> usize {
    1
}
fn fanout() -> usize {
    8
}
fn nodes() -> usize {
    32
}
fn edges() -> usize {
    64
}
fn examined() -> usize {
    1024
}
fn bytes() -> usize {
    8000
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Call,
    Import,
    StateRead,
    StateWrite,
    LocalReference,
    LocalAssignment,
}
impl Kind {
    fn of(kind: ObservationKind) -> Option<Self> {
        match super::relationship_resolver::relation_kind(kind)? {
            "syntactic_call" => Some(Self::Call),
            "syntactic_import" => Some(Self::Import),
            "syntactic_state_read" => Some(Self::StateRead),
            "syntactic_state_write" => Some(Self::StateWrite),
            "syntactic_local_reference" => Some(Self::LocalReference),
            "syntactic_local_assignment" => Some(Self::LocalAssignment),
            _ => None,
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Operation {
    #[default]
    Neighbors,
    Dependents,
    Sharedstate,
    Boundaryviolations,
    Explain,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    #[default]
    Outgoing,
    Incoming,
    Both,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields, tag = "kind", rename_all = "snake_case")]
pub enum Seed {
    Compartment { id: String },
    File { path: String },
    Symbol { file: String, name: String },
    Evidence { id: String },
}
/// Bounded exact query. Discovery does not activate another compartment.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub base_dir: String,
    #[serde(default)]
    pub operation: Operation,
    pub seed: Seed,
    /// None selects incoming for dependents, outgoing otherwise.
    #[serde(default)]
    pub direction: Option<Direction>,
    #[serde(default)]
    pub kinds: Vec<Kind>,
    /// Exact compartment IDs. Empty permits discovery, never source activation.
    #[serde(default)]
    pub compartments: Vec<String>,
    #[serde(default = "depth")]
    pub max_depth: usize,
    #[serde(default = "fanout")]
    pub max_fanout: usize,
    #[serde(default = "nodes")]
    pub max_nodes: usize,
    #[serde(default = "edges")]
    pub max_edges: usize,
    #[serde(default = "edges")]
    pub max_evidence: usize,
    #[serde(default = "examined")]
    pub max_examined: usize,
    #[serde(default = "bytes")]
    pub max_bytes: usize,
}
impl Request {
    fn validate(&self) -> Result<(), String> {
        if self.max_depth > 4
            || !(1..=32).contains(&self.max_fanout)
            || !(1..=64).contains(&self.max_nodes)
            || !(1..=128).contains(&self.max_edges)
            || !(1..=128).contains(&self.max_evidence)
            || !(1..=4096).contains(&self.max_examined)
            || !(2000..=16000).contains(&self.max_bytes)
            || self.compartments.len() > 64
            || self.kinds.len() > 6
        {
            return Err("Relationship budgets require depth0..4, fanout1..32, nodes1..64, edges/evidence1..128, examined1..4096, bytes2000..16000".into());
        }
        Ok(())
    }
}
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ExactSymbol {
    pub file: String,
    pub name: String,
}
impl From<Symbol> for ExactSymbol {
    fn from(s: Symbol) -> Self {
        Self {
            file: s.file,
            name: s.name,
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Site {
    pub observation_id: String,
    pub kind: Option<Kind>,
    pub source: Option<ExactSymbol>,
    pub target: Option<ExactSymbol>,
    pub from: Option<String>,
    pub to: Option<String>,
    /// Resolved syntax, unresolved endpoint, ambiguous membership, or unsupported syntax.
    pub status: String,
    pub conditional: bool,
    pub test_only: bool,
    pub boundary_id: Option<String>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Shard {
    fingerprint: String,
    sites: Vec<Site>,
}
/// Versioned derived data only. Canonical observations/beliefs remain in Model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Index {
    semantics: String,
    model_hash: String,
    pub snapshot: String,
    pub sequence: u64,
    shards: BTreeMap<String, Shard>,
    sites: BTreeMap<String, Site>,
    locations: BTreeMap<String, (String, usize)>,
    membership: BTreeMap<String, Vec<String>>,
    outgoing: BTreeMap<String, Vec<String>>,
    incoming: BTreeMap<String, Vec<String>>,
    #[serde(with = "symbol_map")]
    symbol_out: BTreeMap<ExactSymbol, Vec<String>>,
    #[serde(with = "symbol_map")]
    symbol_in: BTreeMap<ExactSymbol, Vec<String>>,
    files: BTreeMap<String, Vec<String>>,
    findings: BTreeMap<String, Vec<usize>>,
    finding_ids: BTreeMap<String, usize>,
    belief_refs: BTreeMap<String, Vec<String>>,
    pub coverage: BTreeMap<String, usize>,
}
mod symbol_map {
    use super::*;
    pub fn serialize<S: serde::Serializer>(
        map: &BTreeMap<ExactSymbol, Vec<String>>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        map.iter().collect::<Vec<_>>().serialize(serializer)
    }
    pub fn deserialize<'de, D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> Result<BTreeMap<ExactSymbol, Vec<String>>, D::Error> {
        let pairs = Vec::<(ExactSymbol, Vec<String>)>::deserialize(deserializer)?;
        let count = pairs.len();
        let map: BTreeMap<_, _> = pairs.into_iter().collect();
        if map.len() != count {
            return Err(serde::de::Error::custom("duplicate exact symbol map key"));
        }
        Ok(map)
    }
}
fn digest<T: Serialize>(value: &T) -> Result<String, String> {
    Ok(super::hash(
        &serde_json::to_vec(value).map_err(|e| e.to_string())?,
    ))
}
fn push<K: Ord>(map: &mut BTreeMap<K, Vec<String>>, key: K, id: &str) {
    map.entry(key).or_default().push(id.into());
}
fn member(membership: &BTreeMap<String, Vec<String>>, file: &str) -> Option<String> {
    let ids = membership.get(file)?;
    (ids.len() == 1).then(|| ids[0].clone())
}
impl Index {
    /// Safely reuse unchanged source shards; changed membership/config/resolver invalidates all.
    /// Incoming target hash changes invalidate their referring source shards.
    pub fn build(model: &Model, previous: Option<&Self>) -> Result<Self, String> {
        let mut membership: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for c in model
            .report
            .compartments
            .iter()
            .filter(|c| c.kind == CompartmentKind::Architecture)
        {
            for f in &c.members {
                membership
                    .entry(f.clone())
                    .or_default()
                    .push(c.id.to_string());
            }
        }
        for ids in membership.values_mut() {
            ids.sort();
            ids.dedup();
        }
        let global = digest(&(
            SEMANTICS,
            &model.root,
            model.analysis_revision,
            &model.extractor,
            &model.config_hash,
            &model.catalog_hash,
            &membership,
            &model.report.repository_mind.boundaries,
        ))?;
        let mut index = Self {
            semantics: SEMANTICS.into(),
            model_hash: digest(model)?,
            snapshot: model.snapshot.clone(),
            sequence: model.report.repository_mind.sequence,
            shards: BTreeMap::new(),
            sites: BTreeMap::new(),
            locations: BTreeMap::new(),
            membership,
            outgoing: BTreeMap::new(),
            incoming: BTreeMap::new(),
            symbol_out: BTreeMap::new(),
            symbol_in: BTreeMap::new(),
            files: BTreeMap::new(),
            findings: BTreeMap::new(),
            finding_ids: BTreeMap::new(),
            belief_refs: BTreeMap::new(),
            coverage: BTreeMap::new(),
        };
        for (path, file) in &model.files {
            let targets: BTreeMap<_, _> = file
                .observations
                .iter()
                .filter_map(|o| o.target_file.as_ref())
                .map(|f| (f, model.source_inventory.get(f)))
                .collect();
            let fingerprint = digest(&(&global, file, &targets))?;
            let shard = if let Some(old) = previous
                .filter(|p| p.semantics == SEMANTICS)
                .and_then(|p| p.shards.get(path))
                .filter(|s| s.fingerprint == fingerprint)
            {
                old.clone()
            } else {
                let mut sites = Vec::new();
                for o in &file.observations {
                    let kind = Kind::of(o.kind);
                    let source = source(o).map(ExactSymbol::from);
                    let target = target(o).map(ExactSymbol::from);
                    let from = source
                        .as_ref()
                        .and_then(|s| member(&index.membership, &s.file));
                    let to = target
                        .as_ref()
                        .and_then(|s| member(&index.membership, &s.file));
                    let ambiguous = [source.as_ref(), target.as_ref()]
                        .into_iter()
                        .flatten()
                        .any(|s| index.membership.get(&s.file).is_some_and(|v| v.len() > 1));
                    let status = if kind.is_none() {
                        "unsupported"
                    } else if ambiguous {
                        "ambiguous"
                    } else if source.is_none() || target.is_none() || from.is_none() || to.is_none()
                    {
                        "unresolved"
                    } else {
                        "resolved"
                    };
                    let boundary_id = model
                        .report
                        .repository_mind
                        .boundaries
                        .iter()
                        .find(|b| {
                            Some(&b.from) == from.as_ref()
                                && Some(&b.to) == to.as_ref()
                                && b.observation_ids.contains(&o.id)
                        })
                        .map(|b| b.id.clone());
                    sites.push(Site {
                        observation_id: o.id.clone(),
                        kind,
                        source,
                        target,
                        from,
                        to,
                        status: status.into(),
                        conditional: o.conditional,
                        test_only: o.test_only,
                        boundary_id,
                    });
                }
                sites.sort_by(|a, b| a.observation_id.cmp(&b.observation_id));
                Shard { fingerprint, sites }
            };

            for (position, o) in file.observations.iter().enumerate() {
                if index
                    .locations
                    .insert(o.id.clone(), (path.clone(), position))
                    .is_some()
                {
                    return Err("Relationship index refuses duplicate observation IDs".into());
                }
            }
            for site in &shard.sites {
                *index.coverage.entry(site.status.clone()).or_default() += 1;
                if site.conditional {
                    *index.coverage.entry("conditional".into()).or_default() += 1;
                }
                if site.test_only {
                    *index.coverage.entry("test_only".into()).or_default() += 1;
                }
                push(&mut index.files, path.clone(), &site.observation_id);
                if let Some(s) = &site.source {
                    push(&mut index.symbol_out, s.clone(), &site.observation_id);
                }
                if let Some(s) = &site.target {
                    push(&mut index.symbol_in, s.clone(), &site.observation_id);
                }
                if site.kind.is_some() {
                    if let Some(c) = &site.from {
                        push(&mut index.outgoing, c.clone(), &site.observation_id);
                    }
                    if let Some(c) = &site.to {
                        push(&mut index.incoming, c.clone(), &site.observation_id);
                    }
                }
                index
                    .sites
                    .insert(site.observation_id.clone(), site.clone());
            }
            index.shards.insert(path.clone(), shard);
        }
        for belief in &model.report.beliefs {
            for id in belief
                .supporting_evidence
                .iter()
                .chain(&belief.contradictory_evidence)
            {
                push(&mut index.belief_refs, id.clone(), &belief.id);
            }
        }
        for ids in index.belief_refs.values_mut() {
            ids.sort();
            ids.dedup();
        }
        for (position, f) in model.report.boundary_violations.iter().enumerate() {
            index.finding_ids.insert(f.id.clone(), position);
            let mut compartments = BTreeSet::new();
            if let Some(c) = &f.compartment {
                compartments.insert(c.clone());
            }
            for id in &f.evidence {
                if let Some(s) = index.sites.get(id) {
                    compartments.extend(s.from.iter().chain(&s.to).cloned());
                }
            }
            for c in compartments {
                index.findings.entry(c).or_default().push(position);
            }
        }
        for map in [&mut index.outgoing, &mut index.incoming, &mut index.files] {
            for ids in map.values_mut() {
                ids.sort();
                ids.dedup();
            }
        }
        for map in [&mut index.symbol_out, &mut index.symbol_in] {
            for ids in map.values_mut() {
                ids.sort();
                ids.dedup();
            }
        }
        Ok(index)
    }
    pub(crate) fn validate_binding(
        &self,
        model: &Model,
        serialized_model_hash: &str,
    ) -> Result<(), String> {
        if self.semantics != SEMANTICS
            || self.snapshot != model.snapshot
            || self.sequence != model.report.repository_mind.sequence
            || self.model_hash != serialized_model_hash
        {
            return Err("Relationship index semantics/model binding mismatch; preserve evidence and refresh analysis".into());
        }
        Ok(())
    }
    fn observation<'a>(&self, model: &'a Model, id: &str) -> Option<&'a Observation> {
        let (file, n) = self.locations.get(id)?;
        model.files.get(file)?.observations.get(*n)
    }
}
/// One verification for one immutable read-only invocation. Do not cache across requests
/// or use after writes; drop and open a new handle after any relevant mutation.
pub struct VerifiedSnapshot {
    model: Model,
    index: Index,
    persisted: bool,
}
impl VerifiedSnapshot {
    pub fn open(base_dir: &str) -> Result<Self, String> {
        let (model, index) = store::verified_relationships(base_dir)?;
        let persisted = index.is_some();
        let index = match index {
            Some(i) => i,
            None => Index::build(&model, None)?,
        };
        // Storage validated the exact immutable model.json bytes. Re-serialization is not
        // a byte identity oracle (notably for floating point belief scores).
        Ok(Self {
            model,
            index,
            persisted,
        })
    }
    /// Query the verified immutable view without rereading sources. Freshness is as-of open.
    pub fn query(&self, request: &Request) -> Result<Response, String> {
        if std::path::Path::new(&request.base_dir)
            .canonicalize()
            .map_err(|e| e.to_string())?
            .to_string_lossy()
            != self.model.root
        {
            return Err("Relationship request root differs from verified snapshot".into());
        }
        query(&self.model, &self.index, request, self.persisted)
    }
    pub fn snapshot(&self) -> &str {
        &self.model.snapshot
    }
}
#[derive(Debug, Clone, Serialize)]
pub struct Evidence {
    pub site: Site,
    pub observation: Observation,
    pub target_sha256: Option<String>,
    pub belief_ids: Vec<String>,
    pub omitted_belief_references: usize,
}
#[derive(Debug, Serialize)]
pub struct Response {
    pub semantics: String,
    pub snapshot: String,
    pub sequence: u64,
    pub validity: String,
    pub persisted_index: bool,
    pub applied: Request,
    pub direction: Direction,
    pub coverage: BTreeMap<String, usize>,
    pub source_coverage_complete: bool,
    pub examined: usize,
    pub nodes: Vec<String>,
    pub records: Vec<Evidence>,
    /// Existing findings only, kept distinct from syntax observations and beliefs.
    pub findings: Vec<super::Finding>,
    pub truncation: BTreeSet<String>,
    pub complete_within_requested_scope: bool,
    pub evidence_basis: String,
}
fn evidence(model: &Model, index: &Index, id: &str) -> Option<Evidence> {
    let site = index.sites.get(id)?.clone();
    let observation = index.observation(model, id)?.clone();
    let target_sha256 = site
        .target
        .as_ref()
        .and_then(|s| model.source_inventory.get(&s.file))
        .cloned();
    let refs = index.belief_refs.get(id).map(Vec::as_slice).unwrap_or(&[]);
    let belief_ids = refs.iter().take(8).cloned().collect();
    let omitted_belief_references = refs.len().saturating_sub(8);
    Some(Evidence {
        site,
        observation,
        target_sha256,
        belief_ids,
        omitted_belief_references,
    })
}
fn selected(seed: &Seed, index: &Index) -> Result<(String, Option<ExactSymbol>), String> {
    match seed {
        Seed::Compartment { id } => {
            if !index.membership.values().any(|v| v.contains(id)) {
                return Err("Unknown architecture compartment ID".into());
            }
            Ok((id.clone(), None))
        }
        Seed::File { path } => {
            store::relative(path)?;
            let c = member(&index.membership, path)
                .ok_or("Unknown or ambiguous architecture file membership")?;
            Ok((c, None))
        }
        Seed::Symbol { file, name } => {
            store::relative(file)?;
            let s = ExactSymbol {
                file: file.clone(),
                name: name.clone(),
            };
            if !index.symbol_out.contains_key(&s) && !index.symbol_in.contains_key(&s) {
                return Err("Unknown exact file/symbol identity".into());
            }
            let c =
                member(&index.membership, file).ok_or("Unknown or ambiguous symbol membership")?;
            Ok((c, Some(s)))
        }
        Seed::Evidence { id } => {
            let site = index
                .sites
                .get(id)
                .ok_or("Unknown observation/relationship ID")?;
            Ok((
                site.from
                    .clone()
                    .or_else(|| site.to.clone())
                    .unwrap_or_default(),
                None,
            ))
        }
    }
}
fn query(
    model: &Model,
    index: &Index,
    request: &Request,
    persisted: bool,
) -> Result<Response, String> {
    request.validate()?;
    let direction = request
        .direction
        .unwrap_or(if request.operation == Operation::Dependents {
            Direction::Incoming
        } else {
            Direction::Outgoing
        });
    let allowed: BTreeSet<_> = request.compartments.iter().cloned().collect();
    for id in &allowed {
        if !index.membership.values().any(|v| v.contains(id)) {
            return Err(format!("Unknown allowed architecture compartment: {id}"));
        }
    }
    let mut response=Response{semantics:SEMANTICS.into(),snapshot:index.snapshot.clone(),sequence:index.sequence,validity:"source_verified_as_of_invocation_open; immutable view; reverify after writes".into(),persisted_index:persisted,applied:request.clone(),direction,coverage:index.coverage.clone(),source_coverage_complete:model.report.coverage.complete&&model.report.coverage.observations_complete,examined:0,nodes:Vec::new(),records:Vec::new(),findings:Vec::new(),truncation:BTreeSet::new(),complete_within_requested_scope:false,evidence_basis:"Observed static syntax only; no runtime causality, aliases, activation, or inferred dependency facts. Belief references retain their own status/confidence. Unresolved/unsupported coverage is explicit.".into()};
    let (seed, symbol) = if request.operation == Operation::Explain {
        if let Seed::Evidence { id } = &request.seed
            && let Some(position) = index.finding_ids.get(id)
        {
            let finding = &model.report.boundary_violations[*position];
            if finding.evidence.len() > request.max_evidence
                || finding.evidence.len() > request.max_examined
                || finding.evidence.len() > request.max_edges
            {
                return Err("Finding evidence exceeds requested evidence/examined budget".into());
            }
            for id in &finding.evidence {
                if let Some(e) = evidence(model, index, id) {
                    if !allowed.is_empty()
                        && e.site
                            .from
                            .iter()
                            .chain(&e.site.to)
                            .any(|c| !allowed.contains(c))
                    {
                        return Err("Finding evidence lies outside allowed compartments".into());
                    }
                    response.records.push(e);
                } else {
                    return Err(
                        "Finding evidence is unavailable in indexed observation coverage".into(),
                    );
                }
            }
            response.nodes = endpoint_nodes(&response.records).into_iter().collect();
            if response.nodes.len() > request.max_nodes {
                return Err("Finding endpoints exceed requested node budget".into());
            }
            response.examined = response.records.len();
            response.findings.push(finding.clone());
            finish(&mut response, request.max_bytes)?;
            return Ok(response);
        }
        selected(&request.seed, index)?
    } else {
        selected(&request.seed, index)?
    };
    if !allowed.is_empty() && !allowed.contains(&seed) {
        return Err("Seed lies outside allowed compartments".into());
    }
    if request.operation == Operation::Explain {
        let Seed::Evidence { id } = &request.seed else {
            return Err("Explain requires an exact evidence/finding ID".into());
        };
        response.examined = 1;
        if let Some(e) = evidence(model, index, id) {
            if !allowed.is_empty()
                && e.site
                    .from
                    .iter()
                    .chain(&e.site.to)
                    .any(|c| !allowed.contains(c))
            {
                return Err("Evidence endpoints lie outside allowed compartments".into());
            }
            response.records.push(e);
        }
        response.nodes = endpoint_nodes(&response.records).into_iter().collect();
        if response.nodes.len() > request.max_nodes {
            return Err("Evidence endpoints exceed requested node budget".into());
        }
        finish(&mut response, request.max_bytes)?;
        return Ok(response);
    }
    if request.operation == Operation::Boundaryviolations {
        for position in index.findings.get(&seed).into_iter().flatten() {
            if response.examined >= request.max_examined {
                response.truncation.insert("max_examined".into());
                break;
            }
            response.examined += 1;
            if response.findings.len() >= request.max_edges {
                response.truncation.insert("max_edges".into());
                break;
            }
            let f = &model.report.boundary_violations[*position];
            if f.evidence.len() > request.max_evidence.saturating_sub(response.records.len()) {
                response.truncation.insert("max_evidence".into());
                break;
            }
            if f.evidence.len() > request.max_examined.saturating_sub(response.examined) {
                response.truncation.insert("max_examined".into());
                break;
            }
            if f.evidence.len() > request.max_edges.saturating_sub(response.records.len()) {
                response.truncation.insert("max_edges".into());
                break;
            }
            let mut records = Vec::new();
            let mut omitted = false;
            for id in &f.evidence {
                response.examined += 1;
                if let Some(e) = evidence(model, index, id) {
                    if !allowed.is_empty()
                        && e.site
                            .from
                            .iter()
                            .chain(&e.site.to)
                            .any(|c| !allowed.contains(c))
                    {
                        response.truncation.insert("scope".into());
                        omitted = true;
                        break;
                    }
                    records.push(e);
                } else {
                    response
                        .truncation
                        .insert("unavailable_finding_evidence".into());
                    omitted = true;
                    break;
                }
            }
            if omitted {
                continue;
            }
            let mut nodes = endpoint_nodes(&response.records);
            nodes.extend(endpoint_nodes(&records));
            if nodes.len() > request.max_nodes {
                response.truncation.insert("max_nodes".into());
                continue;
            }
            response.nodes = nodes.into_iter().collect();
            response.records.extend(records);
            response.findings.push(f.clone());
        }
        finish(&mut response, request.max_bytes)?;
        return Ok(response);
    }
    if request.operation == Operation::Sharedstate && symbol.is_none() {
        return Err("Sharedstate requires an exact resolved file/symbol; accepted resource aliases are unsupported".into());
    }
    let mut frontier = VecDeque::from([(seed.clone(), symbol.clone(), 0)]);
    let mut visited = BTreeSet::from([seed.clone()]);
    let mut retained = BTreeSet::new();
    response.nodes.push(seed);
    while let Some((comp, sym, level)) = frontier.pop_front() {
        if level >= request.max_depth {
            response.truncation.insert("max_depth".into());
            continue;
        }
        let shared = request.operation == Operation::Sharedstate;
        let outgoing = if shared {
            None
        } else if let Some(s) = &sym {
            index.symbol_out.get(s)
        } else {
            index.outgoing.get(&comp)
        };
        let incoming = if let Some(s) = &sym {
            index.symbol_in.get(s)
        } else {
            index.incoming.get(&comp)
        };
        let empty = Vec::new();
        let a = if direction != Direction::Incoming && !shared {
            outgoing.unwrap_or(&empty)
        } else {
            &empty
        };
        let b = if direction != Direction::Outgoing || shared {
            incoming.unwrap_or(&empty)
        } else {
            &empty
        };
        let mut ai = 0;
        let mut bi = 0;
        let mut fan = 0;
        while ai < a.len() || bi < b.len() {
            if response.examined >= request.max_examined {
                response.truncation.insert("max_examined".into());
                break;
            }
            let id = if ai < a.len() && (bi >= b.len() || a[ai] <= b[bi]) {
                let id = &a[ai];
                ai += 1;
                if bi < b.len() && b[bi] == *id {
                    bi += 1;
                }
                id
            } else {
                let id = &b[bi];
                bi += 1;
                id
            };
            response.examined += 1;
            let site = &index.sites[id];
            if retained.contains(id) || site.kind.is_none() || site.conditional || site.test_only {
                continue;
            }
            if shared
                && !matches!(
                    site.kind,
                    Some(
                        Kind::StateRead
                            | Kind::StateWrite
                            | Kind::LocalReference
                            | Kind::LocalAssignment
                    )
                )
            {
                continue;
            }
            if request.kinds.is_empty()
                && request.operation == Operation::Dependents
                && !matches!(site.kind, Some(Kind::Call | Kind::Import))
            {
                continue;
            }
            if !request.kinds.is_empty() && !site.kind.is_some_and(|k| request.kinds.contains(&k)) {
                continue;
            }
            if !allowed.is_empty()
                && site
                    .from
                    .iter()
                    .chain(&site.to)
                    .any(|c| !allowed.contains(c))
            {
                response.truncation.insert("scope".into());
                continue;
            }
            if sym.is_none() && site.from == site.to {
                continue;
            }
            if fan >= request.max_fanout {
                response.truncation.insert("max_fanout".into());
                break;
            }
            if response.records.len() >= request.max_edges
                || response.records.len() >= request.max_evidence
            {
                response.truncation.insert("max_edges_or_evidence".into());
                break;
            }
            let next = if site.from.as_deref() == Some(&comp) {
                site.to.clone()
            } else {
                site.from.clone()
            };
            if let Some(next) = &next
                && !visited.contains(next)
                && visited.len() >= request.max_nodes
            {
                response.truncation.insert("max_nodes".into());
                continue;
            }
            if let Some(e) = evidence(model, index, id) {
                response.records.push(e);
                retained.insert(id.clone());
                fan += 1;
            }
            if let Some(next) = next
                && visited.insert(next.clone())
            {
                response.nodes.push(next.clone());
                if !shared && sym.is_none() {
                    frontier.push_back((next, None, level + 1));
                }
            }
        }
        if response.examined >= request.max_examined {
            response.truncation.insert("max_examined".into());
            break;
        }
    }
    finish(&mut response, request.max_bytes)?;
    Ok(response)
}
fn endpoint_nodes(records: &[Evidence]) -> BTreeSet<String> {
    records
        .iter()
        .flat_map(|e| e.site.from.iter().chain(&e.site.to))
        .cloned()
        .collect()
}
fn finish(response: &mut Response, max_bytes: usize) -> Result<(), String> {
    response.complete_within_requested_scope = response.truncation.is_empty();
    while serde_json::to_vec(&response)
        .map_err(|e| e.to_string())?
        .len()
        > max_bytes
    {
        response.truncation.insert("max_bytes".into());
        response.complete_within_requested_scope = false;
        if !response.findings.is_empty() {
            return Err("Relationship byte budget cannot fit finding with its required evidence; increase max_bytes or narrow scope".into());
        }
        if response.records.len() > 1 {
            response.records.pop();
        } else if response.findings.len() > 1 {
            response.findings.pop();
        } else {
            return Err("Relationship byte budget cannot fit required metadata and one evidence-backed record; increase max_bytes or narrow scope".into());
        }
    }
    Ok(())
}
/// Standalone reads verify current source inventory once, then query one immutable snapshot.
pub fn execute(request: &Request) -> Result<Response, String> {
    request.validate()?;
    VerifiedSnapshot::open(&request.base_dir)?.query(request)
}

#[cfg(test)]
#[path = "relationships_tests.rs"]
mod tests;
