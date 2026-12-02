use super::*;
use std::sync::OnceLock;

fn pin(path: PathBuf) -> Value {
    json!({"sha256":digest(&std::fs::read(&path).unwrap()),"path":path})
}
pub(crate) fn fixture() -> PathBuf {
    let scratch = crate::test_support::fixture_root("kritic-companions-test-20261201");
    std::fs::create_dir_all(&scratch).unwrap();
    let home = tempfile::Builder::new()
        .prefix("case-")
        .tempdir_in(scratch)
        .unwrap()
        .keep();
    std::fs::write(home.join(".scratch.json"),json!({"owner":"kritic-required-companions-tests","purpose":"Disposable standalone dependency protocol fixtures","created":chrono::Utc::now().to_rfc3339(),"disposable":true}).to_string()).unwrap();
    crate::test_support::protocol::companion_home(&home);
    home
}
pub(crate) fn home() -> &'static Path {
    static HOME: OnceLock<PathBuf> = OnceLock::new();
    HOME.get_or_init(fixture)
}
#[tokio::test]
async fn healthy_standalone_pair_is_verified_and_reusable() {
    let home = fixture();
    let first = require(&home).await.unwrap();
    assert_eq!(require(&home).await.unwrap().identity(), first.identity());
}
#[tokio::test]
async fn missing_manifest_rejects_with_exact_recovery() {
    let home = fixture();
    std::fs::remove_file(home.join("companions.json")).unwrap();
    let e = require(&home).await.unwrap_err();
    assert!(e.contains("companions.json") && e.contains("kritic doctor"));
}
#[tokio::test]
async fn incompatible_contract_rejects() {
    let home = fixture();
    let path = home.join("companions.json");
    let mut v: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    v["wsnh_contract"] = json!(2);
    std::fs::write(path, v.to_string()).unwrap();
    assert!(require(&home).await.unwrap_err().contains("contract v1"));
}
#[tokio::test]
async fn cached_success_never_masks_changed_or_missing_authority() {
    let home = fixture();
    require(&home).await.unwrap();
    std::fs::write(home.join("researcher.md"), "changed authority").unwrap();
    assert!(require(&home).await.unwrap_err().contains("hash mismatch"));
    std::fs::remove_file(home.join("researcher.md")).unwrap();
    assert!(require(&home).await.is_err());
}
#[tokio::test]
async fn runtime_schema_mismatch_is_not_cached() {
    let home = fixture();
    let path = home.join("companions.json");
    let mut v: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let script = home.join("companion.py");
    std::fs::write(
        &script,
        "import json\nprint(json.dumps({'properties':{'version':{'const':2}}}))\n",
    )
    .unwrap();
    v["wsnh"]["companion"] = pin(script);
    std::fs::write(path, v.to_string()).unwrap();
    assert!(
        require(&home)
            .await
            .unwrap_err()
            .contains("Researcher evidence contract")
    );
}

#[tokio::test]
async fn schema_printed_before_nonzero_exit_does_not_verify_runtime() {
    let home = fixture();
    let path = home.join("companions.json");
    let mut manifest: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let script = home.join("companion.py");
    let schema: Value =
        serde_json::from_slice(&std::fs::read(home.join("plan.schema.json")).unwrap()).unwrap();
    std::fs::write(
        &script,
        format!(
            "import sys,json\nprint({:?})\nsys.exit(1)\n",
            schema.to_string()
        ),
    )
    .unwrap();
    manifest["wsnh"]["companion"] = pin(script);
    std::fs::write(path, manifest.to_string()).unwrap();
    assert!(
        require(&home)
            .await
            .unwrap_err()
            .contains("standalone WSNH exited 1")
    );
}

#[test]
fn canonical_local_windows_paths_remain_readable_without_allowing_unc() {
    let path = home().join("researcher.md").canonicalize().unwrap();
    let bytes = std::fs::read(&path).unwrap();
    let pin = Pin {
        path,
        sha256: digest(&bytes),
    };
    assert_eq!(pin.read().unwrap(), bytes);
    assert!(local_path(Path::new(r"\\?\UNC\host\file")).is_err());
}
