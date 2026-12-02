//! Deterministic request contracts. No backend, model, service unload or shared GPU is used.
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use kritic::config::Config;
use kritic::critic::{
    CriticResult, RequestContext, RequestMetadata, critic_diff_with_request, critic_with_request,
};
use kritic::kev::{Answer, Decider, Decision, Question};
use serde_json::Value;

fn request(ms: u64) -> RequestContext {
    RequestContext::new(
        Duration::from_millis(ms),
        RequestMetadata::new("test", &[], None, "test", None, None),
    )
}

struct StallAfter {
    completed_calls: usize,
    calls: AtomicUsize,
}
impl Decider for StallAfter {
    async fn decide(
        &self,
        _: &Value,
        questions: &BTreeMap<String, Question>,
    ) -> Result<Decision, String> {
        if self.calls.fetch_add(1, Ordering::SeqCst) >= self.completed_calls {
            return std::future::pending().await;
        }
        Ok(Decision {
            answers: questions
                .keys()
                .map(|key| {
                    (
                        key.clone(),
                        Answer {
                            value: if key == "quality" { 4.0 } else { 0.01 },
                            choice: if key == "severity" {
                                Some("none".into())
                            } else {
                                None
                            },
                            probabilities: None,
                            confidence: 0.99,
                        },
                    )
                })
                .collect(),
            ..Default::default()
        })
    }
}

#[tokio::test]
async fn preparation_stall_preserves_unknown_units_and_phase() {
    for phase in ["backend", "gpu_wait", "gpu_lease", "gpu_prepare"] {
        let r = request(20);
        r.phase(phase);
        let error = r
            .bound(std::future::pending::<Result<(), String>>())
            .await
            .unwrap_err();
        assert!(error.contains("0/unknown units complete"));
        let s = r.snapshot();
        assert_eq!((s.phase.as_str(), s.done, s.total), (phase, 0, None));
        assert!(error.contains(&s.request_id));
    }
}

#[tokio::test]
async fn scoring_and_completeness_stalls_preserve_actual_partial_units_in_both_modes() {
    for diff_mode in [false, true] {
        for completed in [0, 1, 2] {
            let r = request(30);
            let d = StallAfter {
                completed_calls: completed,
                calls: AtomicUsize::new(0),
            };
            let cfg = Config::load();
            let mut result = if diff_mode {
                critic_diff_with_request(&d, &cfg, "task", "diff --git a/a.rs b/a.rs\n@@ -0,0 +1 @@\n+let a = 1;\ndiff --git a/b.rs b/b.rs\n@@ -0,0 +1 @@\n+let b = 2;\n", 0, &r).await
            } else {
                critic_with_request(
                    &d,
                    &cfg,
                    "task",
                    &[
                        ("a.rs".into(), "let a = 1;".into()),
                        ("b.rs".into(), "let b = 2;".into()),
                    ],
                    0,
                    &r,
                )
                .await
            };
            result.attach_request(&r);
            let s = result.request.as_ref().unwrap();
            assert_eq!((s.done, s.total), (completed, Some(2)));
            assert_eq!(s.completed_units.len(), completed);
            assert_eq!(result.chunks_scored, completed);
            assert_eq!(
                s.phase,
                if completed == 2 {
                    "completeness"
                } else {
                    "score_units"
                }
            );
            assert_eq!(
                (result.approval, result.correctness, result.completeness),
                (None, None, None)
            );
            assert!(!result.kev_ok);
            assert!(
                result
                    .error
                    .as_ref()
                    .unwrap()
                    .contains(&format!("{completed}/2 units complete"))
            );
        }
    }
}

#[tokio::test]
async fn phases_consume_the_same_absolute_clock() {
    let r = request(100);
    r.phase("backend");
    r.bound(async {
        tokio::time::sleep(Duration::from_millis(70)).await;
        Ok(())
    })
    .await
    .unwrap();
    r.phase("completeness");
    r.units(2, 2);
    assert!(
        r.bound(std::future::pending::<Result<(), String>>())
            .await
            .unwrap_err()
            .contains("2/2 units complete")
    );
    assert!(r.snapshot().elapsed_ms < 180);
}

#[tokio::test]
async fn blocking_loader_overrun_is_measured_without_claiming_cancellation() {
    let r = request(10);
    r.phase("load_files");
    let error = r
        .blocking(|| std::thread::sleep(Duration::from_millis(25)))
        .unwrap_err();
    assert!(error.contains("it was not cancelled"));
    let s = r.snapshot();
    assert!(s.blocking_overrun);
    assert!(s.elapsed_ms >= 25);
    assert_eq!(s.total, None);
}

#[tokio::test]
async fn metadata_is_redacted_and_executable_identity_does_not_invent_source_revision() {
    let secret = "SECRET-DO-NOT-RETAIN";
    let r = RequestContext::new(
        Duration::from_secs(5),
        RequestMetadata::new(
            "supplied_diff",
            &[secret.into()],
            Some(secret),
            secret,
            Some(secret),
            Some(secret),
        ),
    );
    r.identify_build().unwrap();
    let snapshot = r.snapshot();
    let serialized = serde_json::to_string(&snapshot).unwrap();
    assert!(!serialized.contains(secret));
    assert_eq!(snapshot.metadata.path_count, 1);
    let build = snapshot.build.unwrap();
    assert_eq!(build.source_revision, None);
    assert_eq!(build.executable_sha256.unwrap().len(), 64);
}

#[tokio::test]
async fn metadata_hashing_consumes_the_request_clock_and_keeps_its_overrun_phase() {
    let r = RequestContext::new_with_metadata(Duration::from_millis(10), || {
        std::thread::sleep(Duration::from_millis(25));
        RequestMetadata::new("files", &["bounded.rs".into()], None, "test", None, None)
    });
    let error = r.identify_build().unwrap_err();
    let s = r.snapshot();
    assert_eq!(s.phase, "request_metadata");
    assert_eq!(s.metadata.path_count, 1);
    assert!(s.blocking_overrun);
    assert!(s.elapsed_ms >= 25);
    assert!(error.contains("it was not cancelled"));
}

#[tokio::test]
async fn synchronous_completeness_overrun_keeps_n_of_n_without_false_cancellation() {
    let r = request(10);
    r.units(2, 2);
    let error = r
        .prepare_completeness(|| std::thread::sleep(Duration::from_millis(25)))
        .unwrap_err();
    let s = r.snapshot();
    assert_eq!(s.phase, "completeness");
    assert_eq!((s.done, s.total), (2, Some(2)));
    assert!(s.blocking_overrun);
    assert!(error.contains("it was not cancelled"));
}

#[tokio::test]
async fn audit_retains_redacted_request_identity_and_progress() {
    let dir = tempfile::tempdir().unwrap();
    let secret = "SECRET-DO-NOT-RETAIN";
    let r = RequestContext::new_with_metadata(Duration::from_secs(1), || {
        RequestMetadata::new(
            "supplied_diff",
            &[secret.into()],
            Some(secret),
            secret,
            Some(secret),
            Some(secret),
        )
    });
    r.phase("completeness");
    r.units(2, 2);
    let mut result = CriticResult::default();
    result.attach_request(&r);
    let mut cfg = Config::load();
    cfg.log_path = dir.path().join("audit.jsonl");
    cfg.telemetry_level = "off".into();
    kritic::tools::audit(&cfg, "critic_score", &result);
    let raw = std::fs::read_to_string(&cfg.log_path).unwrap();
    assert!(!raw.contains(secret));
    let audit: Value = serde_json::from_str(raw.trim()).unwrap();
    assert_eq!(audit["request"]["request_id"], r.snapshot().request_id);
    assert_eq!(audit["request"]["phase"], "completeness");
    assert_eq!(audit["request"]["done"], 2);
    assert_eq!(audit["request"]["total"], 2);
}

#[tokio::test]
async fn supplied_diff_bypasses_git_even_with_an_invalid_base() {
    let r = request(100);
    let diff = "@@ -0,0 +1 @@\n+supplied\n";
    let actual = kritic::tools::critic_diff_input(
        Some(diff.into()),
        Some("/does-not-exist"),
        &["secret".into()],
        &r,
    )
    .await
    .unwrap();
    assert_eq!(actual, diff);
    assert_eq!(r.snapshot().phase, "received");
}

#[tokio::test]
async fn tracked_and_untracked_git_reads_both_obey_path_scope() {
    let dir = tempfile::tempdir().unwrap();
    for args in [
        vec!["init", "-q"],
        vec!["config", "user.name", "fixture"],
        vec!["config", "user.email", "fixture@example.invalid"],
    ] {
        git(dir.path(), &args);
    }
    for name in ["keep.rs", "outside.rs"] {
        std::fs::write(dir.path().join(name), "before\n").unwrap();
    }
    git(dir.path(), &["add", "."]);
    git(dir.path(), &["commit", "-qm", "fixture"]);
    std::fs::write(dir.path().join("keep.rs"), "SCOPED_TRACKED\n").unwrap();
    std::fs::write(dir.path().join("outside.rs"), "OUTSIDE_TRACKED\n").unwrap();
    std::fs::write(dir.path().join("new.rs"), "SCOPED_NEW\n").unwrap();
    std::fs::write(dir.path().join("outside-new.rs"), "OUTSIDE_NEW\n").unwrap();
    let r = request(5000);
    let diff = kritic::tools::git_diff_with_request(
        dir.path().to_str(),
        &["keep.rs".into(), "new.rs".into()],
        &r,
    )
    .await
    .unwrap();
    assert!(diff.contains("SCOPED_TRACKED"));
    assert!(diff.contains("SCOPED_NEW"));
    assert!(!diff.contains("OUTSIDE_"));
}

fn git(base: &std::path::Path, args: &[&str]) {
    let output = kritic::proc::hidden_command("git")
        .arg("-C")
        .arg(base)
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn owned_child_fixture() {
    if std::env::var_os("KRITIC_REQUEST_CHILD").is_some() {
        std::thread::sleep(Duration::from_secs(30));
    }
}

#[tokio::test]
async fn deadline_kills_and_reaps_only_the_owned_child() {
    let r = request(500);
    r.phase("git_diff");
    let mut command = tokio::process::Command::new(std::env::current_exe().unwrap());
    command
        .args(["--exact", "owned_child_fixture", "--nocapture"])
        .env("KRITIC_REQUEST_CHILD", "1");
    let error = r.command(&mut command).await.unwrap_err();
    assert!(
        error.contains("owned child kill attempted (accepted); direct child exit confirmed"),
        "{error}"
    );
    assert!(error.contains("descendants unknown"));
    assert!(!error.contains("remote cancellation unconfirmed"));
}

#[tokio::test]
async fn invalidation_clears_aggregate_success_but_keeps_diagnostics() {
    let r = request(100);
    let mut result = CriticResult {
        approval: Some(true),
        kev_ok: true,
        correctness: Some(10.0),
        ..Default::default()
    };
    result.invalidate("overrun".into());
    result.attach_request(&r);
    assert_eq!((result.approval, result.correctness), (None, None));
    assert!(!result.kev_ok);
    assert!(result.request.is_some());
}
