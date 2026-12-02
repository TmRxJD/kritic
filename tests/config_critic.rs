use kritic::{config_critic, pipeline::context::digest};
use serde_json::{Value, json};
use std::{fs, path::Path};

const POLICY: &str = r#"
version = 1
[configuration]
version = 1
canonical_file = 'config.rs'
source_files = ['config.rs', 'left.rs', 'right.rs']

[[configuration.exclusions]]
key = 'scan.delay'
site = { path = 'left.rs', anchor = 'retry_delay = 0' }
class = 'runtime_state'
reason = 'Counter state in the retry loop'

[[configuration.exclusions]]
key = 'scan.delay'
site = { path = 'right.rs', anchor = 'render_delay = 0' }
class = 'different_meaning'
reason = 'Render scheduling has its own units and authority'

[configuration.keys.'scan.delay']
owner = 'scan scheduler'
meaning = 'Time between scan batches'
unit = 's'
value_type = 'integer'
default_anchor = 'scan_delay ='
overrides = [
  { id = 'file', kind = 'file', selector = 'scan.delay', anchor = 'read_file_delay()' },
  { id = 'env', kind = 'environment', selector = 'SCAN_DELAY', anchor = 'read_env_delay()' },
]
signals = [
  {kind = 'definition', pattern = '\b\w+_delay = (?P<value>\d+)\b'},
  {kind = 'direct_read', pattern = 'read_(file|env)_delay\(\)'},
]

[configuration.keys.'scan.delay'.consumers.scheduler]
left = {site = {path = 'left.rs', anchor = 'consume_left(config)'}, transform = {kind = 'identity'}}
right = {site = {path = 'right.rs', anchor = 'consume_right(config)'}, transform = {kind = 'multiply_integer', factor = 1000, unit = 'ms'}}
"#;

fn fixture(dir: &Path) -> String {
    fs::create_dir(dir.join(".kritic")).unwrap();
    fs::write(dir.join(".kritic/repository.toml"), POLICY).unwrap();
    fs::write(
        dir.join("config.rs"),
        "scan_delay = 0;\nread_file_delay();\nread_env_delay();\n",
    )
    .unwrap();
    fs::write(
        dir.join("left.rs"),
        "retry_delay = 0;\nconsume_left(config);\n",
    )
    .unwrap();
    fs::write(
        dir.join("right.rs"),
        "render_delay = 0;\nconsume_right(config);\n",
    )
    .unwrap();
    review(json!({"base_dir": dir}))["source_snapshot_sha256"]
        .as_str()
        .unwrap()
        .into()
}

fn evidence(snapshot: &str, role: &str, value: i64, sources: &[&str]) -> Value {
    let winner = *sources.last().unwrap();
    let line = match winner {
        "default" => 1,
        "file" => 2,
        "env" => 3,
        _ => 99,
    };
    let (scale, unit) = if role == "left" {
        (1, "s")
    } else {
        (1000, "ms")
    };
    json!({
        "version":1, "comparison_id":"qualification", "context_sha256":"c".repeat(64),
        "source_snapshot_sha256":snapshot, "run_id":format!("scan-{role}"), "role":role,
        "build_sha256":"a".repeat(64), "source_revision":"b".repeat(40),
        "keys":{"scan.delay":{
            "effective":{"semantic_key":"scan.delay", "unit":"s", "value":value},
            "present_sources":sources, "winner":winner, "used_error_fallback":false,
            "resolved_at":{"path":"config.rs", "line":line},
            "consumers":{"scheduler": {
                "observed_at":{"path":format!("{role}.rs"), "line":2},
                "consumed":{"semantic_key":"scan.delay", "unit":unit, "value":value*scale}
            }}
        }}
    })
}

fn run_pin(dir: &Path, role: &str, evidence: &Value) -> Value {
    let path = dir.join(format!("{role}-evidence.json"));
    let bytes = serde_json::to_vec(evidence).unwrap();
    fs::write(&path, &bytes).unwrap();
    json!({"artifact":{"path":path, "sha256":digest(&bytes)},
        "run_id":format!("scan-{role}"), "build_sha256":"a".repeat(64), "source_revision":"b".repeat(40)})
}

fn request(dir: &Path, left: &Value, right: &Value) -> Value {
    json!({"base_dir":dir, "comparison":{"id":"qualification", "context_sha256":"c".repeat(64),
        "left":run_pin(dir, "left", left), "right":run_pin(dir, "right", right)}})
}

fn review(request: Value) -> Value {
    let request = serde_json::from_value(request).unwrap();
    serde_json::to_value(config_critic::execute(&request).unwrap()).unwrap()
}

fn has(report: &Value, code: &str, role: Option<&str>) -> bool {
    report["findings"]
        .as_array()
        .unwrap()
        .iter()
        .any(|finding| finding["code"] == code && finding["role"].as_str() == role)
}

#[test]
fn canonical_zero_and_legal_override_match_with_explicit_unit_conversion() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let snapshot = fixture(dir);
    let left = evidence(&snapshot, "left", 0, &["default"]);
    let right = evidence(&snapshot, "right", 0, &["default", "file"]);
    let report = review(request(dir, &left, &right));
    assert_eq!(report["parity"], "match");
    assert_eq!(report["consumers_checked"], 2);
    assert_eq!(
        report["keys"]["scan.delay"]["exclusions"][0]["class"],
        "runtime_state"
    );
    assert_eq!(
        report["runs"]["right"]["winning_sources"]["scan.delay"],
        "file"
    );
    assert_eq!(report["approval"], Value::Null);

    let left = evidence(&snapshot, "left", 3, &["default", "file", "env"]);
    let right = evidence(&snapshot, "right", 3, &["default", "env"]);
    assert_eq!(review(request(dir, &left, &right))["parity"], "match");
}

#[test]
fn shadow_and_direct_access_in_declared_corpus_prevent_parity() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fixture(dir);
    fs::write(
        dir.join("right.rs"),
        "render_delay = 0;\nconsume_right(config);\nscan_delay = 0;\nread_env_delay();\n",
    )
    .unwrap();
    let source = review(json!({"base_dir":dir}));
    let snapshot = source["source_snapshot_sha256"].as_str().unwrap();
    let left = evidence(snapshot, "left", 0, &["default"]);
    let right = evidence(snapshot, "right", 0, &["default"]);
    let report = review(request(dir, &left, &right));
    assert_eq!(report["parity"], "unknown");
    assert!(has(&report, "competing_definition", None));
    assert!(has(&report, "bypass_candidate", None));
}

#[test]
fn consumers_are_checked_by_semantics_unit_location_and_value() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let snapshot = fixture(dir);
    let left = evidence(&snapshot, "left", 2, &["default", "file"]);
    let right = evidence(&snapshot, "right", 2, &["default", "file"]);
    for (path, value, code, status) in [
        (
            "/keys/scan.delay/consumers/scheduler/consumed/semantic_key",
            json!("render.delay"),
            "consumed_contract_mismatch",
            "mismatch",
        ),
        (
            "/keys/scan.delay/consumers/scheduler/consumed/unit",
            json!("s"),
            "consumed_contract_mismatch",
            "mismatch",
        ),
        (
            "/keys/scan.delay/consumers/scheduler/consumed/value",
            json!(2),
            "consumed_contract_mismatch",
            "mismatch",
        ),
        (
            "/keys/scan.delay/consumers/scheduler/observed_at/line",
            json!(1),
            "consumer_location_mismatch",
            "unknown",
        ),
        (
            "/keys/scan.delay/consumers",
            json!({}),
            "missing_consumer",
            "unknown",
        ),
    ] {
        let mut altered = right.clone();
        *altered.pointer_mut(path).unwrap() = value;
        let report = review(request(dir, &left, &altered));
        assert_eq!(report["parity"], status, "{path}: {report}");
        assert!(has(&report, code, Some("right")), "{path}: {report}");
    }
}

#[test]
fn wrong_defaults_drift_stale_build_and_illegal_precedence_fail_closed() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let snapshot = fixture(dir);
    let left = evidence(&snapshot, "left", 0, &["default"]);
    let right = evidence(&snapshot, "right", 0, &["default"]);
    let default_claim = evidence(&snapshot, "right", 1, &["default"]);
    assert!(has(
        &review(request(dir, &left, &default_claim)),
        "default_value_mismatch",
        Some("right")
    ));
    let divergent = evidence(&snapshot, "right", 1, &["default", "env"]);
    assert!(has(
        &review(request(dir, &left, &divergent)),
        "effective_parity_mismatch",
        None
    ));
    for sources in [&["default", "local"][..], &["default", "env", "file"][..]] {
        let wrong = evidence(&snapshot, "right", 0, sources);
        assert!(has(
            &review(request(dir, &left, &wrong)),
            "invalid_resolution",
            Some("right")
        ));
    }
    let mut stale = right.clone();
    stale["build_sha256"] = json!("f".repeat(64));
    assert!(has(
        &review(request(dir, &left, &stale)),
        "stale_or_wrong_producer",
        Some("right")
    ));
    let pinned = request(dir, &left, &right);
    fs::write(
        dir.join("config.rs"),
        "scan_delay = 1;\nread_file_delay();\nread_env_delay();\n",
    )
    .unwrap();
    assert!(has(
        &review(pinned),
        "stale_or_wrong_producer",
        Some("left")
    ));
}

#[test]
fn missing_or_malformed_evidence_does_not_leak_sensitive_content() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let snapshot = fixture(dir);
    let source_only = review(json!({"base_dir":dir}));
    assert_eq!(source_only["parity"], "unknown");
    let left = evidence(&snapshot, "left", 0, &["default"]);
    let right = evidence(&snapshot, "right", 0, &["default"]);
    let pinned = request(dir, &left, &right);
    fs::remove_file(dir.join("right-evidence.json")).unwrap();
    assert!(has(&review(pinned), "artifact_unavailable", Some("right")));
    let mut invalid = right;
    invalid["accidental-private-token"] = json!("canary-secret");
    let report = review(request(dir, &left, &invalid));
    assert!(has(&report, "malformed_artifact", Some("right")));
    assert!(!report.to_string().contains("canary-secret"));
    assert!(!report.to_string().contains("accidental-private-token"));
}
