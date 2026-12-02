use super::*;

#[test]
fn actual_iife_shape_names_both_literal_scopes_and_preserves_outer_capture() {
    let source = r#"
fn run() {
    let mut last_protector_spawn_wave = 0;
    let execution = (|| -> Result<(), ()> {
        let mut spawn_requested = || {
            let _ = last_protector_spawn_wave;
            last_protector_spawn_wave = 7;
        };
        spawn_requested();
        Ok(())
    })();
    let _ = execution;
}
"#;
    let cache = facts(source);
    let named = cache
        .observations
        .iter()
        .find(|o| {
            o.kind == ObservationKind::NamedClosureDeclaration
                && o.target
                    .as_ref()
                    .is_some_and(|s| s.contains("::closure::spawn_requested@"))
        })
        .unwrap()
        .target
        .as_ref()
        .unwrap();
    let immediate = cache
        .observations
        .iter()
        .find(|o| o.kind == ObservationKind::ImmediateClosureDeclaration)
        .unwrap()
        .target
        .as_ref()
        .unwrap();
    assert!(cache.observations.iter().any(|o|o.kind==ObservationKind::Call
        &&o.target.as_ref()==Some(named)
        &&matches!(&o.lexical_scope,Some(LexicalScope::ImmediateClosure{symbol})if symbol==immediate)));
    assert!(
        cache
            .observations
            .iter()
            .any(|o| o.kind == ObservationKind::Call
                && o.target.as_ref() == Some(immediate)
                && o.lexical_scope.is_none())
    );
    for kind in [
        ObservationKind::LocalBindingRead,
        ObservationKind::LocalBindingWrite,
    ] {
        assert!(cache.observations.iter().any(|o|o.kind==kind
            &&o.target.as_ref().is_some_and(|s|s.contains("::local::last_protector_spawn_wave@"))
            &&matches!(&o.lexical_scope,Some(LexicalScope::NamedClosure{symbol})if symbol==named)));
    }
    assert!(
        cache
            .observations
            .iter()
            .all(|o| o.function == "crate::run")
    );
}
#[test]
fn named_child_in_arbitrary_callback_keeps_unknown_caller_but_known_capture() {
    let cache =
        facts("fn run(){consume(||{let mut state=0;let mut child=||{state=1;};child();});}");
    let local = cache
        .observations
        .iter()
        .find(|o| o.kind == ObservationKind::LocalBindingDeclaration)
        .unwrap();
    assert!(matches!(
        &local.lexical_scope,
        Some(LexicalScope::UnsupportedClosure { .. })
    ));
    let named = closure_symbol(&cache);
    assert!(
        cache
            .observations
            .iter()
            .any(|o| o.kind == ObservationKind::Call
                && o.target.as_ref() == Some(&named)
                && matches!(
                    &o.lexical_scope,
                    Some(LexicalScope::UnsupportedClosure { .. })
                ))
    );
    assert!(
        cache
            .observations
            .iter()
            .any(|o| o.kind == ObservationKind::LocalBindingWrite
                && o.target == local.target
                && matches!(&o.lexical_scope, Some(LexicalScope::NamedClosure { .. })))
    );
    assert!(
        !cache
            .observations
            .iter()
            .any(|o| o.kind == ObservationKind::ImmediateClosureDeclaration)
    );
}
#[test]
fn nested_named_scope_captures_outer_named_binding_but_not_own_local() {
    let cache = facts(
        "fn run(){let outer=||{let mut state=0;let inner=||{state=1;let mut own=0;own=2;};inner();};outer();}",
    );
    let captures: Vec<_> = cache
        .observations
        .iter()
        .filter(|o| o.kind == ObservationKind::LocalBindingDeclaration)
        .collect();
    assert_eq!(captures.len(), 1);
    assert!(
        captures[0]
            .target
            .as_ref()
            .unwrap()
            .contains("::local::state@")
    );
    assert!(
        matches!(&captures[0].lexical_scope,Some(LexicalScope::NamedClosure{symbol})if symbol.contains("::closure::outer@"))
    );
}

#[test]
fn resolved_closure_call_retires_only_its_obsolete_resolution_gap() {
    let complete = facts("fn run(){let f=||{};f();}");
    assert!(complete.gaps.is_empty());
    assert!(complete.observations_complete);
    let partial = facts("fn run(){let f=||{};f();unknown();}");
    assert!(!partial.observations_complete);
    assert!(
        partial
            .gaps
            .iter()
            .any(|gap| gap.contains("unresolved call"))
    );
    assert_eq!(
        partial
            .observations
            .iter()
            .filter(|o| o.kind == ObservationKind::Call && o.target.is_none())
            .count(),
        1
    );
}

#[test]
fn unsupported_test_closures_do_not_taint_production_coverage() {
    let cache = facts(
        "fn helper(){} #[cfg(test)] mod tests { #[test] fn test_only(){let _=[1].map(|_|crate::helper());} }",
    );
    assert!(cache.gaps.is_empty());
    assert!(cache.observations_complete);
}

fn facts(source: &str) -> CachedFile {
    let ast = syn::parse_file(source).unwrap();
    let catalog = Catalog::build(&[("src/lib.rs".into(), ast.clone())]).unwrap();
    extract("src/lib.rs", "fixture-source-sha", source, &ast, &catalog)
}
fn closure_symbol(cache: &CachedFile) -> String {
    cache
        .observations
        .iter()
        .find(|o| o.kind == ObservationKind::NamedClosureDeclaration)
        .unwrap()
        .target
        .clone()
        .unwrap()
}
#[test]
fn named_closure_and_captured_binding_have_explicit_scopes_without_new_ownership() {
    let cache = facts(
        "fn run(){let mut last=0; let mut spawn_requested=||{last=1;let _=last;}; spawn_requested();}",
    );
    let name = closure_symbol(&cache);
    assert!(name.starts_with("crate::run::closure::spawn_requested@"));
    assert!(
        cache
            .observations
            .iter()
            .any(|o| o.kind == ObservationKind::Call
                && o.target.as_deref() == Some(name.as_str())
                && o.target_file.as_deref() == Some("src/lib.rs"))
    );
    let declaration = cache
        .observations
        .iter()
        .find(|o| o.kind == ObservationKind::LocalBindingDeclaration)
        .unwrap();
    assert!(
        declaration
            .target
            .as_ref()
            .unwrap()
            .contains("::local::last@")
    );
    for kind in [
        ObservationKind::LocalBindingRead,
        ObservationKind::LocalBindingWrite,
    ] {
        let fact = cache.observations.iter().find(|o| o.kind == kind).unwrap();
        assert_eq!(fact.function, "crate::run");
        assert_eq!(fact.owner, "crate");
        assert_eq!(fact.target, declaration.target);
        assert!(
            matches!(&fact.lexical_scope, Some(LexicalScope::NamedClosure { symbol }) if symbol == &name)
        );
    }
    let manifest: Manifest = toml::from_str("version=1\ncorpus=[\"src\"]\n").unwrap();
    assert!(super::super::infer::beliefs(&manifest, &cache.observations).is_empty());
}
#[test]
fn closure_reassignment_alias_escape_shadowing_and_visibility_fail_closed() {
    for source in [
        "fn run(){let mut f=||{};f=||{};f();}",
        "fn run(){let f=||{};let alias=f;f();}",
        "fn run(){let f=||{};consume(&f);f();}",
        "fn run(){let f=||{};{let f=other;f();}f();}",
        "fn run(){{let f=||{};}f();}",
        "fn run(){f();let f=||{};}",
        "fn run(){let f=||{};touch!(f);f();}",
        "fn run(){let f=||{};(f)();f();}",
    ] {
        let cache = facts(source);
        assert!(
            cache
                .observations
                .iter()
                .filter(|o| o.kind == ObservationKind::Call)
                .all(|o| !o
                    .target
                    .as_ref()
                    .is_some_and(|target| target.contains("::closure::"))),
            "{source}"
        );
    }
}
#[test]
fn closure_parameter_shadowing_cannot_claim_outer_capture() {
    let cache = facts("fn run(){let mut last=0;let f=|last:i32|{let _=last;};f(1);}");
    assert!(!cache.observations.iter().any(|o| matches!(
        o.kind,
        ObservationKind::LocalBindingRead | ObservationKind::LocalBindingWrite
    )));
}
#[test]
fn anonymous_nested_and_conditional_closures_are_explicit_unsupported_regions() {
    let cache = facts(
        "fn work(){} fn run(){let f=||{consume(||{crate::work();});}; consume(||{crate::work();}); #[cfg(feature=\"x\")] let cfg_closure=||{crate::work();};}",
    );
    assert!(
        cache
            .gaps
            .iter()
            .any(|gap| gap.contains("closure scope unsupported"))
    );
    assert_eq!(
        cache
            .observations
            .iter()
            .filter(|o| o.kind == ObservationKind::NamedClosureDeclaration)
            .count(),
        1
    );
    let calls: Vec<_> = cache
        .observations
        .iter()
        .filter(|o| o.kind == ObservationKind::Call && o.target.as_deref() == Some("crate::work"))
        .collect();
    assert_eq!(calls.len(), 3);
    assert!(calls.iter().all(|o| matches!(
        &o.lexical_scope,
        Some(LexicalScope::UnsupportedClosure { .. })
    )));
}
#[test]
fn final_identity_folds_only_identical_evidence() {
    let cache = facts("fn run() {}");
    let mut first = cache.observations[0].clone();
    let original_id = first.id.clone();
    let mut different = first.clone();
    different.resolution.push_str("; additional basis");
    first.id = "prior id must not affect identity".into();
    let mut observations = vec![cache.observations[0].clone(), first, different];
    finalize_observations(&mut observations);
    assert_eq!(observations.len(), 2);
    assert_eq!(observations[0].id, original_id);
    assert_ne!(observations[1].id, original_id);
}

#[test]
fn existing_resource_owner_counts_survive_closure_scope_annotation() {
    let cache = facts(
        "struct State{value:i32} fn first(state:&mut State){let f=||{state.value=1;};f();} fn second(state:&mut State){state.value=2;} fn third(state:&mut State){state.value=3;}",
    );
    let state: Vec<_> = cache
        .observations
        .iter()
        .filter(|o| o.kind == ObservationKind::StateWrite)
        .collect();
    assert_eq!(state.len(), 3);
    assert!(
        state
            .iter()
            .all(|o| o.owner == "crate" && !o.function.contains("::closure::"))
    );
    let distinct: BTreeSet<_> = state.iter().map(|o| &o.function).collect();
    assert_eq!(distinct.len(), 3);
}
