mod support;

use serde_json::Value;
use std::{fs, process::Command};

#[test]
fn schema_and_native_use_the_binary_entry_point() {
    let temp = tempfile::tempdir().unwrap();
    let config = temp.path().join("kritic.toml");
    fs::write(
        &config,
        "[kev]\nlaya_port=9001\n[vision]\nexternally_managed=false\n",
    )
    .unwrap();
    let run = |subcommand: &str| {
        let output = Command::new(env!("CARGO_BIN_EXE_kritic"))
            .args(["config-critic", subcommand])
            .env("KRITIC_HOME", temp.path())
            .env("KRITIC_CONFIG", &config)
            .env("KRITIC_LAYA_PORT", "non-numeric-private-canary")
            .env_remove("KRITIC_VISION_EXTERNALLY_MANAGED")
            .env("KRITIC_OLLAMA_EXTERNALLY_MANAGED", "true")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(!String::from_utf8_lossy(&output.stdout).contains("private-canary"));
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    assert_eq!(run("schema")["config_critic_version"], 1);
    let native = run("native");
    assert_eq!(native["scope"], "startup_resolution_only");
    let port = &native["allowlisted_settings"]["kev.laya_port"];
    assert_eq!(port["value"], 8089);
    assert_eq!(port["source"]["kind"], "default");
    assert_eq!(port["rejected_source"]["selector"], "KRITIC_LAYA_PORT");
    let vision = &native["allowlisted_settings"]["vision.externally_managed"];
    assert_eq!(vision["value"], true);
    assert_eq!(
        vision["source"]["selector"],
        "KRITIC_OLLAMA_EXTERNALLY_MANAGED"
    );
}

#[test]
fn unreadable_optional_pair_fails_in_the_review_subcommand() {
    let temp = tempfile::tempdir().unwrap();
    support::companion_home(temp.path());
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/config-critic");
    let request = temp.path().join("request.json");
    let missing = temp.path().join("missing.json");
    let run_pin = |id: &str| {
        serde_json::json!({
            "run_id": id, "build_sha256":"a".repeat(64), "source_revision":"b".repeat(40),
            "artifact":{"path":missing,"sha256":"c".repeat(64)}
        })
    };
    fs::write(
        &request,
        serde_json::to_vec(&serde_json::json!({
            "base_dir":fixture,"comparison":{"id":"sample","context_sha256":"d".repeat(64),
                "left":run_pin("left"),"right":run_pin("right")}
        }))
        .unwrap(),
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_kritic"))
        .args(["config-critic", "review", "--request"])
        .arg(request)
        .env("KRITIC_HOME", temp.path())
        .output()
        .unwrap();
    assert!(!output.status.success());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["source_status"], "match");
    assert_eq!(report["parity"], "unknown");
    assert_eq!(report["findings"][0]["code"], "artifact_unavailable");
}
