use super::*;

#[test]
fn both_seed_directions_and_captured_assignment_survive_32_node_pressure() {
    let mut source = String::from("fn a(){\nlet mut state=0;\n");
    for index in 0..40 {
        source.push_str(&format!("let noise_{index}=0;\n"));
    }
    source.push_str("let execution=(||->Result<(),()>{let mut named=||{\nlet _=state;\n");
    for index in 0..40 {
        source.push_str(&format!("let _=noise_{index};\n"));
    }
    source.push_str("state=1;\n};\nnamed();\nnamed();\nOk(())})();let _=execution;\n}\n");
    let (root, model) = fixture(&source, None);
    let named = model
        .files
        .values()
        .flat_map(|file| &file.observations)
        .find(|o| o.kind == ObservationKind::NamedClosureDeclaration)
        .unwrap()
        .target
        .clone()
        .unwrap();
    let incoming: BTreeSet<_> = model
        .files
        .values()
        .flat_map(|file| &file.observations)
        .filter(|o| o.kind == ObservationKind::Call && o.target.as_ref() == Some(&named))
        .map(|o| o.id.clone())
        .collect();
    assert_eq!(incoming.len(), 2);
    let write=model.files.values().flat_map(|file|&file.observations)
        .find(|o|o.kind==ObservationKind::LocalBindingWrite
            &&matches!(&o.lexical_scope,Some(LexicalScope::NamedClosure{symbol})if symbol==&named))
        .unwrap();
    let mut query = request(&root);
    query.symbol = named;
    query.max_nodes = 32;
    query.max_edges = 64;
    let report = build(&model, &query).unwrap();
    let retained: BTreeSet<_> = report
        .observed_relations
        .iter()
        .map(|edge| edge.observation_id.clone())
        .collect();
    assert!(incoming.is_subset(&retained));
    assert!(retained.contains(&write.id));
    assert_eq!(report.version, "acs-static-trace-v3");
    assert!(report.graph.nodes().len() <= 32);
    assert!(report.graph.edges().len() <= 64);
    assert!(report.excluded_observations["budget_omitted_observation"] > 0);
    for edge in &report.observed_relations {
        let original = model
            .files
            .values()
            .flat_map(|file| &file.observations)
            .find(|o| o.id == edge.observation_id)
            .unwrap();
        assert_eq!(edge.source_sha256, original.file_sha256);
    }
}

#[test]
fn scalar_seed_preserves_multiple_writer_scopes_before_nearby_repeated_reads() {
    let mut source = String::from("fn a(){\nlet mut state=0;\nlet reader=||{\n");
    for _ in 0..60 {
        source.push_str("let _=state;\n");
    }
    source.push_str("};reader();\n");
    source.push_str(&"\n".repeat(80));
    source.push_str(
        "let mut first=||{state=1;};first();\nlet mut second=||{state=2;};second();\n}\n",
    );
    let (root, model) = fixture(&source, None);
    let binding = model
        .files
        .values()
        .flat_map(|file| &file.observations)
        .find(|o| o.kind == ObservationKind::LocalBindingDeclaration)
        .unwrap()
        .target
        .clone()
        .unwrap();
    let expected: BTreeSet<_> = model
        .files
        .values()
        .flat_map(|file| &file.observations)
        .filter(|o| {
            o.kind == ObservationKind::LocalBindingWrite && o.target.as_ref() == Some(&binding)
        })
        .map(|o| o.id.clone())
        .collect();
    assert_eq!(expected.len(), 2);
    let mut query = request(&root);
    query.symbol = binding;
    query.max_nodes = 32;
    query.max_edges = 64;
    let report = build(&model, &query).unwrap();
    let writes: Vec<_> = report
        .observed_relations
        .iter()
        .filter(|r| r.kind == "syntactic_local_assignment")
        .collect();
    let actual: BTreeSet<_> = writes.iter().map(|r| r.observation_id.clone()).collect();
    assert!(expected.is_subset(&actual));
    let writer_scopes: BTreeSet<_> = writes
        .iter()
        .map(|r| report.graph.nodes().get(&r.from).unwrap().summary.clone())
        .collect();
    assert_eq!(writer_scopes.len(), 2);
    assert!(report.graph.nodes().len() <= 32);
    assert!(report.graph.edges().len() <= 64);
    assert!(report.excluded_observations["budget_omitted_observation"] > 0);
    report.graph.validate().unwrap();
}

#[test]
fn role_selection_is_deterministic_under_reordered_observations() {
    let (root, mut model) = fixture(
        "fn a(){crate::b();}\nfn b(){crate::a();}\nfn c(){crate::a();}\n",
        None,
    );
    let query = request(&root);
    let report = build(&model, &query).unwrap();
    for file in model.files.values_mut() {
        file.observations.reverse();
    }
    let reordered = build(&model, &query).unwrap();
    assert_eq!(
        serde_json::to_value(report).unwrap(),
        serde_json::to_value(reordered).unwrap()
    );
}

#[test]
fn actual_iife_trace_has_root_to_immediate_to_named_and_captured_write() {
    let source = "fn work(){} fn a(){let mut last_protector_spawn_wave=0;let execution=(||->Result<(),()>{let mut spawn_requested=||{last_protector_spawn_wave=7;crate::work();};spawn_requested();consume(||{crate::work();});Ok(())})();let _=execution;}";
    let (root, model) = fixture(source, None);
    let closure = model
        .files
        .values()
        .flat_map(|f| &f.observations)
        .find(|o| o.kind == ObservationKind::NamedClosureDeclaration)
        .unwrap()
        .target
        .clone()
        .unwrap();
    let immediate = model
        .files
        .values()
        .flat_map(|f| &f.observations)
        .find(|o| o.kind == ObservationKind::ImmediateClosureDeclaration)
        .unwrap()
        .target
        .clone()
        .unwrap();
    let mut query = request(&root);
    query.symbol = closure.clone();
    let report = build(&model, &query).unwrap();
    let pairs: Vec<_> = report
        .observed_relations
        .iter()
        .map(|edge| {
            (
                report
                    .graph
                    .nodes()
                    .get(&edge.from)
                    .unwrap()
                    .summary
                    .as_str(),
                report.graph.nodes().get(&edge.to).unwrap().summary.as_str(),
            )
        })
        .collect();
    assert!(pairs.contains(&("crate::a", immediate.as_str())));
    assert!(pairs.contains(&(immediate.as_str(), closure.as_str())));
    assert!(!pairs.contains(&("crate::a", closure.as_str())));
    assert!(!pairs.contains(&("crate::a", "crate::work")));
    let work: Vec<_> = pairs
        .iter()
        .filter(|(_, to)| *to == "crate::work")
        .collect();
    assert_eq!(work.len(), 1);
    assert_eq!(work[0].0, closure);
    assert!(
        report
            .observed_relations
            .iter()
            .any(|edge| edge.kind == "syntactic_local_assignment"
                && report.graph.nodes().get(&edge.from).unwrap().summary == closure)
    );
    report.graph.validate().unwrap();
}

#[test]
fn trace_does_not_confuse_parsing_with_complete_observation_coverage() {
    let (root, model) = fixture("fn a(){crate::b();unknown!();}\nfn b(){}\n", None);
    assert!(model.report.coverage.complete);
    assert!(!model.report.coverage.observations_complete);
    let trace = build(&model, &request(&root)).unwrap();
    assert!(!trace.model_coverage_complete);
    assert_eq!(summary(&trace).unwrap()["coverage_complete"], false);
}

#[test]
fn compact_trace_preserves_purpose_and_evidence_without_dumping_the_graph() {
    let (root, model) = fixture("fn a(){crate::b();}\nfn b(){crate::a();}\n", None);
    let full = build(&model, &request(&root)).unwrap();
    let compact = summary(&full).unwrap();
    assert!(compact.get("graph").is_none());
    assert_eq!(compact["graph_summary"]["nodes"], full.graph.nodes().len());
    assert!(!compact["routes"].as_array().unwrap().is_empty());
    assert!(serde_json::to_vec(&compact).unwrap().len() <= 8000);
    full.graph.validate().unwrap();
}

fn fixture(source: &str, other: Option<&str>) -> (std::path::PathBuf, Model) {
    let scratch = crate::test_support::fixture_root("kritic-trace-test-20261130");
    fs::create_dir_all(&scratch).unwrap();
    let root = tempfile::Builder::new()
        .prefix("case-")
        .tempdir_in(scratch)
        .unwrap()
        .keep();
    fs::write(root.join(".scratch.json"), serde_json::to_vec(&serde_json::json!({
        "owner":"kritic-trace-tests", "purpose":"Disposable bounded graph trace regression fixture",
        "created":chrono::Utc::now().to_rfc3339(), "disposable":true,
    })).unwrap()).unwrap();
    fs::create_dir_all(root.join("src")).unwrap();
    fs::create_dir_all(root.join(".kritic")).unwrap();
    fs::write(root.join("src/lib.rs"), source).unwrap();
    if let Some(other) = other {
        fs::write(root.join("src/other.rs"), other).unwrap();
    }
    fs::write(
        root.join(".kritic/ungrep.toml"),
        "version = 1\ncorpus = [\"src\"]\n",
    )
    .unwrap();
    let prepared = super::super::prepare(
        &super::super::Request {
            base_dir: root.to_string_lossy().into_owned(),
            config_path: None,
            rebaseline_reason: None,
            use_kev: false,
        },
        super::super::research::tests::validated(&root),
    )
    .unwrap();
    prepared.storage.commit(&prepared.model).unwrap();
    let model = prepared.model.clone();
    drop(prepared);
    (root, model)
}

fn request(root: &Path) -> Request {
    Request {
        base_dir: root.to_string_lossy().into_owned(),
        symbol: "crate::a".into(),
        compartments: Vec::new(),
        direction: Direction::Both,
        max_depth: 2,
        max_nodes: 32,
        max_edges: 64,
    }
}

#[test]
fn cyclic_calls_terminate_with_exact_evidence_backed_acs_edges() {
    let (root, model) = fixture("fn a() { crate::b(); }\nfn b() { crate::a(); }\n", None);
    let report = build(&model, &request(&root)).unwrap();
    assert_eq!(report.observed_relations.len(), 2);
    assert_eq!(report.graph.nodes().len(), 4);
    assert_eq!(report.graph.edges().len(), 4);
    report.graph.validate().unwrap();
    for relation in &report.observed_relations {
        let observation = model
            .files
            .values()
            .flat_map(|file| &file.observations)
            .find(|observation| observation.id == relation.observation_id)
            .unwrap();
        assert_eq!(relation.source_sha256, observation.file_sha256);
        assert_eq!(relation.start_line, observation.start_line);
        assert!(
            report
                .graph
                .edges()
                .iter()
                .any(|edge| edge.from == relation.from && edge.to == relation.evidence_node)
        );
        assert!(
            report
                .graph
                .edges()
                .iter()
                .any(|edge| edge.from == relation.evidence_node && edge.to == relation.to)
        );
        for edge in
            report.graph.edges().iter().filter(|edge| {
                edge.from == relation.evidence_node || edge.to == relation.evidence_node
            })
        {
            assert!(
                edge.provenance
                    .parents
                    .contains(&Id::new(observation.id.clone()).unwrap())
            );
        }
    }
}

#[test]
fn recursion_is_represented_without_invalid_acs_self_edges() {
    let (root, model) = fixture("fn a() { crate::a(); }\n", None);
    let report = build(&model, &request(&root)).unwrap();
    assert_eq!(report.observed_relations.len(), 1);
    assert_eq!(report.graph.nodes().len(), 2);
    assert_eq!(report.graph.edges().len(), 2);
    assert!(report.graph.edges().iter().all(|edge| edge.from != edge.to));
    let relation = &report.observed_relations[0];
    assert_eq!(relation.from, relation.to);
    report.graph.validate().unwrap();
}

#[test]
fn deterministic_order_does_not_depend_on_observation_order() {
    let (root, mut model) = fixture(
        "fn a() { crate::b(); crate::c(); }\nfn b() { crate::c(); }\nfn c() {}\n",
        None,
    );
    let query = request(&root);
    let first = build(&model, &query).unwrap();
    for file in model.files.values_mut() {
        file.observations.reverse();
    }
    let reversed = build(&model, &query).unwrap();
    assert_eq!(
        serde_json::to_value(first).unwrap(),
        serde_json::to_value(reversed).unwrap()
    );
}

#[test]
fn default_scope_denies_cross_compartment_edges_until_explicitly_expanded() {
    let (root, model) = fixture(
        "mod other;\nfn a() { crate::other::b(); }\n",
        Some("pub fn b() {}\n"),
    );
    let mut query = request(&root);
    let bounded = build(&model, &query).unwrap();
    assert_eq!(bounded.graph.nodes().len(), 1);
    assert!(bounded.observed_relations.is_empty());
    assert_eq!(bounded.blocked_boundary_observations, 1);
    assert!(bounded.next_step.contains("explicit scope expansion"));
    query.compartments = model
        .report
        .compartments
        .iter()
        .filter(|compartment| compartment.kind == CompartmentKind::Architecture)
        .map(|compartment| compartment.id.to_string())
        .collect();
    let expanded = build(&model, &query).unwrap();
    assert_eq!(expanded.observed_relations.len(), 1);
    assert_eq!(expanded.blocked_boundary_observations, 0);
    let home = membership(&model, "src/lib.rs").unwrap().unwrap();
    query.compartments.retain(|id| id != home.id.as_str());
    assert!(
        build(&model, &query)
            .unwrap_err()
            .contains("excludes the seed")
    );
}

#[test]
fn stale_inventory_is_rejected_before_trace_publication() {
    let (root, _) = fixture("fn a() {}\n", None);
    let query = request(&root);
    fs::write(root.join("src/lib.rs"), "fn a() { let changed = 1; }\n").unwrap();
    assert!(
        execute(&query)
            .unwrap_err()
            .contains("source inventory is stale")
    );
    assert!(!root.join(".kritic/ungrep/traces").exists());
}

#[test]
fn stale_provenance_is_rejected_before_manifest_or_trace_publication() {
    let (root, _) = fixture("fn a() {}\n", None);
    fs::write(
        root.join(".kritic/ungrep.toml"),
        "version = 1\ncorpus = [\"src\"]\nmin_support = 4\n",
    )
    .unwrap();
    let error = execute(&request(&root)).unwrap_err();
    assert!(
        error.contains("required companion hash mismatch"),
        "{error}"
    );
    assert!(!root.join(".kritic/ungrep/traces").exists());
}

#[test]
fn stale_manifest_is_rejected_with_current_provenance_before_trace_publication() {
    let (root, mut model) = fixture("fn a() {}\n", None);
    fs::write(
        root.join(".kritic/ungrep.toml"),
        "version = 1\ncorpus = [\"src\"]\nmin_support = 4\n",
    )
    .unwrap();
    // Refresh only provenance; do not regenerate the deliberately stale analysis model.
    let validated = super::super::research::tests::validated(&root);
    model.research = Some(validated.binding);
    // Publish a distinct synthetic snapshot; immutable original evidence stays intact.
    model.snapshot = super::super::hash(&serde_json::to_vec(&model).unwrap());
    model.report.snapshot = model.snapshot.clone();
    let storage = super::super::store::Storage::open(&root.canonicalize().unwrap()).unwrap();
    storage.commit(&model).unwrap();
    drop(storage);
    let error = execute(&request(&root)).unwrap_err();
    assert!(error.contains("manifest is stale"), "{error}");
    assert!(!root.join(".kritic/ungrep/traces").exists());
}

#[test]
fn disconnected_symbols_never_enter_the_materialized_graph() {
    let (root, model) = fixture(
        "fn a() { crate::b(); }\nfn b() {}\nfn unrelated() { crate::unrelated(); }\n",
        None,
    );
    let report = build(&model, &request(&root)).unwrap();
    assert_eq!(report.graph.nodes().len(), 3);
    assert!(
        report
            .graph
            .nodes()
            .values()
            .all(|node| !node.summary.contains("unrelated"))
    );
    assert_eq!(report.observed_relations.len(), 1);
}

#[test]
fn node_edge_and_depth_limits_apply_to_the_actual_graph() {
    let (root, model) = fixture(
        "fn a() { crate::b(); }\nfn b() { crate::c(); }\nfn c() {}\n",
        None,
    );
    let mut query = request(&root);
    query.direction = Direction::Callees;
    query.max_nodes = 1;
    let nodes = build(&model, &query).unwrap();
    assert_eq!(nodes.graph.nodes().len(), 1);
    assert!(nodes.graph.edges().is_empty());
    assert!(nodes.budget_limits_reached.contains("max_nodes"));
    query.max_nodes = 32;
    query.max_edges = 1;
    let edges = build(&model, &query).unwrap();
    assert!(edges.graph.edges().is_empty());
    assert!(edges.budget_limits_reached.contains("max_edges"));
    query.max_edges = 64;
    query.max_depth = 1;
    let depth = build(&model, &query).unwrap();
    assert_eq!(depth.observed_relations.len(), 1);
    assert!(depth.depth_limit_reached);
    assert!(
        depth
            .graph
            .nodes()
            .values()
            .all(|node| node.summary != "crate::c")
    );
}

#[test]
fn callers_and_callees_keep_static_edge_direction() {
    let (root, model) = fixture(
        "fn a() { crate::b(); }\nfn b() { crate::c(); }\nfn c() {}\n",
        None,
    );
    let mut query = request(&root);
    query.symbol = "crate::b".into();
    query.direction = Direction::Callers;
    let callers = build(&model, &query).unwrap();
    assert_eq!(callers.observed_relations.len(), 1);
    assert_eq!(
        callers
            .graph
            .get(&callers.observed_relations[0].from)
            .unwrap()
            .summary,
        "crate::a"
    );
    query.direction = Direction::Callees;
    let callees = build(&model, &query).unwrap();
    assert_eq!(callees.observed_relations.len(), 1);
    assert_eq!(
        callees
            .graph
            .get(&callees.observed_relations[0].to)
            .unwrap()
            .summary,
        "crate::c"
    );
}

#[test]
fn declared_type_seed_traces_reads_and_writes_without_claiming_dataflow() {
    let (root, model) = fixture(
        "struct State { value: u32 }\nfn a(state: &mut State) { state.value = 1; }\nfn read(state: &State) { let value = state.value; }\n",
        None,
    );
    let mut query = request(&root);
    query.symbol = "crate::State".into();
    query.direction = Direction::Callers;
    let report = build(&model, &query).unwrap();
    assert!(
        report
            .observed_relations
            .iter()
            .any(|relation| relation.kind == "syntactic_state_read")
    );
    assert!(
        report
            .observed_relations
            .iter()
            .any(|relation| relation.kind == "syntactic_state_write")
    );
    assert!(
        report
            .coverage_gaps
            .iter()
            .any(|gap| gap.contains("no execution order"))
    );
}

#[test]
fn conditional_test_only_and_unresolved_relations_remain_explicit_gaps() {
    let (root, mut model) = fixture("fn a() { crate::b(); }\nfn b() {}\n", None);
    let relation = model
        .files
        .get_mut("src/lib.rs")
        .unwrap()
        .observations
        .iter_mut()
        .find(|observation| observation.kind == ObservationKind::Call)
        .unwrap();
    relation.conditional = true;
    let conditional = build(&model, &request(&root)).unwrap();
    assert!(conditional.observed_relations.is_empty());
    assert_eq!(conditional.excluded_observations["conditional"], 1);
    let relation = model
        .files
        .get_mut("src/lib.rs")
        .unwrap()
        .observations
        .iter_mut()
        .find(|observation| observation.kind == ObservationKind::Call)
        .unwrap();
    relation.conditional = false;
    relation.target_file = None;
    let unresolved = build(&model, &request(&root)).unwrap();
    assert!(unresolved.observed_relations.is_empty());
    assert_eq!(unresolved.excluded_observations["unresolved_endpoint"], 1);
}

#[test]
fn relevant_belief_and_historical_contradiction_references_remain_scoped() {
    let (root, mut model) = fixture("fn a() { crate::b(); }\nfn b() {}\n", None);
    let observation = model.files["src/lib.rs"]
        .observations
        .iter()
        .find(|observation| observation.kind == ObservationKind::Call)
        .unwrap()
        .id
        .clone();
    let home = membership(&model, "src/lib.rs")
        .unwrap()
        .unwrap()
        .id
        .to_string();
    let belief_id = super::super::hash(b"trace test belief");
    model
        .report
        .beliefs
        .push(super::super::types::RepositoryBelief {
            id: belief_id.clone(),
            statement: "test-only observed ownership".into(),
            resource: "test-resource".into(),
            owner: "crate::a".into(),
            compartment: home.clone(),
            confidence: 0.5,
            supporting_observations: 1,
            contradictory_observations: 0,
            independent_functions: 1,
            supporting_evidence: vec![observation.clone()],
            contradictory_evidence: Vec::new(),
            status: "observed_pattern".into(),
        });
    model
        .report
        .repository_mind
        .contradiction_history
        .push(super::super::types::Contradiction {
            id: "history-one".into(),
            belief_id: Some(belief_id.clone()),
            compartment: home,
            kind: "test-conflict".into(),
            observation_ids: vec![observation],
            evidence_files: vec!["src/lib.rs".into()],
            evidence_sites: vec![],
            severity: "medium".into(),
            impact: 0.1,
            first_seen: 1,
            last_seen: 1,
            status: "resolved".into(),
            evidence_snapshots: vec![model.snapshot.clone()],
        });
    let report = build(&model, &request(&root)).unwrap();
    assert!(
        report
            .belief_references
            .iter()
            .any(|reference| reference.id == belief_id)
    );
    assert!(
        report
            .contradiction_references
            .iter()
            .any(|reference| reference.id == "history-one" && reference.status == "resolved")
    );
}

#[test]
fn immutable_trace_reuse_and_tamper_detection_preserve_evidence() {
    let (root, _) = fixture("fn a() { crate::b(); }\nfn b() {}\n", None);
    let query = request(&root);
    let first = execute(&query).unwrap();
    let again = execute(&query).unwrap();
    assert_eq!(first.trace_id, again.trace_id);
    assert!(again.reused_evidence);
    fs::write(&first.evidence_path, "tampered").unwrap();
    assert!(
        execute(&query)
            .unwrap_err()
            .contains("immutable evidence collision")
    );
    assert_eq!(fs::read(&first.evidence_path).unwrap(), b"tampered");
}

#[test]
fn invalid_bounds_and_unknown_seeds_or_scopes_fail_closed() {
    let (root, model) = fixture("fn a() {}\n", None);
    let mut query = request(&root);
    query.max_depth = 5;
    assert!(build(&model, &query).unwrap_err().contains("Trace bounds"));
    query.max_depth = 2;
    query.symbol = "crate::unknown".into();
    assert!(
        build(&model, &query)
            .unwrap_err()
            .contains("not an observed")
    );
    query.symbol = "crate::a".into();
    query.compartments = vec!["invented".into()];
    assert!(build(&model, &query).unwrap_err().contains("selector"));
}

fn relevance_fixture_source() -> String {
    let mut source = String::from(
        "fn a() {}\nfn check_work() {}\nfn recovery() {}\nfn rng() {}\nfn caller() {\n",
    );
    for _ in 0..24 {
        source.push_str("crate::check_work();\n");
    }
    source.push_str(&"\n".repeat(80));
    source.push_str("crate::recovery();\ncrate::a();\ncrate::rng();\n}\n");
    source
}

#[test]
fn bounded_trace_prefers_near_entry_distinct_targets_to_repeated_siblings() {
    let source = relevance_fixture_source();
    let (root, model) = fixture(&source, None);
    let mut query = request(&root);
    query.max_nodes = 9;
    query.max_edges = 8;
    let report = build(&model, &query).unwrap();
    let targets: Vec<_> = report
        .observed_relations
        .iter()
        .map(|edge| report.graph.nodes().get(&edge.to).unwrap().summary.as_str())
        .collect();
    assert!(targets.contains(&"crate::recovery"));
    assert!(targets.contains(&"crate::rng"));
    assert_eq!(
        targets
            .iter()
            .filter(|name| **name == "crate::check_work")
            .count(),
        1
    );
    assert_eq!(report.observed_relations[0].to, report.seed_node);
    assert!(report.graph.nodes().len() <= query.max_nodes);
    assert!(report.graph.edges().len() <= query.max_edges);
    assert!(report.excluded_observations["budget_omitted_observation"] >= 23);
    assert_eq!(
        summary(&report).unwrap()["excluded_observations"]["budget_omitted_observation"],
        report.excluded_observations["budget_omitted_observation"]
    );
    for edge in &report.observed_relations {
        let observed = model
            .files
            .values()
            .flat_map(|file| &file.observations)
            .find(|observation| observation.id == edge.observation_id)
            .unwrap();
        assert_eq!(edge.source_sha256, observed.file_sha256);
    }
}

#[test]
fn source_proximity_keeps_recovery_and_rng_before_far_unique_check_work() {
    let (root, model) = fixture(&relevance_fixture_source(), None);
    let mut query = request(&root);
    query.max_nodes = 7;
    query.max_edges = 6;
    let report = build(&model, &query).unwrap();
    let targets: Vec<_> = report
        .observed_relations
        .iter()
        .map(|edge| report.graph.nodes().get(&edge.to).unwrap().summary.as_str())
        .collect();
    assert!(targets.contains(&"crate::recovery"));
    assert!(targets.contains(&"crate::rng"));
    assert!(!targets.contains(&"crate::check_work"));
    assert!(
        summary(&report).unwrap()["selection_basis"]
            .as_str()
            .unwrap()
            .contains("not execution order")
    );
}

#[test]
fn deferred_sites_remain_individual_evidence_when_the_budget_allows() {
    let (root, mut model) = fixture(
        "fn a(){}\nfn b(){}\nfn caller(){crate::a();crate::b();crate::b();}\n",
        None,
    );
    let query = request(&root);
    let full = build(&model, &query).unwrap();
    assert_eq!(full.observed_relations.len(), 3);
    let targets: Vec<_> = full
        .observed_relations
        .iter()
        .map(|edge| full.graph.nodes().get(&edge.to).unwrap().summary.as_str())
        .collect();
    assert_eq!(
        targets.iter().filter(|name| **name == "crate::b").count(),
        2
    );
    for file in model.files.values_mut() {
        file.observations.reverse();
    }
    let reordered = build(&model, &query).unwrap();
    assert_eq!(
        serde_json::to_value(&full).unwrap(),
        serde_json::to_value(&reordered).unwrap()
    );
}

#[test]
fn named_closure_and_captured_binding_are_traceable_without_enclosing_body_edges() {
    let source = "fn work(){} fn a(){let mut last=0;let mut spawn_requested=||{last=1;let _=last;crate::work();};spawn_requested();consume(||{crate::work();});}";
    let (root, model) = fixture(source, None);
    let closure = model
        .files
        .values()
        .flat_map(|f| &f.observations)
        .find(|o| o.kind == ObservationKind::NamedClosureDeclaration)
        .unwrap()
        .target
        .clone()
        .unwrap();
    let mut query = request(&root);
    query.symbol = closure.clone();
    let report = build(&model, &query).unwrap();
    assert_eq!(report.seed, closure);
    assert!(
        report
            .observed_relations
            .iter()
            .any(|edge| edge.kind == "syntactic_local_assignment")
    );
    let work_edges: Vec<_> = report
        .observed_relations
        .iter()
        .filter(|edge| report.graph.nodes().get(&edge.to).unwrap().summary == "crate::work")
        .collect();
    assert_eq!(work_edges.len(), 1);
    assert_eq!(
        report
            .graph
            .nodes()
            .get(&work_edges[0].from)
            .unwrap()
            .summary,
        closure
    );
    let local = model
        .files
        .values()
        .flat_map(|f| &f.observations)
        .find(|o| o.kind == ObservationKind::LocalBindingDeclaration)
        .unwrap()
        .target
        .clone()
        .unwrap();
    query.symbol = local;
    assert!(
        build(&model, &query)
            .unwrap()
            .observed_relations
            .iter()
            .any(|edge| edge.kind == "syntactic_local_assignment")
    );
    report.graph.validate().unwrap();
}
