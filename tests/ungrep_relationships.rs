//! Actual CLI analysis/query round trip through the real companion/Researcher protocol.
mod support;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::Output,
};
fn hash(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
fn invoke(root: &Path, args: &[&str]) -> Output {
    kritic::proc::hidden_command(env!("CARGO_BIN_EXE_kritic"))
        .args(args)
        .env("KRITIC_HOME", root.join("home"))
        .env("KRITIC_RUNS_DIR", root.join("runs"))
        .env("KRITIC_BACKEND", "off")
        .env("KRITIC_TELEMETRY_ENABLED", "false")
        .output()
        .unwrap()
}
fn retained() -> PathBuf {
    let parent = std::env::var_os("KRITIC_TEST_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("relationships-cli");
    fs::create_dir_all(&parent).unwrap();
    tempfile::Builder::new()
        .prefix("case-")
        .tempdir_in(parent)
        .unwrap()
        .keep()
}
#[test]
fn actual_cli_returns_evidence_and_rejects_stale_sources_and_unknown_fields() {
    let root = retained();
    let repo = root.join("repo");
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::create_dir_all(repo.join(".kritic")).unwrap();
    support::companion_home(&root.join("home"));
    let files = [
        (
            "src/lib.rs",
            "mod a;mod b;pub fn start(){crate::a::run();}\n",
        ),
        ("src/a.rs", "pub fn run(){crate::b::work();}\n"),
        ("src/b.rs", "pub fn work(){}\n"),
    ];
    let mut inventory = BTreeMap::new();
    for (path, source) in files {
        fs::write(repo.join(path), source).unwrap();
        inventory.insert(path.into(), hash(source.as_bytes()));
    }
    fs::write(
        repo.join(".kritic/ungrep.toml"),
        "version=1\ncorpus=[\"src\"]\n",
    )
    .unwrap();
    support::research_plan(
        &repo,
        &root.join("home"),
        inventory,
        ".kritic/research.json",
    );
    let base = repo.to_string_lossy();
    let analysis = invoke(&root, &["ungrep", "--base-dir", &base, "--full"]);
    assert!(
        analysis.status.success(),
        "{}",
        String::from_utf8_lossy(&analysis.stderr)
    );
    let request = root.join("request.json");
    let mut query = json!({"seed":{"kind":"symbol","file":"src/a.rs","name":"crate::a::run"},"operation":"neighbors","max_bytes":16000});
    fs::write(&request, query.to_string()).unwrap();
    let request_text = request.to_string_lossy();
    let output = invoke(
        &root,
        &[
            "ungrep",
            "--base-dir",
            &base,
            "relationships",
            "--request",
            &request_text,
        ],
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    fs::write(root.join("relationships.stdout"), &output.stdout).unwrap();
    fs::write(root.join("analysis.stdout"), &analysis.stdout).unwrap();
    let response: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(response["persisted_index"], true);
    assert!(!response["records"].as_array().unwrap().is_empty());
    assert!(output.stdout.len() <= 16001);
    let first = &response["records"][0];
    assert!(first["observation"]["file_sha256"].as_str().unwrap().len() == 64);
    assert_eq!(first["site"]["kind"], "call");
    query["unexpected"] = json!(true);
    fs::write(&request, query.to_string()).unwrap();
    let invalid = invoke(
        &root,
        &[
            "ungrep",
            "--base-dir",
            &base,
            "relationships",
            "--request",
            &request_text,
        ],
    );
    assert!(!invalid.status.success());
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("unknown field"));
    query.as_object_mut().unwrap().remove("unexpected");
    fs::write(&request, query.to_string()).unwrap();
    fs::write(repo.join("src/b.rs"), "pub fn replacement(){}\n").unwrap();
    let stale = invoke(
        &root,
        &[
            "ungrep",
            "--base-dir",
            &base,
            "relationships",
            "--request",
            &request_text,
        ],
    );
    fs::write(root.join("stale.stderr"), &stale.stderr).unwrap();
    assert!(!stale.status.success());
    assert!(String::from_utf8_lossy(&stale.stderr).contains("stale"));
}
