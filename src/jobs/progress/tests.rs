use super::*;

fn work(completed: u64, total: u64) -> Work {
    Work {
        completed,
        total,
        unit: Some("cases".into()),
        label: None,
    }
}
fn fixture() -> PathBuf {
    let base = std::env::var_os("KRITIC_TEST_SCRATCH")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("kritic-job-progress-tests"));
    fs::create_dir_all(&base).unwrap();
    let root = tempfile::Builder::new()
        .prefix("case-")
        .tempdir_in(base)
        .unwrap()
        .keep();
    store::atomic_json(&root.join(".scratch.json"), &json!({
            "owner":"kritic-progress-tests","purpose":"Disposable deterministic job-progress fixture",
            "created":chrono::Utc::now().to_rfc3339(),"disposable":true
        })).unwrap();
    root
}
fn plan() -> Plan {
    serde_json::from_value(json!({
            "job_id":"progress-test","goal":"Observe fixture","authorization":"Test only",
            "input_revision":"fixture-v1","completion_criteria":["Inspect retained evidence"],
            "batch":{"commands":[{"id":"one","program":"never-executed","args":[],"cwd":null,"timeout_s":null}],
                "timeout_s":5,"max_output_chars":400},"supervision":null
        })).unwrap()
}
fn schedule(root: &Path) {
    fs::create_dir_all(root.join("batch/one")).unwrap();
    store::atomic_json(&root.join("batch/launches.json"), &vec![0usize]).unwrap();
}

#[test]
fn eta_requires_advancing_samples_separated_by_one_second() {
    let mut estimate = Estimate::default();
    assert_eq!(
        estimate.sample(work(1, 10), 0, 10_000, Some(10_000)).0,
        None
    );
    assert_eq!(
        estimate.sample(work(2, 10), 500, 10_500, Some(10_500)).0,
        None
    );
    assert_eq!(
        estimate.sample(work(5, 10), 2_000, 12_000, Some(12_000)).0,
        Some(2.5)
    );
    assert_eq!(
        estimate.sample(work(5, 10), 3_000, 13_000, Some(13_000)).1,
        "no_advancing_units"
    );
}
#[test]
fn eta_resets_counters_totals_units_and_stale_producer_data() {
    let mut estimate = Estimate::default();
    estimate.sample(work(1, 10), 0, 10_000, Some(10_000));
    assert!(
        estimate
            .sample(work(5, 10), 2_000, 12_000, Some(12_000))
            .0
            .is_some()
    );
    assert_eq!(
        estimate.sample(work(2, 10), 3_000, 13_000, Some(13_000)).1,
        "counter_or_total_reset"
    );
    assert_eq!(
        estimate.sample(work(3, 20), 4_000, 14_000, Some(14_000)).0,
        None
    );
    let mut changed = work(4, 20);
    changed.unit = Some("files".into());
    assert_eq!(
        estimate.sample(changed, 5_000, 15_000, Some(15_000)).0,
        None
    );
    assert_eq!(
        estimate.sample(work(5, 20), 40_001, 50_001, Some(15_000)).1,
        "producer_data_stale"
    );
    assert_eq!(
        estimate.sample(work(6, 20), 41_000, 51_000, Some(51_000)).1,
        "need_two_advancing_samples"
    );
    assert_eq!(
        estimate
            .sample(work(21, 20), 42_000, 52_000, Some(52_000))
            .1,
        "invalid_units"
    );
    assert_eq!(
        estimate.sample(work(0, 0), 43_000, 53_000, Some(53_000)).1,
        "no_finite_total"
    );
}
#[test]
fn quiet_or_output_active_execution_does_not_invent_eta_or_stall() {
    let root = fixture();
    schedule(&root);
    let mut monitor = Monitor::new();
    monitor.publish(&root, &plan(), false);
    let quiet = snapshot(&root);
    assert_eq!(quiet["commands"][0]["state"], "scheduled_or_running");
    assert!(quiet["commands"][0]["eta_seconds"].is_null());
    assert_eq!(quiet["commands"][0]["eta_reason"], "not_reported");
    assert!(quiet["last_output_activity_elapsed_ms"].is_null());
    fs::write(root.join("batch/one/stdout.txt"), b"working").unwrap();
    monitor.publish(&root, &plan(), false);
    let active = snapshot(&root);
    assert_eq!(active["commands"][0]["stdout_bytes"], 7);
    assert!(active["commands"][0]["eta_seconds"].is_null());
    assert_ne!(active["commands"][0]["state"], "stalled");
    assert!(active["last_output_activity_elapsed_ms"].is_number());
}
#[test]
fn invalid_or_oversized_sidecars_never_publish_unbounded_labels() {
    let root = fixture();
    schedule(&root);
    let secret = "PRIVATE_LABEL_".repeat(100);
    store::atomic_json(
        &root.join("batch/one/work-progress.json"),
        &json!({"completed":1,"total":10,"label":secret}),
    )
    .unwrap();
    let mut monitor = Monitor::new();
    monitor.publish(&root, &plan(), false);
    let observed = snapshot(&root);
    assert!(observed["commands"][0]["work_progress"].is_null());
    assert!(
        !serde_json::to_string(&observed)
            .unwrap()
            .contains("PRIVATE_LABEL_")
    );
    assert!(observed["progress_error_count"].as_u64().unwrap() > 0);
    fs::write(root.join("batch/one/work-progress.json"), vec![b' '; 4097]).unwrap();
    assert!(small::<Work>(&root, "batch/one/work-progress.json", 4096).is_err());
}
#[test]
fn snapshot_invalidates_stale_heartbeat_and_does_not_modify_evidence() {
    let root = fixture();
    store::atomic_json(
        &root.join("progress.json"),
        &json!({
            "schema":1,"heartbeat_at_ms":0,"execution_observed_finished":false,
            "commands":[{"eta_seconds":2.0,"producer_updated_at_ms":0}],"next_check_in_ms":1
        }),
    )
    .unwrap();
    let before = fs::read(root.join("progress.json")).unwrap();
    let observed = snapshot(&root);
    assert_eq!(observed["heartbeat"], "stale_or_clock_unknown");
    assert!(observed["commands"][0]["eta_seconds"].is_null());
    assert_eq!(observed["next_check_in_ms"], 30_000);
    assert_eq!(fs::read(root.join("progress.json")).unwrap(), before);
}
#[tokio::test]
async fn observation_failure_never_aborts_execution_and_errors_reach_receipt() {
    let root = fixture();
    fs::create_dir(root.join("progress.json")).unwrap();
    let execution = async {
        tokio::task::yield_now().await;
        fs::write(root.join("executed-once"), b"done").unwrap();
        Ok(json!({"success":true,"marker":17}))
    };
    let observed = observe(&root, &plan(), execution).await.unwrap();
    assert_eq!(fs::read(root.join("executed-once")).unwrap(), b"done");
    assert_eq!(observed["marker"], 17);
    assert!(observed["progress_error_count"].as_u64().unwrap() > 0);
    assert!(!observed["progress_errors"].as_array().unwrap().is_empty());
}
#[tokio::test]
async fn original_execution_error_survives_monitoring_failure() {
    let root = fixture();
    fs::create_dir(root.join("progress.json")).unwrap();
    let error = observe(&root, &plan(), async {
        Err("original execution failure".into())
    })
    .await
    .unwrap_err();
    assert_eq!(error, "original execution failure");
}
#[test]
fn immutable_checkpoint_records_identity_without_claiming_task_completion() {
    let root = fixture();
    schedule(&root);
    store::atomic_json(
        &root.join("batch/checkpoint-1.json"),
        &json!([{"id":"one","status":"succeeded"}]),
    )
    .unwrap();
    let mut monitor = Monitor::new();
    monitor.publish(&root, &plan(), false);
    let observed = snapshot(&root);
    assert_eq!(observed["checkpointed_commands"], 1);
    assert_eq!(observed["commands"][0]["state"], "succeeded");
    assert_eq!(observed["goal_verified"], false);
}
#[cfg(unix)]
#[test]
fn sidecar_and_parent_symlinks_are_rejected() {
    use std::os::unix::fs::symlink;
    let root = fixture();
    schedule(&root);
    fs::write(root.join("other"), b"{}").unwrap();
    symlink(
        root.join("other"),
        root.join("batch/one/work-progress.json"),
    )
    .unwrap();
    assert!(small::<Work>(&root, "batch/one/work-progress.json", 4096).is_err());
}

#[test]
fn final_packet_retains_reported_units_without_claiming_goal_completion() {
    let root = fixture();
    let p = plan();
    schedule(&root);
    store::atomic_json(
        &root.join("batch/one/work-progress.json"),
        &json!({"completed":3,"total":3,"unit":"cases"}),
    )
    .unwrap();
    let mut monitor = Monitor::new();
    monitor
        .rows(&p, &json!([{"id":"one","status":"succeeded"}]))
        .unwrap();
    monitor.publish(&root, &p, true);
    let packet = snapshot(&root);
    assert_eq!(packet["commands"][0]["work_progress"]["completed"], 3);
    assert_eq!(packet["commands"][0]["state"], "succeeded");
    assert_eq!(packet["commands"][0]["eta_seconds"], Value::Null);
    assert_eq!(packet["goal_verified"], false);
    assert_eq!(packet["worker_pid"], std::process::id());
}
