use super::*;

fn corpus(sources: &[(&str, &str)]) -> Vec<(String, syn::File)> {
    sources
        .iter()
        .map(|(path, text)| ((*path).into(), syn::parse_file(text).unwrap()))
        .collect()
}

#[test]
fn literal_mount_changes_declarations_and_call_targets() {
    let files = corpus(&[
        (
            "src/math_battle.rs",
            "#[path=\"math_battle_spawn_clock.rs\"] mod spawn_clock; fn run(){spawn_clock::kind_for_draw();}",
        ),
        ("src/math_battle_spawn_clock.rs", "pub fn kind_for_draw(){}"),
    ]);
    let catalog = Catalog::build(&files).unwrap();
    assert_eq!(
        catalog.file_modules["src/math_battle_spawn_clock.rs"],
        "crate::math_battle::spawn_clock"
    );
    assert_eq!(
        catalog.symbols["crate::math_battle::spawn_clock::kind_for_draw"],
        "src/math_battle_spawn_clock.rs"
    );
    let observed = extract(
        &files[0].0,
        "fixture",
        "#[path=\"math_battle_spawn_clock.rs\"] mod spawn_clock; fn run(){spawn_clock::kind_for_draw();}",
        &files[0].1,
        &catalog,
    );
    assert!(
        observed
            .observations
            .iter()
            .any(|o| o.kind == ObservationKind::Call
                && o.target.as_deref() == Some("crate::math_battle::spawn_clock::kind_for_draw")
                && o.target_file.as_deref() == Some("src/math_battle_spawn_clock.rs"))
    );
}

#[test]
fn chained_literal_mounts_inherit_logical_parent_and_cfg_test_flags() {
    let files = corpus(&[
        (
            "src/outer.rs",
            "#[cfg(test)] #[path=\"middle_physical.rs\"] mod middle;",
        ),
        (
            "src/middle_physical.rs",
            "#[path=\"leaf_physical.rs\"] mod leaf;",
        ),
        ("src/leaf_physical.rs", "fn leaf_fn(){}"),
    ]);
    let catalog = Catalog::build(&files).unwrap();
    assert_eq!(
        catalog.file_modules["src/leaf_physical.rs"],
        "crate::outer::middle::leaf"
    );
    assert_eq!(catalog.file_flags["src/leaf_physical.rs"], (true, true));
    let leaf = extract(
        &files[2].0,
        "fixture",
        "fn leaf_fn(){}",
        &files[2].1,
        &catalog,
    );
    assert!(
        leaf.observations
            .iter()
            .all(|o| o.conditional && o.test_only)
    );
}

#[test]
fn conventional_selected_modules_and_literal_parent_relative_paths_are_bounded() {
    let files = corpus(&[
        ("src/lib.rs", "mod owner;"),
        ("src/owner.rs", "#[path=\"physical/child.rs\"] mod child;"),
        ("src/physical/child.rs", "fn leaf(){}"),
    ]);
    let catalog = Catalog::build(&files).unwrap();
    assert_eq!(
        catalog.file_modules["src/physical/child.rs"],
        "crate::owner::child"
    );
}

#[test]
fn absent_selected_child_is_a_gap_without_filesystem_loading() {
    let files = corpus(&[("src/owner.rs", "#[path=\"not_selected.rs\"] mod child;")]);
    let catalog = Catalog::build(&files).unwrap();
    let cache = extract(
        &files[0].0,
        "fixture",
        "#[path=\"not_selected.rs\"] mod child;",
        &files[0].1,
        &catalog,
    );
    assert!(!cache.observations_complete);
    assert!(
        cache
            .gaps
            .iter()
            .any(|gap| gap.contains("no source in selected parsed corpus"))
    );
}

#[test]
fn multiple_mounts_cycles_and_colliding_roots_fail_closed() {
    let multiple = corpus(&[
        ("src/a.rs", "#[path=\"shared.rs\"] mod one;"),
        ("src/b.rs", "#[path=\"shared.rs\"] mod two;"),
        ("src/shared.rs", "fn shared(){}"),
    ]);
    assert!(
        Catalog::build(&multiple)
            .err()
            .unwrap()
            .contains("multiple external module mounts")
    );
    let cycles = corpus(&[
        ("src/a.rs", "#[path=\"b.rs\"] mod b;"),
        ("src/b.rs", "#[path=\"a.rs\"] mod a;"),
    ]);
    assert!(Catalog::build(&cycles).err().unwrap().contains("cyclic"));
    let roots = corpus(&[("src/lib.rs", "fn one(){}"), ("src/main.rs", "fn two(){}")]);
    assert!(Catalog::build(&roots).err().unwrap().contains("ambiguous"));
}

#[test]
fn unsupported_binding_forms_and_escape_fail_closed() {
    for text in [
        "#[path=concat!(\"child.rs\")] mod child;",
        "#[path=\"child.rs\"] #[path=\"other.rs\"] mod child;",
        "#[cfg_attr(feature=\"x\", path=\"child.rs\")] mod child;",
        "#[path=\"../../outside.rs\"] mod child;",
        "mod nested { #[path=\"child.rs\"] mod child; }",
    ] {
        assert!(
            Catalog::build(&corpus(&[("src/owner.rs", text)])).is_err(),
            "{text}"
        );
    }
}
