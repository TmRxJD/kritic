use super::*;
use std::{fs, path::PathBuf, time::Instant};

fn fixture() -> (PathBuf, Model) {
    let parent = crate::test_support::fixture_root("relationships");
    fs::create_dir_all(&parent).unwrap();
    let root = tempfile::Builder::new()
        .prefix("case-")
        .tempdir_in(parent)
        .unwrap()
        .keep();
    fs::create_dir_all(root.join("src")).unwrap();
    fs::create_dir_all(root.join(".kritic")).unwrap();
    fs::write(
        root.join(".kritic/ungrep.toml"),
        "version=1\ncorpus=[\"src\"]\n",
    )
    .unwrap();
    fs::write(
        root.join("src/lib.rs"),
        "mod a; mod b; pub fn start(){crate::a::run();}\n",
    )
    .unwrap();
    fs::write(root.join("src/a.rs"),"pub fn run(){crate::b::work();crate::b::work();}\npub fn edit(s:&mut crate::b::State){s.value=1;let _=s.value;}\npub fn local(){let mut state=0;let mut writer=||{state=1;};writer();}\n").unwrap();
    fs::write(
        root.join("src/b.rs"),
        "pub struct State{pub value:i32}\npub fn work(){crate::a::run();}\n",
    )
    .unwrap();
    let request = super::super::Request {
        base_dir: root.to_string_lossy().into(),
        config_path: None,
        rebaseline_reason: None,
        use_kev: false,
    };
    let prepared =
        super::super::prepare(&request, super::super::research::tests::validated(&root)).unwrap();
    let mut model = prepared.model.clone();
    // Explicit fixture partition over actual extracted observations, not inferred facts.
    model.report.compartments = model
        .files
        .keys()
        .map(|path| super::super::Compartment {
            id: cognitive_core::Id::new(super::super::hash(path.as_bytes())).unwrap(),
            name: path.clone(),
            kind: CompartmentKind::Architecture,
            members: vec![path.clone()],
            observations: Vec::new(),
            beliefs: Vec::new(),
            contradictions: Vec::new(),
            confidence: None,
            discovery_basis: "Explicit test partition".into(),
            predecessors: Vec::new(),
        })
        .collect();
    model.report.repository_mind.compartments = model.report.compartments.clone();
    prepared.storage.commit(&model).unwrap();
    drop(prepared);
    (root, model)
}
fn request(root: &std::path::Path) -> Request {
    serde_json::from_value(serde_json::json!({"base_dir":root.to_string_lossy(),"seed":{"kind":"file","path":"src/a.rs"},"max_bytes":16000})).unwrap()
}
fn build_query(model: &Model, request: &Request) -> Response {
    query(model, &Index::build(model, None).unwrap(), request, false).unwrap()
}
#[test]
fn directed_reverse_repeated_sites_and_cycles_use_exact_evidence() {
    let (root, model) = fixture();
    let mut r = request(&root);
    r.kinds = vec![Kind::Call];
    let outgoing = build_query(&model, &r);
    assert_eq!(outgoing.records.len(), 2); // Two distinct lexical call sites, not an aggregate count.
    let actual: Vec<_> = outgoing
        .records
        .iter()
        .map(|e| e.observation.id.clone())
        .collect();
    assert_eq!(actual.iter().collect::<BTreeSet<_>>().len(), actual.len());
    for e in &outgoing.records {
        assert_eq!(
            e.observation.file_sha256,
            model.source_inventory[&e.observation.file]
        );
        assert_eq!(e.site.source.as_ref().unwrap().file, e.observation.file);
    }
    r.operation = Operation::Dependents;
    let incoming = build_query(&model, &r);
    assert_eq!(incoming.direction, Direction::Incoming);
    assert!(
        incoming
            .records
            .iter()
            .any(|e| e.observation.file == "src/lib.rs")
    );
    r.max_depth = 4;
    r.direction = Some(Direction::Both);
    let cycle = build_query(&model, &r);
    assert!(cycle.nodes.len() <= 3);
    assert!(cycle.examined <= r.max_examined);
}
#[test]
fn syntax_beliefs_and_ordinary_boundaries_remain_separate() {
    let (root, mut model) = fixture();
    let before = Index::build(&model, None).unwrap();
    model.report.beliefs.push(super::super::RepositoryBelief {
        id: "invented-belief-fixture".into(),
        statement: "No observed support".into(),
        resource: "unknown".into(),
        owner: "unknown".into(),
        compartment: String::new(),
        confidence: 0.9,
        supporting_observations: 0,
        contradictory_observations: 0,
        independent_functions: 0,
        supporting_evidence: vec![],
        contradictory_evidence: vec![],
        status: "unsupported_fixture".into(),
    });
    let after = Index::build(&model, None).unwrap();
    assert_eq!(before.sites, after.sites);
    let mut r = request(&root);
    r.operation = Operation::Boundaryviolations;
    assert!(build_query(&model, &r).findings.is_empty());
}
#[test]
fn shared_state_has_exact_type_identity_and_no_pair_explosion() {
    let (root, model) = fixture();
    let index = Index::build(&model, None).unwrap();
    let state = index
        .sites
        .values()
        .find(|s| s.kind == Some(Kind::StateWrite) && s.target.is_some())
        .unwrap()
        .target
        .clone()
        .unwrap();
    let mut r = request(&root);
    r.operation = Operation::Sharedstate;
    r.seed = Seed::Symbol {
        file: state.file,
        name: state.name,
    };
    let response = query(&model, &index, &r, false).unwrap();
    assert!(
        response
            .records
            .iter()
            .any(|e| e.site.kind == Some(Kind::StateWrite))
    );
    assert!(
        response
            .records
            .iter()
            .any(|e| e.site.kind == Some(Kind::StateRead))
    );
    assert!(
        response
            .records
            .iter()
            .all(|e| e.site.target == response.records[0].site.target)
    );
}
#[test]
fn lexical_closure_and_binding_identity_match_trace_resolver() {
    let (_, model) = fixture();
    let index = Index::build(&model, None).unwrap();
    for o in model.files.values().flat_map(|f| &f.observations) {
        let s = &index.sites[&o.id];
        assert_eq!(s.source, source(o).map(ExactSymbol::from));
        assert_eq!(s.target, target(o).map(ExactSymbol::from));
    }
    assert!(index.sites.values().any(|s| {
        s.kind == Some(Kind::LocalAssignment)
            && s.source
                .as_ref()
                .is_some_and(|s| s.name.contains("closure"))
    }));
}
#[test]
fn ambiguous_membership_and_unresolved_calls_are_not_guessed() {
    let (root, mut model) = fixture();
    let mut extra = model.report.compartments[0].clone();
    extra.id = cognitive_core::Id::new(super::super::hash(b"ambiguous")).unwrap();
    model.report.compartments.push(extra);
    let index = Index::build(&model, None).unwrap();
    assert!(index.coverage.get("ambiguous").copied().unwrap_or(0) > 0);
    let path = model.report.compartments[0].members[0].clone();
    let mut r = request(&root);
    r.seed = Seed::File { path };
    assert!(
        query(&model, &index, &r, false)
            .unwrap_err()
            .contains("ambiguous")
    );
    assert!(index.coverage.get("unsupported").copied().unwrap_or(0) > 0);
}
#[test]
fn scope_and_all_budgets_validate_before_traversal() {
    let (root, model) = fixture();
    let index = Index::build(&model, None).unwrap();
    let mut r = request(&root);
    r.max_examined = 0;
    assert!(query(&model, &index, &r, false).is_err());
    r.max_examined = 1;
    let bounded = query(&model, &index, &r, false).unwrap();
    assert_eq!(bounded.examined, 1);
    assert!(bounded.truncation.contains("max_examined"));
    r.max_examined = 1024;
    r.max_fanout = 1;
    let fan = query(&model, &index, &r, false).unwrap();
    assert!(fan.records.len() <= 1);
    assert!(fan.truncation.contains("max_fanout"));
    r.compartments = vec![
        model
            .report
            .compartments
            .iter()
            .find(|c| c.members.contains(&"src/a.rs".into()))
            .unwrap()
            .id
            .to_string(),
    ];
    let scoped = query(&model, &index, &r, false).unwrap();
    assert!(scoped.records.iter().all(|e| {
        e.site
            .to
            .as_ref()
            .is_none_or(|c| r.compartments.contains(c))
    }));
    r.max_bytes = 2000;
    match query(&model, &index, &r, false) {
        Ok(v) => assert!(serde_json::to_vec(&v).unwrap().len() <= 2000),
        Err(e) => assert!(e.contains("byte budget")),
    }
}
#[test]
fn conditional_test_and_style_membership_do_not_create_dependency_facts() {
    let (root, mut model) = fixture();
    for o in model
        .files
        .get_mut("src/a.rs")
        .unwrap()
        .observations
        .iter_mut()
    {
        if o.kind == ObservationKind::Call {
            o.conditional = true;
        }
    }
    let mut style = model.report.compartments[0].clone();
    style.kind = CompartmentKind::CodingStyle;
    model.report.compartments.push(style);
    let mut r = request(&root);
    r.kinds = vec![Kind::Call];
    let result = build_query(&model, &r);
    assert!(result.records.is_empty());
}
#[test]
fn incremental_changed_deleted_added_target_and_membership_equal_full_build() {
    let (_, mut model) = fixture();
    let old = Index::build(&model, None).unwrap();
    model
        .files
        .get_mut("src/a.rs")
        .unwrap()
        .observations
        .retain(|o| o.kind != ObservationKind::Call);
    assert_eq!(
        Index::build(&model, Some(&old)).unwrap(),
        Index::build(&model, None).unwrap()
    );
    model.files.remove("src/b.rs");
    model.source_inventory.remove("src/b.rs");
    assert_eq!(
        Index::build(&model, Some(&old)).unwrap(),
        Index::build(&model, None).unwrap()
    );
    model
        .source_inventory
        .insert("src/added.rs".into(), "changed-target-hash".into());
    model.report.compartments[0]
        .members
        .push("src/added.rs".into());
    model.config_hash = "new-config".into();
    model.catalog_hash = "new-catalog".into();
    assert_eq!(
        Index::build(&model, Some(&old)).unwrap(),
        Index::build(&model, None).unwrap()
    );
}
#[test]
fn persisted_corruption_missing_binding_and_old_snapshot_fallback_fail_closed() {
    let (root, _) = fixture();
    let first = VerifiedSnapshot::open(&root.to_string_lossy()).unwrap();
    assert!(first.persisted);
    let current = root.join(".kritic/ungrep/current.json");
    let mut pointer: serde_json::Value =
        serde_json::from_slice(&fs::read(&current).unwrap()).unwrap();
    let path = root
        .join(".kritic/ungrep/snapshots")
        .join(pointer["snapshot"].as_str().unwrap())
        .join("relationship-index.json");
    let bytes = fs::read(&path).unwrap();
    fs::write(&path, b"corrupt").unwrap();
    assert!(
        VerifiedSnapshot::open(&root.to_string_lossy())
            .err()
            .unwrap()
            .contains("hash mismatch")
    );
    fs::write(&path, &bytes).unwrap();
    pointer
        .as_object_mut()
        .unwrap()
        .remove("relationship_index_sha256");
    fs::write(&current, pointer.to_string()).unwrap();
    assert!(
        VerifiedSnapshot::open(&root.to_string_lossy())
            .err()
            .unwrap()
            .contains("without integrity")
    );
    // Remove only this newly created test-owned derivative to model a genuine old snapshot.
    fs::remove_file(&path).unwrap();
    let old = VerifiedSnapshot::open(&root.to_string_lossy()).unwrap();
    assert!(!old.persisted);
}
#[test]
fn invocation_handle_is_immutable_but_new_invocation_rejects_source_changes() {
    let (root, _) = fixture();
    let snapshot = VerifiedSnapshot::open(&root.to_string_lossy()).unwrap();
    let r = request(&root);
    let original = serde_json::to_value(snapshot.query(&r).unwrap()).unwrap();
    fs::write(root.join("src/a.rs"), "pub fn replacement(){}\n").unwrap();
    assert_eq!(
        serde_json::to_value(snapshot.query(&r).unwrap()).unwrap(),
        original
    );
    assert!(VerifiedSnapshot::open(&root.to_string_lossy()).is_err());
}
#[test]
fn persisted_evidence_distinguishes_nested_calls_with_a_shared_start() {
    let (root, _) = fixture();
    fs::write(
        root.join("src/a.rs"),
        "pub fn run() { let call = || {}; call().step().finish(); }",
    )
    .unwrap();
    let analysis = super::super::Request {
        base_dir: root.to_string_lossy().into(),
        config_path: None,
        rebaseline_reason: None,
        use_kev: false,
    };
    let prepared =
        super::super::prepare(&analysis, super::super::research::tests::validated(&root)).unwrap();
    let calls: Vec<_> = prepared.model.files["src/a.rs"]
        .observations
        .iter()
        .filter(|o| o.kind == ObservationKind::Call)
        .cloned()
        .collect();
    assert_eq!(calls.len(), 3);
    assert!(
        calls
            .iter()
            .all(|o| o.start_column == calls[0].start_column)
    );
    assert_eq!(
        calls
            .iter()
            .map(|o| o.end_column)
            .collect::<BTreeSet<_>>()
            .len(),
        3
    );
    let direct = calls.iter().min_by_key(|o| o.end_column).unwrap();
    assert!(direct.target.as_deref().unwrap().contains("closure"));
    assert!(
        calls
            .iter()
            .filter(|o| o.id != direct.id)
            .all(|o| o.target.is_none())
    );
    prepared.storage.commit(&prepared.model).unwrap();
    drop(prepared);

    let snapshot = VerifiedSnapshot::open(&root.to_string_lossy()).unwrap();
    assert!(snapshot.persisted);
    let mut explain = request(&root);
    explain.operation = Operation::Explain;
    for call in calls {
        explain.seed = Seed::Evidence {
            id: call.id.clone(),
        };
        let records = snapshot.query(&explain).unwrap().records;
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].observation.id, call.id);
        assert_eq!(records[0].observation.end_column, call.end_column);
        assert_eq!(records[0].observation.resolution, call.resolution);
    }
}

#[test]
fn evidence_explanation_retains_hash_location_and_original_kind() {
    let (root, model) = fixture();
    let index = Index::build(&model, None).unwrap();
    let id = index
        .sites
        .values()
        .find(|s| s.kind == Some(Kind::Call))
        .unwrap()
        .observation_id
        .clone();
    let mut r = request(&root);
    r.operation = Operation::Explain;
    r.seed = Seed::Evidence { id: id.clone() };
    let explained = query(&model, &index, &r, false).unwrap();
    assert_eq!(explained.records[0].observation.id, id);
    assert!(explained.records[0].observation.start_line > 0);
}
#[test]
fn warm_query_candidate_work_ignores_unrelated_observations_and_is_deterministic() {
    let (root, mut model) = fixture();
    let r = request(&root);
    let small = Index::build(&model, None).unwrap();
    let expected = query(&model, &small, &r, false).unwrap().records.len();
    let verify_start = Instant::now();
    let verified = VerifiedSnapshot::open(&root.to_string_lossy()).unwrap();
    eprintln!(
        "RELATIONSHIP_VERIFY base_model_us={} snapshot={}",
        verify_start.elapsed().as_micros(),
        verified.snapshot()
    );
    let template = model.files["src/b.rs"].observations[0].clone();
    for count in [1000, 10000] {
        let file = model.files.get_mut("src/b.rs").unwrap();
        file.observations.retain(|o| !o.id.starts_with("noise-"));
        for n in 0..count {
            let mut o = template.clone();
            o.id = format!("noise-{n:05}");
            o.function = "crate::noise".into();
            o.kind = ObservationKind::FunctionDeclaration;
            o.target = None;
            o.target_file = None;
            file.observations.push(o);
        }
        let cold = Instant::now();
        let index = Index::build(&model, None).unwrap();
        let build = cold.elapsed();
        let now = Instant::now();
        let response = query(&model, &index, &r, false).unwrap();
        let warm = now.elapsed();
        assert_eq!(response.records.len(), expected);
        assert!(response.examined < 30);
        assert!(response.examined <= r.max_examined);
        let scan_start = Instant::now();
        let scanned = model
            .files
            .values()
            .flat_map(|f| &f.observations)
            .filter(|o| {
                std::hint::black_box(
                    o.file == "src/a.rs" || o.target_file.as_deref() == Some("src/a.rs"),
                )
            })
            .count();
        let scan = scan_start.elapsed();
        eprintln!(
            "RELATIONSHIP_SCAN unrelated={count} scan_us={} examined_all={} selected_candidates={scanned}",
            scan.as_micros(),
            model
                .files
                .values()
                .map(|f| f.observations.len())
                .sum::<usize>()
        );
        let encoded = serde_json::to_vec(&response).unwrap();
        assert_eq!(
            encoded,
            serde_json::to_vec(&query(&model, &index, &r, false).unwrap()).unwrap()
        );
        eprintln!(
            "RELATIONSHIP_PERF unrelated={count} build_us={} warm_us={} examined={} index_bytes={}",
            build.as_micros(),
            warm.as_micros(),
            response.examined,
            serde_json::to_vec(&index).unwrap().len()
        );
    }
}
#[test]
fn actual_source_refresh_removes_old_sites_and_reuses_only_valid_shards() {
    let (root, model) = fixture();
    let old = Index::build(&model, None).unwrap();
    fs::write(
        root.join("src/a.rs"),
        "pub fn changed(){crate::b::work();}\n",
    )
    .unwrap();
    fs::write(root.join("src/extra.rs"), "pub fn added(){}\n").unwrap();
    let req = super::super::Request {
        base_dir: root.to_string_lossy().into(),
        config_path: None,
        rebaseline_reason: None,
        use_kev: false,
    };
    let prepared =
        super::super::prepare(&req, super::super::research::tests::validated(&root)).unwrap();
    let incremental = Index::build(&prepared.model, Some(&old)).unwrap();
    assert_eq!(incremental, Index::build(&prepared.model, None).unwrap());
    assert!(
        !incremental
            .sites
            .values()
            .any(|s| s.source.as_ref().is_some_and(|s| s.name == "crate::a::run"))
    );
    assert!(incremental.shards.contains_key("src/extra.rs"));
    prepared.storage.commit(&prepared.model).unwrap();
    drop(prepared);
    assert!(VerifiedSnapshot::open(&root.to_string_lossy()).is_ok());
}
#[test]
fn finding_explanations_are_distinct_evidence_bound_and_scope_limited() {
    let (root, mut model) = fixture();
    let initial = Index::build(&model, None).unwrap();
    let site = initial
        .sites
        .values()
        .find(|s| {
            s.kind == Some(Kind::Call) && s.from != s.to && s.from.is_some() && s.to.is_some()
        })
        .unwrap();
    let id = site.observation_id.clone();
    let compartment = site.from.clone().unwrap();
    model
        .report
        .boundary_violations
        .push(super::super::Finding {
            id: "configured-violation-fixture".into(),
            category: "architecture".into(),
            kind: "layer_boundary_violation".into(),
            title: "Explicit forbidden direction fixture".into(),
            severity: "medium".into(),
            confidence: 1.0,
            belief_id: None,
            compartment: Some(compartment.clone()),
            evidence: vec![id.clone()],
            detail: "Explicit fixture policy; ordinary boundary remains distinct".into(),
        });
    let index = Index::build(&model, None).unwrap();
    let mut r = request(&root);
    r.operation = Operation::Boundaryviolations;
    r.seed = Seed::Compartment { id: compartment };
    let findings = query(&model, &index, &r, false).unwrap();
    assert_eq!(findings.findings.len(), 1);
    assert_eq!(findings.records[0].observation.id, id);
    r.operation = Operation::Explain;
    r.seed = Seed::Evidence {
        id: "configured-violation-fixture".into(),
    };
    let explained = query(&model, &index, &r, false).unwrap();
    assert_eq!(explained.records[0].observation.id, id);
    r.compartments = vec![site.from.clone().unwrap()];
    assert!(
        query(&model, &index, &r, false)
            .unwrap_err()
            .contains("outside")
    );
}
#[test]
fn high_degree_symbol_hub_obeys_examined_node_and_byte_caps() {
    let (root, mut model) = fixture();
    let original = model.files["src/a.rs"]
        .observations
        .iter()
        .find(|o| o.kind == ObservationKind::Call && o.target_file.as_deref() == Some("src/b.rs"))
        .unwrap()
        .clone();
    for n in 0..1000 {
        let mut o = original.clone();
        o.id = format!("hub-{n:04}");
        model
            .files
            .get_mut("src/a.rs")
            .unwrap()
            .observations
            .push(o);
    }
    let index = Index::build(&model, None).unwrap();
    let mut r = request(&root);
    r.seed = Seed::Symbol {
        file: "src/a.rs".into(),
        name: "crate::a::run".into(),
    };
    r.max_examined = 5;
    r.max_fanout = 32;
    let response = query(&model, &index, &r, false).unwrap();
    assert_eq!(response.examined, 5);
    assert!(response.records.len() <= 5);
    assert!(response.truncation.contains("max_examined"));
    r.max_nodes = 1;
    let one = query(&model, &index, &r, false).unwrap();
    assert_eq!(one.nodes.len(), 1);
    assert!(one.records.is_empty());
    assert!(one.truncation.contains("max_nodes"));
}

#[test]
fn stored_byte_binding_survives_float_roundtrip_and_rejects_wrong_model() {
    let (root, mut model) = fixture();
    model.snapshot = super::super::hash(b"float-binding-fixture");
    model.report.snapshot = model.snapshot.clone();
    model.report.compartments[0].confidence = Some(0.5714285714285714);
    model.report.beliefs.push(super::super::RepositoryBelief {
        id: "float-belief".into(),
        statement: "Float serialization is evidence bytes, not an identity oracle".into(),
        resource: "fixture".into(),
        owner: "fixture".into(),
        compartment: String::new(),
        confidence: 0.14285714285714285,
        supporting_observations: 0,
        contradictory_observations: 0,
        independent_functions: 0,
        supporting_evidence: vec![],
        contradictory_evidence: vec![],
        status: "fixture".into(),
    });
    let storage = store::Storage::open(&root.canonicalize().unwrap()).unwrap();
    storage.commit(&model).unwrap();
    drop(storage);
    let handle = VerifiedSnapshot::open(&root.to_string_lossy()).unwrap();
    assert!(handle.persisted);
    assert!(
        handle
            .index
            .validate_binding(&handle.model, "wrong-bytes")
            .is_err()
    );
}
