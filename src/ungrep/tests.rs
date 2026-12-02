use super::*;
// Existing extraction regressions also traverse full companion and WSNH validation using compact real protocol fixtures.
async fn execute<D: Decider>(request: Request, decider: &D) -> Result<Report, String> {
    let root = std::path::Path::new(&request.base_dir);
    let home = crate::companions::tests::home();
    research::tests::write_plan(root, home);
    super::execute_with_home(request, decider, home).await
}

#[tokio::test]
async fn activation_keeps_inline_evidence_before_additional_belief_summaries() {
    let dir = fixture();
    let mut source = String::new();
    for i in 0..6 {
        source.push_str(&format!("pub struct Extra{i} {{ value:i32 }}\nimpl Extra{i} {{\npub fn first(&mut self) {{self.value=1;}}\npub fn second(&mut self) {{self.value=2;}}\npub fn third(&mut self) {{self.value=3;}}\n}}\n"));
    }
    fs::write(dir.path().join("src/inventory_extra.rs"), source).unwrap();
    let baseline = run(&dir).await;
    assert!(baseline.beliefs.len() > 6);
    let packet = context::execute(
        context::Request {
            base_dir: dir.path().to_string_lossy().into(),
            compartments: vec!["inventory".into()],
            question: None,
            use_kev: false,
            max_bytes: 6000,
        },
        &Classifier::new(),
    )
    .await
    .unwrap();
    assert!(serde_json::to_vec(&packet).unwrap().len() <= 6000);
    assert!(packet.omissions["beliefs"] > 0);
    assert!(!packet.beliefs.is_empty() && !packet.supporting_observations.is_empty());
    for belief in &packet.beliefs {
        assert!(
            packet
                .supporting_observations
                .iter()
                .any(|o| belief.supporting_evidence.contains(&o.id)
                    || belief.contradictory_evidence.contains(&o.id)),
            "{} lacks inline evidence",
            belief.id
        );
    }
}

#[tokio::test]
async fn larger_observation_budget_is_explicit_and_has_a_hard_ceiling() {
    let dir = fixture();
    let source = (0..200)
        .map(|i| format!("pub fn helper_{i}(){{}}\n"))
        .collect::<String>();
    fs::write(dir.path().join("src/noise.rs"), source).unwrap();
    let path = dir.path().join(".kritic/ungrep.toml");
    let config = fs::read_to_string(&path).unwrap();
    fs::write(
        &path,
        config.replacen("version=1", "version=1\nmax_observations=128", 1),
    )
    .unwrap();
    let error = execute(request(&dir), &Classifier::new())
        .await
        .unwrap_err();
    assert!(error.contains("observation budget exceeded") && error.contains("> 128"));
    fs::write(
        &path,
        config.replacen("version=1", "version=1\nmax_observations=2048", 1),
    )
    .unwrap();
    assert!(run(&dir).await.coverage.observations > 128);
    fs::write(
        &path,
        config.replacen("version=1", "version=1\nmax_observations=50001", 1),
    )
    .unwrap();
    assert!(
        execute(request(&dir), &Classifier::new())
            .await
            .unwrap_err()
            .contains("max_observations")
    );
}

#[tokio::test]
async fn large_source_requires_explicit_bounded_allowance() {
    let dir = fixture();
    fs::write(
        dir.path().join("src/large.rs"),
        format!("//{}\npub fn helper(){{}}\n", "x".repeat(530000)),
    )
    .unwrap();
    assert!(
        execute(request(&dir), &Classifier::new())
            .await
            .unwrap_err()
            .contains("file budget exceeded")
    );
    let path = dir.path().join(".kritic/ungrep.toml");
    let config = fs::read_to_string(&path).unwrap().replacen(
        "version=1",
        "version=1\nmax_file_bytes=1048576",
        1,
    );
    fs::write(&path, &config).unwrap();
    run(&dir).await;
    assert!(store::verified_model(dir.path().to_str().unwrap()).is_ok());
    fs::write(path, config.replace("1048576", "2097152")).unwrap();
    assert!(
        execute(request(&dir), &Classifier::new())
            .await
            .unwrap_err()
            .contains("max_file_bytes")
    );
}

#[tokio::test]
async fn compartment_split_preserves_accepted_belief_and_contradiction_identity() {
    let dir = fixture();
    for i in 0..14 {
        fs::write(
            dir.path().join(format!("src/inventory_aux_{i}.rs")),
            "pub fn helper(){}\n",
        )
        .unwrap();
    }
    let first = run(&dir).await;
    let accepted = first
        .beliefs
        .iter()
        .find(|b| b.resource == "inventory" && b.owner.ends_with("InventoryService"))
        .unwrap()
        .clone();
    fs::write(dir.path().join("src/inventory_ui.rs"), bad_ui()).unwrap();
    let challenged = run(&dir).await;
    let prior = challenged
        .repository_mind
        .contradiction_history
        .iter()
        .find(|c| c.kind == "ownership_violation" && c.belief_id.as_deref() == Some(&accepted.id))
        .unwrap()
        .clone();
    fs::write(
        dir.path().join("src/inventory_aux_14.rs"),
        "pub fn helper(){}\n",
    )
    .unwrap();
    let split = run(&dir).await;
    let beliefs: Vec<_> = split
        .beliefs
        .iter()
        .filter(|b| b.resource == accepted.resource && b.owner == accepted.owner)
        .collect();
    assert_eq!(beliefs.len(), 1);
    assert_eq!(beliefs[0].id, accepted.id);
    assert_ne!(beliefs[0].compartment, accepted.compartment);
    let retained = split
        .repository_mind
        .contradiction_history
        .iter()
        .find(|c| c.id == prior.id)
        .unwrap();
    assert_eq!(retained.status, "active");
    assert_eq!(retained.first_seen, prior.first_seen);
    assert_eq!(retained.compartment, beliefs[0].compartment);
    let packet = context::execute(
        context::Request {
            base_dir: dir.path().to_string_lossy().into(),
            compartments: vec!["inventory_service".into()],
            question: None,
            use_kev: false,
            max_bytes: 16000,
        },
        &Classifier::new(),
    )
    .await
    .unwrap();
    assert!(packet.beliefs.iter().any(|b| b.id == accepted.id));
    assert!(packet.contradictions.iter().any(|c| c.id == prior.id));
    fs::rename(
        dir.path().join("src/inventory_ui.rs"),
        dir.path().join("src/inventory_ui.ts"),
    )
    .unwrap();
    let opaque = run(&dir).await;
    assert_eq!(
        opaque
            .repository_mind
            .contradiction_history
            .iter()
            .find(|c| c.id == prior.id)
            .unwrap()
            .status,
        "not_observed_incomplete"
    );
}

#[tokio::test]
async fn analysis_upgrade_refreshes_sources_without_erasing_accepted_memory() {
    let dir = fixture();
    let baseline = run(&dir).await;
    fs::write(dir.path().join("src/inventory_ui.rs"), bad_ui()).unwrap();
    let challenged = run(&dir).await;
    let root = dir.path().canonicalize().unwrap();
    let (legacy_path, legacy_bytes) = {
        let storage = store::Storage::open(&root).unwrap();
        let mut legacy = storage.previous.as_ref().unwrap().clone();
        legacy.analysis_revision = 6;
        legacy.extractor = "ungrep-rust-ast-v1".into();
        for observation in legacy.files.values_mut().flat_map(|f| &mut f.observations) {
            observation.end_column = None;
        }
        legacy.snapshot = hash(b"legacy-analysis-fixture");
        legacy.report.snapshot = legacy.snapshot.clone();
        let mut encoded = serde_json::to_string(&legacy).unwrap();
        for observation in legacy.files.values().flat_map(|f| &f.observations) {
            let old_id = hash(format!("legacy:{}", observation.id).as_bytes());
            encoded = encoded.replace(&format!("\"{}\"", observation.id), &format!("\"{old_id}\""));
        }
        let legacy: Model = serde_json::from_str(&encoded).unwrap();
        storage.commit(&legacy).unwrap();
        let path = storage
            .directory
            .join("snapshots")
            .join(legacy.snapshot)
            .join("model.json");
        let bytes = fs::read(&path).unwrap();
        (path, bytes)
    };
    assert!(
        store::verified_model(root.to_str().unwrap())
            .unwrap_err()
            .contains("analysis revision is stale")
    );
    let refreshed = run(&dir).await;
    assert_eq!(refreshed.baseline_snapshot, baseline.baseline_snapshot);
    assert_eq!(refreshed.coverage.reused_files, 0);
    assert!(refreshed.new_contradictions.is_empty());
    assert_eq!(fs::read(legacy_path).unwrap(), legacy_bytes);
    assert!(refreshed.repository_mind.sequence > challenged.repository_mind.sequence);
    for contradiction in challenged.repository_mind.contradiction_history {
        assert!(
            refreshed
                .repository_mind
                .contradiction_history
                .iter()
                .any(|c| c.id == contradiction.id && c.first_seen == contradiction.first_seen)
        );
    }
    assert_eq!(
        store::verified_model(root.to_str().unwrap())
            .unwrap()
            .analysis_revision,
        store::ANALYSIS_REVISION
    );
}

#[tokio::test]
async fn conditional_imports_are_not_definitive_targets() {
    let dir = fixture();
    fs::write(dir.path().join("src/a.rs"), "pub fn save(){}\n").unwrap();
    fs::write(dir.path().join("src/b.rs"), "pub fn save(){}\n").unwrap();
    fs::write(dir.path().join("src/conditional.rs"),"#[cfg(feature=\"a\")] use crate::a::save;\n#[cfg(not(feature=\"a\"))] use crate::b::save;\npub fn run(){save();}\n").unwrap();
    let report = run(&dir).await;
    assert!(!report.coverage.observations_complete);
    let model = store::Storage::open(&dir.path().canonicalize().unwrap())
        .unwrap()
        .previous
        .unwrap();
    let obs = &model.files["src/conditional.rs"].observations;
    assert!(
        obs.iter()
            .filter(|o| o.kind == ObservationKind::ModuleImport)
            .all(|o| o.conditional)
    );
    assert!(
        obs.iter()
            .filter(|o| o.kind == ObservationKind::Call)
            .all(|o| o.target.is_none())
    );
}
#[test]
fn module_paths_preserve_directory_segments_and_reject_colliding_roots() {
    assert_eq!(extract::module("src/main/worker.rs"), "crate::main::worker");
    assert_eq!(extract::module("src/lib/worker.rs"), "crate::lib::worker");
    assert_eq!(extract::module("src/main/mod.rs"), "crate::main");
    let ast = syn::parse_file("fn helper(){}").unwrap();
    assert!(
        extract::Catalog::build(&[
            ("src/lib.rs".into(), ast.clone()),
            ("src/main.rs".into(), ast)
        ])
        .err()
        .unwrap()
        .contains("ambiguous")
    );
}
#[tokio::test]
async fn opaque_replacement_keeps_contradiction_unresolved_locally() {
    let dir = fixture();
    run(&dir).await;
    fs::write(dir.path().join("src/inventory_ui.rs"), bad_ui()).unwrap();
    let bad = run(&dir).await;
    let net = bad
        .beliefs
        .iter()
        .find(|b| b.resource == "network")
        .unwrap()
        .compartment
        .clone();
    let network_confidence = bad.compartment_confidence[&net];
    fs::write(
        dir.path().join("src/inventory_ui.rs"),
        "pub fn render(state:&mut crate::domain::InventoryState){unknown_write!(state);}\n",
    )
    .unwrap();
    let unknown = run(&dir).await;
    assert!(unknown.coverage.complete);
    assert!(!unknown.coverage.observations_complete);
    assert!(
        unknown
            .repository_mind
            .contradiction_history
            .iter()
            .any(|c| c.status == "not_observed_incomplete")
    );
    assert_eq!(network_confidence, unknown.compartment_confidence[&net]);
    fs::write(dir.path().join("src/inventory_ui.rs"), good_ui()).unwrap();
    let fixed = run(&dir).await;
    assert!(
        fixed
            .repository_mind
            .contradiction_history
            .iter()
            .all(|c| c.status != "not_observed_incomplete")
    );
}
#[test]
fn directory_enumeration_budgets_the_frontier_before_allocation() {
    let dir = fixture();
    let large = dir.path().join("large");
    fs::create_dir(&large).unwrap();
    for n in 0..4100 {
        fs::write(large.join(format!("file-{n}.txt")), []).unwrap();
    }
    let manifest: Manifest = toml::from_str("version=1\ncorpus=[\"large\"]\n").unwrap();
    let mut coverage = Coverage::default();
    let error = store::collect(
        &dir.path().canonicalize().unwrap(),
        &manifest,
        &mut coverage,
    )
    .unwrap_err();
    assert!(error.contains("directory budget"));
    assert!(coverage.peak_frontier <= 4096);
}
#[tokio::test]
async fn typed_compartment_selection_is_validated_and_actually_runs() {
    struct Selector;
    impl Decider for Selector {
        async fn decide(
            &self,
            _: &serde_json::Value,
            q: &BTreeMap<String, Question>,
        ) -> Result<Decision, String> {
            let choice = q["compartment"]
                .criteria
                .as_ref()
                .unwrap()
                .as_object()
                .unwrap()
                .keys()
                .next()
                .unwrap()
                .clone();
            Ok(Decision {
                answers: BTreeMap::from([(
                    "compartment".into(),
                    Answer {
                        value: 0.95,
                        choice: Some(choice),
                        probabilities: None,
                        confidence: 0.95,
                    },
                )]),
                truncated: false,
                latency_ms: 0,
                input_tokens: 0,
            })
        }
    }
    let dir = fixture();
    run(&dir).await;
    let r = context::execute(
        context::Request {
            base_dir: dir.path().to_string_lossy().into(),
            compartments: vec![],
            question: Some("Understand inventory ownership".into()),
            use_kev: true,
            max_bytes: 6000,
        },
        &Selector,
    )
    .await
    .unwrap();
    assert_eq!(r.selected_by, "typed_classifier");
    assert_eq!(r.compartments.len(), 1);
    assert_eq!(r.routing_confidence, Some(0.95));
}

#[tokio::test]
async fn activation_reconstructs_bounded_knowledge_without_conversation_and_rejects_new_sources() {
    let dir = fixture();
    let before = run(&dir).await;
    let req = context::Request {
        base_dir: dir.path().to_string_lossy().into(),
        compartments: vec!["inventory".into()],
        question: None,
        use_kev: false,
        max_bytes: 6000,
    };
    let result = context::execute(req.clone(), &Classifier::new())
        .await
        .unwrap();
    assert_eq!(result.snapshot, before.snapshot);
    assert!(!result.beliefs.is_empty());
    assert!(!result.supporting_observations.is_empty());
    assert!(serde_json::to_vec(&result).unwrap().len() <= 6000);
    fs::write(
        dir.path().join("src/another_writer.rs"),
        "pub fn update(s:&mut crate::domain::InventoryState){s.saved=9;}",
    )
    .unwrap();
    assert!(
        context::execute(req, &Classifier::new())
            .await
            .unwrap_err()
            .contains("source inventory is stale")
    );
}

#[tokio::test]
async fn automatic_state_ownership_does_not_require_handwritten_resource_beliefs() {
    let dir = fixture();
    fs::write(
        dir.path().join(".kritic/ungrep.toml"),
        "version=1\ncorpus=[\"src\"]\n",
    )
    .unwrap();
    let baseline = run(&dir).await;
    assert!(
        baseline
            .beliefs
            .iter()
            .any(|b| b.statement.contains("InventoryState"))
    );
    fs::write(dir.path().join("src/inventory_ui.rs"), bad_ui()).unwrap();
    let changed = run(&dir).await;
    assert!(
        changed
            .architectural_drift
            .iter()
            .any(|f| f.kind == "ownership_violation")
    );
    assert!(
        changed
            .architectural_drift
            .iter()
            .any(|f| f.kind == "cross_boundary_write")
    );
}

#[tokio::test]
async fn documentation_style_is_persistent_local_and_uses_the_continuity_parser() {
    let dir = fixture();
    let manifest = dir.path().join(".kritic/ungrep.toml");
    let text = fs::read_to_string(&manifest).unwrap();
    fs::write(
        &manifest,
        text.replace("corpus=[\"src\"]", "corpus=[\"src\",\"guide.md\"]"),
    )
    .unwrap();
    fs::write(dir.path().join("guide.md"),"### Installing first\n\nText.\n\n### Installing next\n\nText.\n\n### Installing last\n\n```rust\n# not a heading\n```\n").unwrap();
    let initial = run(&dir).await;
    assert!(
        initial
            .compartments
            .iter()
            .any(|c| c.kind == CompartmentKind::DocumentationStyle)
    );
    assert!(
        initial
            .beliefs
            .iter()
            .any(|b| b.resource == "style:heading_depth:3")
    );
    let network = initial
        .beliefs
        .iter()
        .find(|b| b.resource == "network")
        .unwrap()
        .confidence;
    fs::write(
        dir.path().join("guide.md"),
        "## Installing first\n\nText.\n\n## Installing next\n\nText.\n\n## Installing last\n",
    )
    .unwrap();
    let changed = run(&dir).await;
    assert!(
        changed
            .architectural_drift
            .iter()
            .any(|f| f.kind == "continuity_violation")
    );
    assert_eq!(
        network,
        changed
            .beliefs
            .iter()
            .find(|b| b.resource == "network")
            .unwrap()
            .confidence
    );
}

#[tokio::test]
async fn incomplete_scan_does_not_resolve_contradictions_or_poison_other_compartments() {
    let dir = fixture();
    run(&dir).await;
    fs::write(dir.path().join("src/inventory_ui.rs"), bad_ui()).unwrap();
    let bad = run(&dir).await;
    let network = bad
        .beliefs
        .iter()
        .find(|b| b.resource == "network")
        .unwrap()
        .compartment
        .clone();
    let strength = bad.compartment_confidence[&network];
    fs::rename(
        dir.path().join("src/inventory_ui.rs"),
        dir.path().join("src/inventory_ui.ts"),
    )
    .unwrap();
    let partial = run(&dir).await;
    assert!(!partial.coverage.complete);
    assert!(
        partial
            .repository_mind
            .contradiction_history
            .iter()
            .any(|c| c.status == "not_observed_incomplete")
    );
    assert_eq!(strength, partial.compartment_confidence[&network]);
    fs::remove_file(dir.path().join("src/inventory_ui.ts")).unwrap();
    fs::write(dir.path().join("src/inventory_ui.rs"), good_ui()).unwrap();
    let fixed = run(&dir).await;
    assert!(
        fixed
            .repository_mind
            .contradiction_history
            .iter()
            .all(|c| c.status != "not_observed_incomplete")
    );
}

#[tokio::test]
async fn changed_import_alias_invalidates_cached_resolutions() {
    let dir = fixture();
    fs::write(
        dir.path().join("src/alias.rs"),
        "use std::fs as storage;\npub fn write(){storage::write(\"data\",\"x\").unwrap();}\n",
    )
    .unwrap();
    let first = run(&dir).await;
    assert!(first.coverage.files > 0);
    fs::write(dir.path().join("src/alias.rs"),"mod storage {pub fn write(_: &str,_:&str){}}\npub fn write(){storage::write(\"data\",\"x\");}\n").unwrap();
    run(&dir).await;
    let model = store::Storage::open(&dir.path().canonicalize().unwrap())
        .unwrap()
        .previous
        .unwrap();
    assert!(
        !model.files["src/alias.rs"]
            .observations
            .iter()
            .any(|o| o.kind == ObservationKind::FilesystemAccess)
    );
}
use crate::kev::{Answer, Decision, Question};
use std::{
    fs,
    sync::atomic::{AtomicUsize, Ordering},
};
pub(super) struct Classifier {
    calls: AtomicUsize,
    invalid: bool,
}
impl Classifier {
    pub(super) fn new() -> Self {
        Self {
            calls: AtomicUsize::new(0),
            invalid: false,
        }
    }
}
impl Decider for Classifier {
    fn model_identity(&self) -> Option<String> {
        Some("fixture-classifier".into())
    }
    async fn decide(
        &self,
        _: &serde_json::Value,
        _: &BTreeMap<String, Question>,
    ) -> Result<Decision, String> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        Ok(Decision {
            answers: BTreeMap::from([(
                "concept".into(),
                Answer {
                    value: 1.0,
                    choice: Some(
                        if self.invalid {
                            "invent_architecture"
                        } else {
                            "utility"
                        }
                        .into(),
                    ),
                    probabilities: None,
                    confidence: 1.0,
                },
            )]),
            truncated: false,
            latency_ms: 0,
            input_tokens: 0,
        })
    }
}
pub(super) struct Fixture(std::path::PathBuf);
impl Fixture {
    pub(super) fn path(&self) -> &std::path::Path {
        &self.0
    }
}
pub(super) fn fixture() -> Fixture {
    let dir = Fixture(
        tempfile::Builder::new()
            .prefix("source-")
            .tempdir_in(crate::companions::tests::home())
            .unwrap()
            .keep(),
    );
    fs::create_dir_all(dir.path().join("src")).unwrap();
    fs::create_dir_all(dir.path().join(".kritic")).unwrap();
    fs::write(
        dir.path().join(".kritic/ungrep.toml"),
        r#"
version=1
corpus=["src"]
[[layers]]
id="domain"
paths=["src/inventory_service.rs","src/domain.rs","src/networking.rs","src/combat.rs"]
[[layers]]
id="presentation"
paths=["src/inventory_ui.rs"]
[[resources]]
id="inventory"
label="inventory persistence state"
concept="persistence"
state_types=["crate::domain::InventoryState"]
allowed_layers=["domain"]
[[resources]]
id="network"
label="network state"
concept="coordination"
state_types=["crate::domain::NetworkState"]
allowed_layers=["domain"]
[[resources]]
id="damage"
label="damage calculation"
concept="business_logic"
writer_functions=["crate::combat::calculate_damage"]
allowed_layers=["domain"]
[[forbidden_dependencies]]
from="domain"
to="presentation"
"#,
    )
    .unwrap();
    fs::write(
        dir.path().join("src/lib.rs"),
        "mod domain; mod inventory_service; mod inventory_ui; mod networking; mod combat;\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("src/domain.rs"),
        "pub struct InventoryState { pub saved:u32 }\npub struct NetworkState { pub sent:u32 }\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("src/combat.rs"),
        "pub fn calculate_damage(value:u32)->u32 {value*2}\n",
    )
    .unwrap();
    let methods=(0..4).map(|n|format!("pub fn action{n}(state:&mut InventoryState) {{state.saved={n};let _=crate::combat::calculate_damage({n});}}\n")).collect::<String>();
    fs::write(dir.path().join("src/inventory_service.rs"),format!("use crate::domain::InventoryState;\npub struct InventoryService;\nimpl InventoryService {{\n{methods}}}\n")).unwrap();
    fs::write(dir.path().join("src/inventory_ui.rs"), good_ui()).unwrap();
    let methods = (0..4)
        .map(|n| format!("pub fn send{n}(state:&mut NetworkState) {{state.sent={n};}}\n"))
        .collect::<String>();
    fs::write(
        dir.path().join("src/networking.rs"),
        format!("use crate::domain::NetworkState;pub struct Network;impl Network {{{methods}}}"),
    )
    .unwrap();
    dir
}
fn good_ui() -> &'static str {
    "use crate::domain::InventoryState;\npub fn render(state:&InventoryState)->u32 {state.saved}\n"
}
fn bad_ui() -> &'static str {
    "use crate::domain::InventoryState;\npub fn render(state:&mut InventoryState)->u32 {state.saved=99;crate::combat::calculate_damage(state.saved)}\n"
}
pub(super) fn request(dir: &Fixture) -> Request {
    Request {
        base_dir: dir.path().to_string_lossy().into(),
        config_path: None,
        rebaseline_reason: None,
        use_kev: false,
    }
}
async fn run(dir: &Fixture) -> Report {
    execute(request(dir), &Classifier::new()).await.unwrap()
}

#[tokio::test]
async fn baseline_then_real_ui_writes_challenge_beliefs_without_approval_veto() {
    let dir = fixture();
    let first = run(&dir).await;
    assert!(
        first
            .beliefs
            .iter()
            .any(|b| b.resource == "inventory" && b.owner.ends_with("InventoryService"))
    );
    assert!(
        !first
            .architectural_drift
            .iter()
            .any(|f| f.kind == "ownership_violation")
    );
    fs::write(dir.path().join("src/inventory_ui.rs"), bad_ui()).unwrap();
    let second = run(&dir).await;
    for kind in [
        "ownership_violation",
        "duplicate_ownership",
        "responsibility_leak",
        "layer_boundary_violation",
    ] {
        assert!(
            second.architectural_drift.iter().any(|f| f.kind == kind),
            "missing {kind}"
        );
    }
    assert_eq!(second.approval_effect, "none");
    assert!(second.advisory);
    let ids: BTreeSet<_> = second
        .new_contradictions
        .iter()
        .flat_map(|c| &c.observation_ids)
        .collect();
    assert!(!ids.is_empty());
    let storage = store::Storage::open(&dir.path().canonicalize().unwrap()).unwrap();
    let model = storage.previous.unwrap();
    for id in ids {
        assert!(
            model
                .files
                .values()
                .flat_map(|f| &f.observations)
                .any(|o| &o.id == id)
        );
    }
}
#[tokio::test]
async fn confidence_is_local_and_contradictions_have_permanent_resolution_history() {
    let dir = fixture();
    let first = run(&dir).await;
    let network = first
        .beliefs
        .iter()
        .find(|b| b.resource == "network")
        .unwrap();
    let id = network.compartment.clone();
    let before = first.compartment_confidence[&id];
    fs::write(dir.path().join("src/inventory_ui.rs"), bad_ui()).unwrap();
    let bad = run(&dir).await;
    assert_eq!(before, bad.compartment_confidence[&id]);
    fs::write(dir.path().join("src/inventory_ui.rs"), good_ui()).unwrap();
    let resolved = run(&dir).await;
    assert!(
        resolved
            .repository_mind
            .contradiction_history
            .iter()
            .any(|c| c.status == "resolved" && c.first_seen < c.last_seen + 1)
    );
    assert!(bad.repository_mind.contradiction_history.iter().all(|old| {
        resolved
            .repository_mind
            .contradiction_history
            .iter()
            .any(|c| c.id == old.id)
    }));
}
#[tokio::test]
async fn unchanged_inputs_reuse_model_without_classification_or_sequence_growth() {
    let dir = fixture();
    let d = Classifier::new();
    let first = execute(request(&dir), &d).await.unwrap();
    let next = execute(request(&dir), &d).await.unwrap();
    assert_eq!(first.snapshot, next.snapshot);
    assert_eq!(next.coverage.parsed_files, 0);
    assert_eq!(next.coverage.reused_files, next.coverage.files);
    assert_eq!(d.calls.load(Ordering::Relaxed), 0);
}
#[tokio::test]
async fn kev_only_annotates_and_invalid_labels_cannot_create_architecture() {
    let dir = fixture();
    let first = run(&dir).await;
    let mut r = request(&dir);
    r.use_kev = true;
    let d = Classifier {
        calls: AtomicUsize::new(0),
        invalid: true,
    };
    let after = execute(r, &d).await.unwrap();
    assert!(d.calls.load(Ordering::Relaxed) > 0);
    assert!(!after.classification_gaps.is_empty());
    assert_eq!(
        first
            .beliefs
            .iter()
            .map(|b| (&b.owner, b.confidence))
            .collect::<Vec<_>>(),
        after
            .beliefs
            .iter()
            .map(|b| (&b.owner, b.confidence))
            .collect::<Vec<_>>()
    );
}
#[tokio::test]
async fn comments_and_strings_are_not_writes_and_conditional_functions_are_not_ownership() {
    let dir = fixture();
    fs::write(dir.path().join("src/inventory_ui.rs"),"// state.saved=99\npub fn render(){let _=\"state.saved=99\";}\n#[cfg(test)] fn test_write(state:&mut crate::domain::InventoryState){state.saved=99;}\n").unwrap();
    let report = run(&dir).await;
    assert!(
        !report
            .architectural_drift
            .iter()
            .any(|f| f.kind == "layer_boundary_violation")
    );
}
#[tokio::test]
async fn deletion_retracts_support_and_parse_failure_never_reuses_old_facts() {
    let dir = fixture();
    run(&dir).await;
    fs::remove_file(dir.path().join("src/inventory_service.rs")).unwrap();
    let deleted = run(&dir).await;
    assert!(
        deleted
            .beliefs
            .iter()
            .any(|b| b.resource == "inventory" && b.status == "evidence_missing")
    );
    fs::write(dir.path().join("src/inventory_ui.rs"), "pub fn broken(").unwrap();
    let partial = run(&dir).await;
    assert!(!partial.coverage.complete);
    let stored = store::Storage::open(&dir.path().canonicalize().unwrap())
        .unwrap()
        .previous
        .unwrap();
    assert!(!stored.files.contains_key("src/inventory_ui.rs"));
}
#[tokio::test]
async fn manifest_change_requires_explicit_new_baseline_and_preserves_history() {
    let dir = fixture();
    run(&dir).await;
    let p = dir.path().join(".kritic/ungrep.toml");
    let text = fs::read_to_string(&p).unwrap();
    fs::write(p, format!("{text}\n# reviewed change\n")).unwrap();
    assert!(
        execute(request(&dir), &Classifier::new())
            .await
            .unwrap_err()
            .contains("manifest changed")
    );
    let mut r = request(&dir);
    r.rebaseline_reason = Some("Reviewed declaration change".into());
    assert!(execute(r, &Classifier::new()).await.is_ok());
}
#[tokio::test]
async fn pointer_corruption_and_competing_writer_are_explicit_errors() {
    let dir = fixture();
    run(&dir).await;
    let storage = store::Storage::open(&dir.path().canonicalize().unwrap()).unwrap();
    assert!(
        execute(request(&dir), &Classifier::new())
            .await
            .unwrap_err()
            .contains("writer unavailable")
    );
    drop(storage);
    fs::write(
        dir.path().join(".kritic/ungrep/current.json"),
        "{\"snapshot\":\"../../foreign\"}",
    )
    .unwrap();
    assert!(
        execute(request(&dir), &Classifier::new())
            .await
            .unwrap_err()
            .contains("invalid snapshot")
    );
}
