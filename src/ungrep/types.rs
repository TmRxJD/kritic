use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub base_dir: String,
    #[serde(default)]
    pub config_path: Option<String>,
    /// Explicitly accept a new baseline; retained snapshots are never deleted.
    #[serde(default)]
    pub rebaseline_reason: Option<String>,
    /// Typed classification annotations only; never creates facts or changes beliefs.
    #[serde(default)]
    pub use_kev: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub version: u32,
    pub corpus: Vec<String>,
    #[serde(default = "default_research_plan")]
    pub research_plan: String,
    /// Operator-selected source size limit; total corpus remains capped at 4 MiB.
    #[serde(default = "default_file_bytes")]
    pub max_file_bytes: u64,
    #[serde(default = "default_observations")]
    pub max_observations: usize,
    #[serde(default)]
    pub layers: Vec<Layer>,
    #[serde(default)]
    pub resources: Vec<Resource>,
    #[serde(default)]
    pub forbidden_dependencies: Vec<Boundary>,
    #[serde(default = "min_support")]
    pub min_support: usize,
    #[serde(default = "threshold")]
    pub confidence_threshold: f64,
    #[serde(default = "automatic_state")]
    pub automatic_state_ownership: bool,
}
fn default_research_plan() -> String {
    ".kritic/research.json".into()
}
fn default_file_bytes() -> u64 {
    512 * 1024
}
fn default_observations() -> usize {
    20000
}
fn automatic_state() -> bool {
    true
}
fn min_support() -> usize {
    3
}
fn threshold() -> f64 {
    0.7
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Layer {
    pub id: String,
    pub paths: Vec<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Resource {
    pub id: String,
    pub label: String,
    pub concept: Concept,
    #[serde(default)]
    pub writer_functions: Vec<String>,
    #[serde(default)]
    pub state_types: Vec<String>,
    #[serde(default)]
    pub allowed_layers: Vec<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Boundary {
    pub from: String,
    pub to: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Concept {
    Ownership,
    Dependency,
    Coordination,
    Presentation,
    Persistence,
    BusinessLogic,
    Security,
    TestOnly,
    Utility,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ObservationKind {
    ModuleImport,
    StateWrite,
    StateRead,
    Call,
    Serialize,
    Deserialize,
    ApiBoundary,
    DatabaseAccess,
    FilesystemAccess,
    NetworkAccess,
    UiAction,
    MarkdownHeading,
    MarkdownHeadingCase,
    CodeFence,
    ProseParagraph,
    FunctionDeclaration,
    ExplicitReturn,
    NamedClosureDeclaration,
    ImmediateClosureDeclaration,
    LocalBindingDeclaration,
    LocalBindingRead,
    LocalBindingWrite,
}
/// A lexical source region, independent of accepted resource ownership.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LexicalScope {
    NamedClosure { symbol: String },
    ImmediateClosure { symbol: String },
    UnsupportedClosure { line: usize, column: usize },
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Observation {
    pub id: String,
    pub file: String,
    pub file_sha256: String,
    pub start_line: usize,
    pub end_line: usize,
    pub start_column: usize,
    /// Historical extractor revisions did not record the end column.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_column: Option<usize>,
    pub owner: String,
    pub function: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lexical_scope: Option<LexicalScope>,
    pub kind: ObservationKind,
    pub target: Option<String>,
    pub target_file: Option<String>,
    pub syntax: String,
    pub resolution: String,
    pub conditional: bool,
    pub test_only: bool,
}
/// Assign IDs to completed evidence and keep the first copy of each identical record.
pub(super) fn finalize_observations(observations: &mut Vec<Observation>) {
    let mut seen = HashSet::new();
    observations.retain_mut(|observation| {
        observation.id.clear();
        // A struct containing only strings, integers, booleans and enums of
        // these types is always representable as JSON.
        let evidence = serde_json::to_vec(observation).expect("observation evidence is JSON");
        observation.id = super::hash(&evidence);
        // Compare the evidence bytes, so a hash collision would still fail
        // the relationship index's duplicate-ID check instead of losing data.
        seen.insert(evidence)
    });
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Classification {
    pub observation_id: String,
    pub concept: Concept,
    pub score: f64,
    pub confidence: Option<f64>,
    pub source: String,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RepositoryBelief {
    pub id: String,
    pub statement: String,
    pub resource: String,
    pub owner: String,
    pub compartment: String,
    pub confidence: f64,
    pub supporting_observations: usize,
    pub contradictory_observations: usize,
    pub independent_functions: usize,
    pub supporting_evidence: Vec<String>,
    pub contradictory_evidence: Vec<String>,
    pub status: String,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Finding {
    pub id: String,
    pub category: String,
    pub kind: String,
    pub title: String,
    pub severity: String,
    pub confidence: f64,
    pub belief_id: Option<String>,
    pub compartment: Option<String>,
    pub evidence: Vec<String>,
    pub detail: String,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Coverage {
    pub peak_frontier: usize,
    pub files: usize,
    pub parsed_files: usize,
    pub reused_files: usize,
    pub reused_compartments: usize,
    pub observations: usize,
    pub unresolved_calls: usize,
    pub gaps: Vec<String>,
    pub complete: bool,
    pub observations_complete: bool,
    pub unanalysed_files: Vec<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Report {
    pub tool: String,
    pub advisory: bool,
    pub approval_effect: String,
    pub snapshot: String,
    pub previous_snapshot: Option<String>,
    pub baseline_snapshot: Option<String>,
    pub beliefs: Vec<RepositoryBelief>,
    pub compartments: Vec<Compartment>,
    pub compartment_confidence: BTreeMap<String, Option<f64>>,
    pub new_contradictions: Vec<Contradiction>,
    pub boundary_violations: Vec<Finding>,
    pub repository_mind: RepositoryMind,
    pub top_contradictions: Vec<Finding>,
    pub architectural_drift: Vec<Finding>,
    pub coverage: Coverage,
    pub classification_gaps: Vec<String>,
    pub model_dir: String,
    pub full_result: String,
    pub confidence_basis: String,
    pub omitted: BTreeMap<String, usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CachedFile {
    pub sha256: String,
    pub observations: Vec<Observation>,
    pub gaps: Vec<String>,
    pub observations_complete: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Model {
    pub version: u32,
    /// Analysis semantics may evolve without discarding the accepted baseline/history.
    #[serde(default)]
    pub analysis_revision: u32,
    pub extractor: String,
    pub root: String,
    pub config_hash: String,
    pub manifest_path: String,
    pub catalog_hash: String,
    pub snapshot: String,
    pub baseline_snapshot: Option<String>,
    pub baseline: Vec<RepositoryBelief>,
    pub baseline_edges: Vec<(String, String)>,
    pub baseline_writes: Vec<(String, String)>,
    pub files: BTreeMap<String, CachedFile>,
    pub source_inventory: BTreeMap<String, String>,
    #[serde(default)]
    pub research: Option<super::research::Binding>,
    pub classifications: Vec<Classification>,
    pub classification_requested: bool,
    pub inferred_resources: Vec<Resource>,
    pub report: Report,
}

pub type Belief = RepositoryBelief;
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CompartmentKind {
    Architecture,
    DocumentationStyle,
    CodingStyle,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Compartment {
    pub id: cognitive_core::Id,
    pub name: String,
    pub kind: CompartmentKind,
    pub members: Vec<String>,
    pub observations: Vec<String>,
    pub beliefs: Vec<String>,
    pub contradictions: Vec<String>,
    pub confidence: Option<f64>,
    pub discovery_basis: String,
    pub predecessors: Vec<cognitive_core::Id>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Contradiction {
    pub id: String,
    pub belief_id: Option<String>,
    pub compartment: String,
    pub kind: String,
    pub observation_ids: Vec<String>,
    pub evidence_files: Vec<String>,
    /// Stable syntax-site signature; independent of current compartment placement.
    #[serde(default)]
    pub evidence_sites: Vec<String>,
    pub severity: String,
    pub impact: f64,
    pub first_seen: u64,
    pub last_seen: u64,
    pub status: String,
    pub evidence_snapshots: Vec<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoveredBoundary {
    pub id: String,
    pub from: String,
    pub to: String,
    pub observation_ids: Vec<String>,
    pub writes: usize,
    pub dependencies: usize,
    pub new_since_baseline: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct RepositoryMind {
    pub sequence: u64,
    pub compartments: Vec<Compartment>,
    pub boundaries: Vec<DiscoveredBoundary>,
    pub contradiction_history: Vec<Contradiction>,
    pub provenance: Option<cognitive_core::Provenance>,
}
