use super::*;
use serde_json::json;
use std::fs;

/// Actual generated WSNH protocol fixtures; no claimed human research or model execution.
pub(crate) fn write_plan(root: &Path, home: &Path) {
    let root = root.canonicalize().unwrap();
    let bytes = store::read(&root.join(".kritic/ungrep.toml"), 65536).unwrap();
    let manifest: Manifest = toml::from_str(std::str::from_utf8(&bytes).unwrap()).unwrap();
    let mut coverage = super::super::Coverage {
        complete: true,
        ..Default::default()
    };
    let mut inventory = BTreeMap::new();
    for path in store::collect(&root, &manifest, &mut coverage).unwrap() {
        let raw = store::read(&path, 1_000_000).unwrap();
        inventory.insert(
            path.strip_prefix(&root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/"),
            hash(&raw),
        );
    }
    crate::test_support::protocol::research_plan(&root, home, inventory, &manifest.research_plan);
}

pub(crate) fn validated(root: &Path) -> Validated {
    let root = root.to_owned();
    // Trace fixtures run in synchronous and async tests; a separate thread avoids nested runtimes.
    std::thread::spawn(move || {
        let home = crate::companions::tests::home();
        write_plan(&root, home);
        tokio::runtime::Runtime::new()
            .unwrap()
            .block_on(load(
                &Request {
                    base_dir: root.to_string_lossy().into(),
                    config_path: None,
                    rebaseline_reason: None,
                    use_kev: false,
                },
                home,
            ))
            .unwrap()
    })
    .join()
    .unwrap()
}
#[tokio::test]
async fn missing_plan_rejects_before_writer_directory_exists() {
    let root = super::super::tests::fixture();
    let request = super::super::tests::request(&root);
    let error = super::super::execute_with_home(
        request,
        &super::super::tests::Classifier::new(),
        crate::companions::tests::home(),
    )
    .await
    .unwrap_err();
    assert!(error.contains("full existing WSNH"));
    assert!(!root.path().join(".kritic/ungrep").exists());
}
#[tokio::test]
async fn stale_snapshot_rejects_before_writer_directory_exists() {
    let root = super::super::tests::fixture();
    let home = crate::companions::tests::home();
    write_plan(root.path(), home);
    fs::write(root.path().join("src/new.rs"), "pub fn added() {}\n").unwrap();
    let error = super::super::execute_with_home(
        super::super::tests::request(&root),
        &super::super::tests::Classifier::new(),
        home,
    )
    .await
    .unwrap_err();
    assert!(error.contains("stale (changed/added/deleted source)"));
    assert!(!root.path().join(".kritic/ungrep").exists());
}
#[tokio::test]
async fn not_applicable_and_wrong_authority_cannot_authorize_discovery() {
    let root = super::super::tests::fixture();
    let home = crate::companions::tests::home();
    write_plan(root.path(), home);
    let path = root.path().join(".kritic/research.json");
    let mut plan: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    plan["research"] = json!({"disposition":"not_applicable","reason":"Fully supplied fixture needs no further discovery for a trivial transformation","evidence":["corpus"]});
    fs::write(&path, plan.to_string()).unwrap();
    assert!(
        load(&super::super::tests::request(&root), home)
            .await
            .err()
            .unwrap()
            .contains("not_applicable")
    );
    write_plan(root.path(), home);
    let mut plan: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    plan["authority"]["researcher"] = json!("wsnh_skill");
    fs::write(path, plan.to_string()).unwrap();
    assert!(
        load(&super::super::tests::request(&root), home)
            .await
            .err()
            .unwrap()
            .contains("researcher authority differs")
    );
}
#[tokio::test]
async fn full_valid_plan_and_exact_current_sources_are_accepted() {
    let root = super::super::tests::fixture();
    let home = crate::companions::tests::home();
    write_plan(root.path(), home);
    let report = super::super::execute_with_home(
        super::super::tests::request(&root),
        &super::super::tests::Classifier::new(),
        home,
    )
    .await
    .unwrap();
    assert!(report.coverage.files > 0);
    let model = store::verified_model(&root.path().to_string_lossy()).unwrap();
    assert!(model.research.is_some());
}
#[test]
fn legacy_models_without_provenance_are_explicitly_unverified() {
    assert!(
        recheck(None)
            .unwrap_err()
            .contains("unverified; migration needed")
    );
}
