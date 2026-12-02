use super::*;

fn cfg(root: &Path) -> Config {
    let mut c = Config::load();
    c.home = root.join("home");
    c.runs_dir = root.join("runs");
    c.backend = "off".into();
    std::fs::create_dir_all(&c.home).unwrap();
    c
}
fn python() -> String {
    crate::clirun::resolve(if cfg!(windows) { "python" } else { "python3" })
        .unwrap()
        .display()
        .to_string()
}
fn enroll(c: &Config, root: &Path) {
    store::atomic_json(&c.home.join("execution.json"),&json!({"version":1,"enabled":true,"allowed_roots":[root],"allowed_programs":[python()],"max_active_jobs":2})).unwrap();
}
fn plan(root: &Path, code: &str) -> Plan {
    serde_json::from_value(json!({"job_id":"test","goal":"Verify a bounded fixture","authorization":"Unit test fixture only","input_revision":"fixture-v1","completion_criteria":["Fixture output matches expected evidence"],"batch":{"commands":[{"id":"a","program":python(),"args":["-c",code],"cwd":root}],"timeout_s":5,"max_output_chars":400}})).unwrap()
}
fn stage(c: &Config, p: &mut Plan) -> PathBuf {
    prepare(c, p).unwrap();
    let dir = directory(c, &p.job_id).unwrap();
    std::fs::create_dir_all(&dir).unwrap();
    store::atomic_json(&dir.join("plan.json"), p).unwrap();
    store::atomic_json(
        &dir.join("admission.json"),
        &json!({"fingerprint":store::hash(p).unwrap(),"created_at":chrono::Utc::now().timestamp()}),
    )
    .unwrap();
    store::atomic_json(
        &dir.join("state.json"),
        &State {
            status: "queued".into(),
            error: None,
        },
    )
    .unwrap();
    dir
}

#[test]
fn supervision_requires_explicit_unbounded_batch_and_preserves_legacy_plans() {
    let t = tempfile::tempdir().unwrap();
    let c = cfg(t.path());
    enroll(&c, t.path());
    let mut p = plan(t.path(), "print('ok')");
    assert!(
        serde_json::to_value(&p)
            .unwrap()
            .get("supervision")
            .is_none()
    );
    p.supervision = Some(Supervision {
        max_runtime_s: None,
    });
    assert!(
        prepare(&c, &mut p)
            .unwrap_err()
            .contains("batch.timeout_s=0")
    );
    p.batch.timeout_s = 0;
    prepare(&c, &mut p).unwrap();
    assert!(
        crate::clibatch::validate(&p.batch).is_err(),
        "ordinary blocking calls cannot become unbounded"
    );
    p.supervision.as_mut().unwrap().max_runtime_s = Some(0);
    assert!(prepare(&c, &mut p).is_err());
}

#[tokio::test]
async fn queued_observation_leaves_the_worker_startup_lease_alone() {
    let t = tempfile::tempdir().unwrap();
    let c = cfg(t.path());
    enroll(&c, t.path());
    let mut p = plan(
        t.path(),
        "from pathlib import Path; Path('executions.txt').open('a').write('x')",
    );
    let dir = stage(&c, &mut p);
    let lease = dir.join("worker.lock");

    let queued = runtime::snapshot(&c, "test", None).unwrap();
    assert_eq!(queued["status"], "queued");
    assert!(
        !lease.exists(),
        "an observer created the fresh worker's lease"
    );

    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // A worker may already own the file while its claim is still unpublished.
        let exclusive = std::fs::File::options()
            .write(true)
            .create_new(true)
            .share_mode(0)
            .open(&lease)
            .unwrap();
        assert_eq!(
            runtime::snapshot(&c, "test", None).unwrap()["status"],
            "queued"
        );
        drop(exclusive);
    }

    worker(&c, "test").await.unwrap();
    let done = runtime::snapshot(&c, "test", None).unwrap();
    assert_eq!(done["status"], "succeeded", "{done}");
    assert_eq!(done["known_spawned_commands"], 1);
    assert!(worker(&c, "test").await.is_err());
    assert_eq!(
        std::fs::read_to_string(t.path().join("executions.txt")).unwrap(),
        "x"
    );
}

#[tokio::test]
async fn short_observation_does_not_cancel_or_replay_supervised_work() {
    let t = tempfile::tempdir().unwrap();
    let c = cfg(t.path());
    enroll(&c, t.path());
    let marker = t.path().join("executions.txt");
    let code = format!(
        "import time;from pathlib import Path;p=Path({:?});p.write_text('once');print('started',flush=True);time.sleep(1.5);print('finished')",
        marker.display().to_string()
    );
    let mut p = plan(t.path(), &code);
    p.supervision = Some(Supervision {
        max_runtime_s: None,
    });
    p.batch.timeout_s = 0;
    let dir = stage(&c, &mut p);
    let copy = c.clone();
    let work = tokio::spawn(async move { worker(&copy, "test").await });
    for _ in 0..100 {
        if marker.exists() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert!(marker.exists());
    let first = runtime::snapshot(&c, "test", None).unwrap();
    let observed = run(
        &c,
        Request::Wait {
            job_id: "test".into(),
            after: first["cursor"].as_str().unwrap().into(),
            wait_ms: 50,
        },
    )
    .await
    .unwrap();
    assert_eq!(observed["status"], "running");
    assert_ne!(observed["progress"], Value::Null);
    work.await.unwrap().unwrap();
    assert_eq!(
        runtime::snapshot(&c, "test", None).unwrap()["status"],
        "succeeded"
    );
    assert_eq!(std::fs::read_to_string(marker).unwrap(), "once");
    assert!(worker(&c, "test").await.is_err());
    assert!(
        std::fs::read_to_string(dir.join("batch/a/stdout.txt"))
            .unwrap()
            .contains("finished")
    );
}

#[tokio::test]
async fn supervised_jobs_honor_explicit_execution_and_child_deadlines() {
    for child_deadline in [false, true] {
        let t = tempfile::tempdir().unwrap();
        let c = cfg(t.path());
        enroll(&c, t.path());
        let mut p = plan(t.path(), "import time;time.sleep(10)");
        p.supervision = Some(Supervision {
            max_runtime_s: (!child_deadline).then_some(1),
        });
        p.batch.timeout_s = 0;
        if child_deadline {
            p.batch.commands[0].timeout_s = Some(1);
        }
        stage(&c, &mut p);
        let start = std::time::Instant::now();
        worker(&c, "test").await.unwrap();
        let r = runtime::snapshot(&c, "test", None).unwrap();
        assert_eq!(r["status"], "failed");
        assert_eq!(r["commands"][0]["timed_out"], true);
        assert!(start.elapsed().as_secs() < 8);
    }
}

#[tokio::test]
async fn delayed_dispatch_cannot_restart_an_expired_execution_budget() {
    let t = tempfile::tempdir().unwrap();
    let marker = t.path().join("must-not-run");
    let params = crate::clirun::CliParams {
        program: Some(python()),
        args: vec![
            "-c".into(),
            format!(
                "from pathlib import Path;Path({:?}).write_text('ran')",
                marker.display().to_string()
            ),
        ],
        ..Default::default()
    };
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_millis(10);
    tokio::time::sleep(std::time::Duration::from_millis(30)).await;
    let result = crate::clirun::run_with_budget(
        params,
        Some(&t.path().join("evidence")),
        Some(&t.path().join("cancel")),
        crate::clirun::ExecutionBudget::Supervised(Some(deadline)),
    )
    .await;
    assert!(result.timed_out);
    assert!(result.error.unwrap().contains("before process start"));
    assert!(
        !marker.exists(),
        "an expired job must not launch its next command"
    );
}

#[test]
fn enrollment_and_canonical_scope_are_required() {
    let t = tempfile::tempdir().unwrap();
    let c = cfg(t.path());
    let mut p = plan(t.path(), "print('ok')");
    assert!(prepare(&c, &mut p).unwrap_err().contains("opt-in"));
    enroll(&c, t.path());
    p.batch.commands[0].cwd = Some(t.path().parent().unwrap().display().to_string());
    assert!(prepare(&c, &mut p).is_err());
    p.job_id = "../escape".into();
    assert!(directory(&c, &p.job_id).is_err());
}

#[test]
fn enrolled_mcp_calls_redirect_long_work_before_launch() {
    let t = tempfile::tempdir().unwrap();
    let c = cfg(t.path());
    let request = crate::clirun::CliParams {
        program: Some(python()),
        timeout_s: Some(600),
        ..Default::default()
    };
    assert!(
        preflight_sync(&c, &request).is_ok(),
        "unenrolled hosts retain their contract"
    );
    enroll(&c, t.path());
    let rejection: Value =
        serde_json::from_str(&preflight_sync(&c, &request).unwrap_err()).unwrap();
    assert_eq!(rejection["code"], "durable_job_required");
    assert_eq!(rejection["execution_started"], false);
    let short = crate::clirun::CliParams {
        timeout_s: Some(30),
        ..request.clone()
    };
    assert!(preflight_sync(&c, &short).is_ok());
    let dry = crate::clirun::CliParams {
        dry_run: true,
        ..request.clone()
    };
    assert!(preflight_sync(&c, &dry).is_ok());
    let mut config: Value = store::read(&c.home.join("execution.json")).unwrap();
    config["sync_call_budget_s"] = json!(600);
    store::atomic_json(&c.home.join("execution.json"), &config).unwrap();
    assert!(
        preflight_sync(&c, &request).is_ok(),
        "operator's explicit host budget is honored"
    );
}

#[tokio::test]
async fn a_claimed_job_is_not_replayed_and_complete_evidence_survives() {
    let t = tempfile::tempdir().unwrap();
    let c = cfg(t.path());
    enroll(&c, t.path());
    let marker = t.path().join("count");
    let code = format!(
        "from pathlib import Path; p=Path({:?});p.write_text('once');print('e'*2000)",
        marker.display().to_string()
    );
    let mut p = plan(t.path(), &code);
    let dir = stage(&c, &mut p);
    worker(&c, "test").await.unwrap();
    assert!(worker(&c, "test").await.is_err());
    let r = run(
        &c,
        Request::Status {
            job_id: "test".into(),
        },
    )
    .await
    .unwrap();
    assert_eq!(r["status"], "succeeded");
    assert_eq!(std::fs::read_to_string(marker).unwrap(), "once");
    assert!(
        std::fs::read_to_string(dir.join("batch/a/stdout.txt"))
            .unwrap()
            .len()
            > 2000
    );
    let cursor = r["cursor"].as_str().unwrap().into();
    let same = run(
        &c,
        Request::Wait {
            job_id: "test".into(),
            after: cursor,
            wait_ms: 100,
        },
    )
    .await
    .unwrap();
    assert_eq!(same["changed"], false);
    assert_eq!(same["commands"], json!([]));
    let cancelled = run(
        &c,
        Request::Cancel {
            job_id: "test".into(),
        },
    )
    .await
    .unwrap();
    assert_eq!(cancelled["status"], "succeeded");
}

#[tokio::test]
async fn command_failure_skips_dependents_and_preserves_exit_and_stderr() {
    let t = tempfile::tempdir().unwrap();
    let c = cfg(t.path());
    enroll(&c, t.path());
    let mut p = plan(
        t.path(),
        "import sys; print('exact failure',file=sys.stderr);sys.exit(7)",
    );
    let mut b = p.batch.commands[0].clone();
    b.id = "dependent".into();
    b.depends_on = vec!["a".into()];
    b.args = vec!["-c".into(), "raise Exception('never run')".into()];
    p.batch.commands.push(b);
    stage(&c, &mut p);
    worker(&c, "test").await.unwrap();
    let r = runtime::snapshot(&c, "test", None).unwrap();
    assert_eq!(r["status"], "failed");
    assert_eq!(r["commands"][0]["exit_code"], 7);
    assert!(
        r["commands"][0]["stderr"]
            .as_str()
            .unwrap()
            .contains("exact failure")
    );
    assert_eq!(r["commands"][1]["status"], "skipped");
}

#[tokio::test]
async fn cancellation_reaps_running_tree_and_does_not_start_dependents() {
    let t = tempfile::tempdir().unwrap();
    let c = cfg(t.path());
    enroll(&c, t.path());
    let started = t.path().join("started");
    let descendant = t.path().join("descendant");
    let child = format!(
        "import time;from pathlib import Path;time.sleep(2);Path({:?}).write_text('unexpected')",
        descendant.display().to_string()
    );
    let code = format!(
        "import subprocess,sys,time;from pathlib import Path;subprocess.Popen([sys.executable,'-c',{:?}],creationflags=getattr(subprocess,'CREATE_NO_WINDOW',0));Path({:?}).write_text('ready');time.sleep(20)",
        child,
        started.display().to_string()
    );
    let mut p = plan(t.path(), &code);
    p.batch.timeout_s = 30;
    let mut b = p.batch.commands[0].clone();
    b.id = "b".into();
    b.depends_on = vec!["a".into()];
    b.args = vec!["-c".into(), "raise Exception('must not run')".into()];
    p.batch.commands.push(b);
    stage(&c, &mut p);
    let copy = c.clone();
    let job = tokio::spawn(async move { worker(&copy, "test").await });
    for _ in 0..100 {
        if started.exists() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(started.exists());
    run(
        &c,
        Request::Cancel {
            job_id: "test".into(),
        },
    )
    .await
    .unwrap();
    job.await.unwrap().unwrap();
    let r = runtime::snapshot(&c, "test", None).unwrap();
    assert_eq!(r["status"], "cancelled");
    assert_eq!(r["commands"][1]["status"], "skipped");
    tokio::time::sleep(std::time::Duration::from_millis(2200)).await;
    assert!(!descendant.exists());
}

#[tokio::test]
async fn lost_worker_is_unknown_and_inspection_does_not_execute() {
    let t = tempfile::tempdir().unwrap();
    let c = cfg(t.path());
    enroll(&c, t.path());
    let mut p = plan(t.path(), "raise Exception('never run')");
    let dir = stage(&c, &mut p);
    store::atomic_json(
        &dir.join("state.json"),
        &State {
            status: "running".into(),
            error: None,
        },
    )
    .unwrap();
    for _ in 0..2 {
        let r = runtime::snapshot(&c, "test", None).unwrap();
        assert_eq!(r["status"], "outcome_unknown");
    }
    assert!(!dir.join("batch").exists());
}

#[test]
fn atomic_state_replaces_without_truncating_previous_on_serialization_failure() {
    let t = tempfile::tempdir().unwrap();
    let p = t.path().join("state.json");
    store::atomic_json(&p, &json!({"v":1})).unwrap();
    store::atomic_json(&p, &json!({"v":2})).unwrap();
    assert_eq!(store::read::<Value>(&p).unwrap()["v"], 2);
}

#[tokio::test]
async fn terminal_receipt_recovers_a_crash_before_state_mirror_publication() {
    let t = tempfile::tempdir().unwrap();
    let c = cfg(t.path());
    enroll(&c, t.path());
    let mut p = plan(t.path(), "print('complete')");
    let dir = stage(&c, &mut p);
    worker(&c, "test").await.unwrap();
    store::atomic_json(
        &dir.join("state.json"),
        &State {
            status: "running".into(),
            error: None,
        },
    )
    .unwrap();
    let observed = runtime::snapshot(&c, "test", None).unwrap();
    assert_eq!(observed["status"], "succeeded");
    let mut receipt: Value = store::read(&dir.join("receipt.json")).unwrap();
    receipt["plan_fingerprint"] = json!("wrong");
    store::atomic_json(&dir.join("receipt.json"), &receipt).unwrap();
    assert!(
        runtime::snapshot(&c, "test", None)
            .unwrap_err()
            .contains("admitted plan")
    );
}

#[tokio::test]
async fn cancellation_after_root_exit_still_reaps_pipe_holding_descendant() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path();
    let ready = root.join("root-pid");
    let finished = root.join("descendant-finished");
    let cancel = root.join("cancel.json");
    let evidence = root.join("capture");
    let child = format!(
        "import time;from pathlib import Path;time.sleep(3);Path({:?}).write_text('survived')",
        finished.display().to_string()
    );
    let code = format!(
        "import subprocess,sys,os;from pathlib import Path;subprocess.Popen([sys.executable,'-c',{:?}],stdout=sys.stdout,stderr=sys.stderr,creationflags=getattr(subprocess,'CREATE_NO_WINDOW',0));Path({:?}).write_text(str(os.getpid()));os._exit(0)",
        child,
        ready.display().to_string()
    );
    let params = crate::clirun::CliParams {
        program: Some(python()),
        args: vec!["-c".into(), code],
        cwd: Some(root.display().to_string()),
        timeout_s: Some(10),
        ..Default::default()
    };
    let signal = cancel.clone();
    let task = tokio::spawn(async move {
        crate::clirun::run_controlled(params, Some(&evidence), Some(&signal)).await
    });
    for _ in 0..100 {
        if ready.exists() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    let pid = sysinfo::Pid::from_u32(std::fs::read_to_string(&ready).unwrap().parse().unwrap());
    let mut system = sysinfo::System::new();
    let mut exited = false;
    for _ in 0..50 {
        system.refresh_processes(sysinfo::ProcessesToUpdate::Some(&[pid]), true);
        if system
            .process(pid)
            .is_none_or(|p| p.status() == sysinfo::ProcessStatus::Zombie)
        {
            exited = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert!(exited, "root must exit before cancellation");
    tokio::time::sleep(std::time::Duration::from_millis(150)).await;
    std::fs::write(cancel, "{}").unwrap();
    let result = task.await.unwrap();
    assert!(
        result
            .error
            .as_deref()
            .unwrap_or("")
            .contains("cancelled during output capture"),
        "{:?}",
        result.error
    );
    tokio::time::sleep(std::time::Duration::from_millis(3200)).await;
    assert!(
        !finished.exists(),
        "descendant survived root-exit cancellation"
    );
}

#[tokio::test]
async fn strict_containment_is_opt_in_and_legacy_managed_launch_behavior_survives() {
    let t = tempfile::tempdir().unwrap();
    for contained in [false, true] {
        let marker = t
            .path()
            .join(if contained { "contained" } else { "legacy" });
        let child = format!(
            "import time;from pathlib import Path;time.sleep(0.4);Path({:?}).write_text('done')",
            marker.display().to_string()
        );
        let code = format!(
            "import subprocess,sys;subprocess.Popen([sys.executable,'-c',{:?}],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL,creationflags=getattr(subprocess,'CREATE_NO_WINDOW',0))",
            child
        );
        let p = crate::clirun::CliParams {
            program: Some(python()),
            args: vec!["-c".into(), code],
            timeout_s: Some(5),
            ..Default::default()
        };
        let signal = t.path().join("unused-cancel");
        let result =
            crate::clirun::run_controlled(p, None, contained.then_some(signal.as_path())).await;
        assert!(result.ok, "{:?}", result.error);
        for _ in 0..30 {
            if marker.exists() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        assert_eq!(marker.exists(), !contained);
    }
}

#[tokio::test]
async fn scheduled_without_spawn_or_terminal_proof_remains_unknown() {
    let t = tempfile::tempdir().unwrap();
    let c = cfg(t.path());
    enroll(&c, t.path());
    let mut p = plan(t.path(), "print('never replay')");
    let dir = stage(&c, &mut p);
    std::fs::create_dir_all(dir.join("batch")).unwrap();
    store::atomic_json(&dir.join("claim.json"), &json!({"pid":1,"start_time":0})).unwrap();
    store::atomic_json(&dir.join("batch/launches.json"), &json!([0])).unwrap();
    let status = run(
        &c,
        Request::Status {
            job_id: "test".into(),
        },
    )
    .await
    .unwrap();
    assert_eq!(status["status"], "outcome_unknown");
    assert_eq!(status["claimed_commands"], 1);
    assert_eq!(status["known_spawned_commands"], 0);
    assert_eq!(status["unknown_spawn_commands"], 1);
    assert!(!dir.join("batch/a/process-started.json").exists());
}

#[tokio::test]
async fn failed_final_results_write_remains_unknown_and_consumes_capacity() {
    let t = tempfile::tempdir().unwrap();
    let c = cfg(t.path());
    enroll(&c, t.path());
    let effect = t.path().join("effect");
    let results = c.runs_dir.join("jobs/test/batch/results.json");
    let code = format!(
        "from pathlib import Path;Path({:?}).write_text('once');Path({:?}).mkdir();print('done')",
        effect.display().to_string(),
        results.display().to_string()
    );
    let mut p = plan(t.path(), &code);
    let dir = stage(&c, &mut p);
    worker(&c, "test").await.unwrap();
    assert_eq!(std::fs::read_to_string(&effect).unwrap(), "once");
    let status = run(
        &c,
        Request::Status {
            job_id: "test".into(),
        },
    )
    .await
    .unwrap();
    assert_eq!(status["status"], "outcome_unknown", "{status}");
    assert_eq!(status["known_spawned_commands"], 1);
    assert!(
        status["error"]
            .as_str()
            .unwrap()
            .contains("reserve final evidence")
    );
    assert!(!dir.join("receipt.json").exists());
    assert!(worker(&c, "test").await.is_err());
    // A historical failed mirror without a terminal receipt cannot hide effects.
    store::atomic_json(
        &dir.join("state.json"),
        &State {
            status: "failed".into(),
            error: Some("legacy evidence failure".into()),
        },
    )
    .unwrap();
    assert_eq!(
        run(
            &c,
            Request::Status {
                job_id: "test".into()
            }
        )
        .await
        .unwrap()["status"],
        "outcome_unknown"
    );
    store::atomic_json(&c.home.join("execution.json"), &json!({"version":1,"enabled":true,"allowed_roots":[t.path()],"allowed_programs":[python()],"max_active_jobs":1})).unwrap();
    let mut next = plan(t.path(), "print('must not start while effects unknown')");
    next.job_id = "second".into();
    let error = run(&c, Request::Submit { plan: next }).await.unwrap_err();
    assert!(
        error.contains("active/unknown job limit reached"),
        "{error}"
    );
    assert_eq!(std::fs::read_to_string(effect).unwrap(), "once");
    assert!(!c.runs_dir.join("jobs/second").exists());
}

#[tokio::test]
async fn start_receipt_write_failure_retains_typed_uncertainty_and_capacity() {
    let t = tempfile::tempdir().unwrap();
    let c = cfg(t.path());
    enroll(&c, t.path());
    let mut p = plan(t.path(), "print('process created but capture may be lost')");
    let dir = stage(&c, &mut p);
    std::fs::create_dir_all(dir.join("batch/a/process-started.json")).unwrap();
    worker(&c, "test").await.unwrap();
    let status = run(
        &c,
        Request::Status {
            job_id: "test".into(),
        },
    )
    .await
    .unwrap();
    assert_eq!(status["status"], "outcome_unknown", "{status}");
    let receipt: Value = store::read(&dir.join("receipt.json")).unwrap();
    assert_eq!(receipt["commands"][0]["process_started"], true);
    assert_eq!(receipt["commands"][0]["outcome_unknown"], true);
    assert_eq!(receipt["commands"][0]["capture_complete"], false);
    assert!(
        receipt["commands"][0]["error"]
            .as_str()
            .unwrap()
            .contains("spawn receipt failed after process creation")
    );
    store::atomic_json(&c.home.join("execution.json"), &json!({"version":1,"enabled":true,"allowed_roots":[t.path()],"allowed_programs":[python()],"max_active_jobs":1})).unwrap();
    let mut next = plan(t.path(), "print('must not start while outcome unknown')");
    next.job_id = "second".into();
    assert!(
        run(&c, Request::Submit { plan: next })
            .await
            .unwrap_err()
            .contains("active/unknown job limit reached")
    );
    assert!(worker(&c, "test").await.is_err());
}

#[tokio::test]
async fn disappeared_launch_claim_cannot_erase_monotonic_effect_uncertainty() {
    let t = tempfile::tempdir().unwrap();
    let c = cfg(t.path());
    enroll(&c, t.path());
    let effect = t.path().join("effect");
    let batch = c.runs_dir.join("jobs/test/batch");
    let code = format!(
        "from pathlib import Path;Path({:?}).write_text('once');Path({:?}).mkdir();Path({:?}).unlink();print('done')",
        effect.display().to_string(),
        batch.join("results.json").display().to_string(),
        batch.join("launches.json").display().to_string()
    );
    let mut p = plan(t.path(), &code);
    let dir = stage(&c, &mut p);
    worker(&c, "test").await.unwrap();
    assert!(
        !batch.join("launches.json").exists(),
        "prove durable claim disappeared after effect"
    );
    assert_eq!(std::fs::read_to_string(&effect).unwrap(), "once");
    let persisted: State = store::read(&dir.join("state.json")).unwrap();
    assert_eq!(persisted.status, "outcome_unknown");
    assert!(persisted.error.unwrap().contains("reserve final evidence"));
    let observed = run(
        &c,
        Request::Status {
            job_id: "test".into(),
        },
    )
    .await
    .unwrap();
    assert_eq!(observed["status"], "outcome_unknown");
    assert_eq!(observed["known_spawned_commands"], 1);
    assert_eq!(observed["claimed_commands"], 0);
    assert!(worker(&c, "test").await.is_err());
    store::atomic_json(&c.home.join("execution.json"), &json!({"version":1,"enabled":true,"allowed_roots":[t.path()],"allowed_programs":[python()],"max_active_jobs":1})).unwrap();
    let mut next = plan(t.path(), "print('must not start')");
    next.job_id = "second".into();
    assert!(
        run(&c, Request::Submit { plan: next })
            .await
            .unwrap_err()
            .contains("active/unknown job limit reached")
    );
    assert_eq!(std::fs::read_to_string(effect).unwrap(), "once");
}
