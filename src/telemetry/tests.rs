use super::*;
use std::sync::atomic::AtomicBool;

fn setup(level: &str) -> (tempfile::TempDir, Config, Telemetry) {
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = Config::load();
    cfg.home = dir.path().into();
    cfg.log_path = dir.path().join("calls.jsonl");
    cfg.telemetry_level = level.into();
    let telemetry = Telemetry::new(&cfg);
    (dir, cfg, telemetry)
}

fn rows(cfg: &Config, telemetry: &Telemetry) -> Vec<Value> {
    assert!(telemetry.flush());
    std::fs::read_dir(cfg.home.join("features"))
        .unwrap()
        .flatten()
        .flat_map(|f| {
            std::fs::read_to_string(f.path())
                .unwrap()
                .lines()
                .map(|line| serde_json::from_str(line).unwrap())
                .collect::<Vec<Value>>()
        })
        .collect()
}

#[tokio::test]
async fn stage_and_model_records_are_correlated_without_content() {
    let (_dir, cfg, telemetry) = setup("stages");
    let mut guard = telemetry.begin(
        "contract_critic",
        "mcp",
        "codex",
        &json!({"key":"PRIVATE_INPUT"}),
        || false,
    );
    guard
        .scope(async {
            stage(
                "validate",
                "end",
                &json!({"success":false,"error":"PRIVATE_ERROR","evidence_dir":"PRIVATE_PATH"}),
            );
            model_usage(
                &json!({"input_tokens":100,"output_tokens":null,"prompt":"PRIVATE_PROMPT"}),
            );
            spawn_blocking(|| stage("worker", "end", &json!({"count":1})))
                .await
                .unwrap();
        })
        .await;
    guard.finish("success", Some(23), Some(false));
    let records = rows(&cfg, &telemetry);
    assert_eq!(records.len(), 5);
    assert!(
        records
            .iter()
            .all(|r| r["call_id"] == records[0]["call_id"])
    );
    assert!(
        !serde_json::to_string(&records)
            .unwrap()
            .contains("PRIVATE_")
    );
    assert!(
        records
            .iter()
            .find(|r| r["phase"] == "model_usage")
            .unwrap()["output_tokens"]
            .is_null()
    );
    assert_eq!(records.last().unwrap()["domain_approval"], false);
}

#[test]
fn dropped_calls_preserve_cancellation_and_abandonment() {
    let (_dir, cfg, telemetry) = setup("features");
    let cancelled = Arc::new(AtomicBool::new(false));
    let check = cancelled.clone();
    let guard = telemetry.begin("cli_run", "mcp", "unknown", &Value::Null, move || {
        check.load(Ordering::Relaxed)
    });
    cancelled.store(true, Ordering::Relaxed);
    drop(guard);
    drop(telemetry.begin("status", "mcp", "unknown", &Value::Null, || false));
    let records = rows(&cfg, &telemetry);
    assert!(records.iter().any(|r| r["outcome"] == "cancelled"));
    assert!(records.iter().any(|r| r["outcome"] == "abandoned"));
}

#[tokio::test]
async fn aggregate_omits_feature_detail_and_off_stores_nothing() {
    let (_dir, cfg, telemetry) = setup("aggregate");
    let mut guard = telemetry.begin("secret_feature", "mcp", "unknown", &Value::Null, || false);
    guard
        .scope(async {
            stage("stage", "end", &json!({"count":1}));
            model_usage(&json!({"input_tokens":1}));
        })
        .await;
    guard.finish("success", Some(1), None);
    let records = rows(&cfg, &telemetry);
    assert_eq!(records.len(), 2);
    assert!(records.iter().all(|r| r["feature"].is_null()));
    let (_dir, cfg, telemetry) = setup("off");
    drop(telemetry.begin("status", "mcp", "unknown", &Value::Null, || false));
    assert!(!cfg.home.join("features").exists());
}

#[test]
fn failure_to_write_is_visible_without_failing_the_operation() {
    let (_dir, cfg, telemetry) = setup("features");
    std::fs::write(cfg.home.join("features"), b"not a directory").unwrap();
    let mut guard = telemetry.begin("status", "mcp", "unknown", &Value::Null, || false);
    guard.finish("success", Some(1), None);
    assert!(telemetry.flush());
    assert!(telemetry.health()["write_errors"].as_u64().unwrap() > 0);
    assert!(telemetry.health()["dropped"].as_u64().unwrap() > 0);
}

#[test]
fn payload_count_is_utf8_bytes_not_characters_or_token_estimate() {
    let value = json!({"text":"é"});
    assert_eq!(
        serialized_bytes(&value),
        Some(serde_json::to_vec(&value).unwrap().len() as u64)
    );
}

#[test]
fn invalid_segments_consume_the_report_file_budget() {
    let (_dir, cfg, _telemetry) = setup("off");
    let dir = cfg.home.join("features");
    std::fs::create_dir_all(&dir).unwrap();
    for n in 0..140 {
        std::fs::write(dir.join(format!("feature-invalid-{n:03}.jsonl")), [0xff]).unwrap();
    }
    let result = report(&cfg);
    assert_eq!(result["files"], 128);
    assert_eq!(result["bytes_read"], 128);
    assert_eq!(result["malformed_rows"], 128);
    assert_eq!(result["partial"], true);
}

#[test]
fn recording_budget_preserves_evidence_and_reports_loss() {
    let (_dir, mut cfg, _) = setup("off");
    cfg.telemetry_level = "features".into();
    cfg.telemetry_segment_bytes = 16_384;
    cfg.telemetry_max_segments = 1;
    let telemetry = Telemetry::new(&cfg);
    for _ in 0..40 {
        let mut guard = telemetry.begin("status", "mcp", "unknown", &Value::Null, || false);
        guard.finish("success", Some(1), None);
        assert!(telemetry.flush());
    }
    let entries: Vec<_> = std::fs::read_dir(cfg.home.join("features"))
        .unwrap()
        .flatten()
        .collect();
    assert_eq!(entries.len(), 1);
    assert!(entries[0].metadata().unwrap().len() <= 16_384);
    assert!(telemetry.health()["persisted"].as_u64().unwrap() > 0);
    assert!(telemetry.health()["dropped"].as_u64().unwrap() > 0);
}

/// Synthetic debug-build overhead probe, not a workload/token-savings benchmark.
#[test]
#[ignore = "explicit bounded measurement; prints timings"]
fn telemetry_overhead_probe() {
    let input = json!({"payload":"x".repeat(16_384)});
    for level in ["off", "features", "stages"] {
        let (_dir, _cfg, telemetry) = setup(level);
        let started = Instant::now();
        for n in 0..500 {
            let mut guard = telemetry.begin("probe", "mcp", "unknown", &input, || false);
            guard.finish("success", Some(0), None);
            if n % 50 == 49 {
                assert!(telemetry.flush());
            }
        }
        assert!(telemetry.flush());
        println!(
            "telemetry_probe level={level} calls=500 input_bytes_per_call={} elapsed_us={} health={}",
            serialized_bytes(&input).unwrap(),
            started.elapsed().as_micros(),
            telemetry.health()
        );
        assert_eq!(telemetry.health()["dropped"], 0);
    }
}
