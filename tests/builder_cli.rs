use kritic::proc::hidden_command;
use serde_json::Value;
use std::path::PathBuf;

#[test]
fn builder_cli_exposes_on_demand_schema_without_a_model() {
    let scratch = std::env::var_os("KRITIC_TEST_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let fixture = tempfile::tempdir_in(scratch).unwrap();
    let output = hidden_command(env!("CARGO_BIN_EXE_kritic"))
        .args(["builder", "schema"])
        .env("KRITIC_HOME", fixture.path())
        .env("KRITIC_BACKEND", "off")
        .env("KRITIC_TELEMETRY_ENABLED", "false")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let schema: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(schema["builder_critic_version"], 1);
    assert_eq!(schema["request"]["title"], "Request");
    assert!(schema["request"]["properties"].get("review").is_some());
}

#[test]
fn review_subcommand_reads_a_request_from_stdin() {
    use serde_json::json;
    use std::{fs, io::Write, process::Stdio};

    let scratch = std::env::var_os("KRITIC_TEST_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let fixture = tempfile::tempdir_in(scratch).unwrap();
    let root = fixture.path();
    for args in [&["init", "-q"][..], &["add", "lib.rs"][..]] {
        fs::write(root.join("lib.rs"), "pub fn inc(x: u32) -> u32 { x + 1 }").unwrap();
        assert!(
            hidden_command("git")
                .current_dir(root)
                .args(args)
                .status()
                .unwrap()
                .success()
        );
    }
    let request = json!({
        "base_dir":root,"corpus":["lib.rs"],"goal":"Review staged Rust functions",
        "review":{"mode":"staged_diff"}
    });
    let mut child = hidden_command(env!("CARGO_BIN_EXE_kritic"))
        .args(["builder", "review", "--request", "-"])
        .env("KRITIC_HOME", root)
        .env("KRITIC_BACKEND", "off")
        .env("KRITIC_TELEMETRY_ENABLED", "false")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(&serde_json::to_vec(&request).unwrap())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["coverage"]["target_count"], 1);
    assert_eq!(report["semantic"]["status"], "not_requested");
}
