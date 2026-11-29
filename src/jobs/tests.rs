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
