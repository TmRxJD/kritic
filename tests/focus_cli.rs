//! Focus CLI availability and input contract.
#[test]
fn focus_schema_emits_observation_request_and_report_contracts() {
    let output = kritic::proc::hidden_command(env!("CARGO_BIN_EXE_kritic"))
        .args(["focus", "schema"])
        .env("KRITIC_TELEMETRY_ENABLED", "false")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let schema: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(schema["request"]["title"], "Request");
    assert_eq!(schema["observation"]["title"], "Observation");
    assert_eq!(schema["report"]["title"], "Report");
}
