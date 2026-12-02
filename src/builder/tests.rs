use super::{Contract, RequiredReview, SourceTransition};
use std::{collections::BTreeMap, fs, path::Path};

fn git(root: &Path, args: &[&str]) {
    let result = crate::proc::hidden_command("git")
        .current_dir(root)
        .args(args)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&result.stderr)
    );
}

fn required() -> RequiredReview {
    RequiredReview {
        corpus: vec!["src".into()],
        contract: Contract {
            purpose: "Apply a stable triangular transform".into(),
            signature: "fn triangular(depth: u32) -> u32".into(),
            inputs: "A base depth in rows".into(),
            defaults: "No defaults".into(),
            output: "Index in the triangular table".into(),
            errors: "A bounded valid depth is required".into(),
            effects_and_ownership: "Pure; no shared state".into(),
            call_example: "triangular(3)".into(),
            variants: vec![],
        },
    }
}

#[test]
fn reject_forged_and_stale_required_review() {
    let scratch = crate::test_support::fixture_root("builder-receipt");
    fs::create_dir_all(&scratch).unwrap();
    let fixture = tempfile::tempdir_in(scratch).unwrap();
    let root = fixture.path();
    git(root, &["init", "-q"]);
    fs::create_dir(root.join("src")).unwrap();
    let file = root.join("src/lib.rs");
    fs::write(&file, "pub fn area(x: u32) -> u32 { x * x }\n").unwrap();
    git(root, &["add", "."]);
    let goal = "Compute the triangular index";
    let receipt = required().create(root, goal).unwrap();
    assert!(receipt.recheck(goal, None).is_ok());
    assert!(
        receipt
            .recheck("different user goal", None)
            .unwrap_err()
            .contains("builder_receipt_integrity")
    );
    let mut forged = serde_json::to_value(&receipt).unwrap();
    forged["request"]["goal"] = "changed goal".into();
    assert!(
        serde_json::from_value::<super::PlanningReceipt>(forged)
            .unwrap()
            .recheck("changed goal", None)
            .unwrap_err()
            .contains("builder_receipt_integrity")
    );
    fs::write(file, "pub fn area(x: u32) -> u32 { x + x }\n").unwrap();
    assert!(
        receipt
            .recheck(goal, None)
            .unwrap_err()
            .contains("stale_builder_source")
    );
}

#[test]
fn mutation_rechecks_external_builder_pins_and_allows_admitted_effects() {
    let scratch = crate::test_support::fixture_root("builder-transition");
    fs::create_dir_all(&scratch).unwrap();
    let fixture = tempfile::tempdir_in(scratch).unwrap();
    let root = fixture.path();
    git(root, &["init", "-q"]);
    fs::create_dir(root.join("src")).unwrap();
    let lib = root.join("src/lib.rs");
    let external = root.join("src/external.rs");
    let removed = root.join("src/removed.rs");
    let base = "mod external;\nmod removed;\npub fn area(x: u32) -> u32 { x * x }\n";
    let external_source = "pub fn external(x: u32) -> u32 { x + 1 }\n";
    let removed_source = "pub fn removed() {}\n";
    fs::write(&lib, base).unwrap();
    fs::write(&external, external_source).unwrap();
    fs::write(&removed, removed_source).unwrap();
    git(root, &["add", "."]);
    let goal = "Compute a shared triangular index";
    let receipt = required().create(root, goal).unwrap();
    let baseline = BTreeMap::from([
        ("src/lib.rs".into(), crate::ungrep::hash(base.as_bytes())),
        (
            "src/removed.rs".into(),
            crate::ungrep::hash(removed_source.as_bytes()),
        ),
    ]);
    let after = "mod external;\npub fn area(x: u32) -> u32 { x + x }\n";
    let expected = BTreeMap::from([("src/lib.rs".into(), crate::ungrep::hash(after.as_bytes()))]);
    let transition = || {
        Some(SourceTransition {
            baseline: &baseline,
            expected: &expected,
        })
    };

    fs::write(&lib, after).unwrap();
    fs::remove_file(&removed).unwrap();
    assert!(
        receipt.recheck(goal, transition()).is_ok(),
        "an exact planned edit and indexed worktree deletion are allowed"
    );
    fs::write(&external, "pub fn external(x: u32) -> u32 { x + 2 }\n").unwrap();
    assert!(
        receipt
            .recheck(goal, transition())
            .unwrap_err()
            .contains("stale_builder_source")
    );
    fs::write(&external, external_source).unwrap();
    fs::write(root.join("src/unplanned.rs"), "pub fn unplanned() {}\n").unwrap();
    git(root, &["add", "src/unplanned.rs"]);
    assert!(
        receipt
            .recheck(goal, transition())
            .unwrap_err()
            .contains("stale_builder_source")
    );
}

#[test]
fn required_review_refuses_a_missing_selector_even_with_another_valid_source() {
    let scratch = crate::test_support::fixture_root("builder-missing-selector");
    fs::create_dir_all(&scratch).unwrap();
    let fixture = tempfile::tempdir_in(scratch).unwrap();
    let root = fixture.path();
    git(root, &["init", "-q"]);
    fs::create_dir(root.join("src")).unwrap();
    fs::write(root.join("src/lib.rs"), "pub fn compute() {}\n").unwrap();
    git(root, &["add", "."]);
    let mut selected = required();
    selected.corpus.push("outside".into());
    assert!(
        selected
            .create(root, "Review the bounded corpus")
            .unwrap_err()
            .contains("selected source inventory is incomplete")
    );
}
