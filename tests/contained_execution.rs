//! Real CLI control requests, detached workers and captured evidence; no models.
use serde_json::{Value, json};
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

fn invoke(root: &Path, tool: &str, request: &Value) -> Result<Value, String> {
    let mut c = Command::new(env!("CARGO_BIN_EXE_kritic"));
    c.arg(tool)
        .env("KRITIC_HOME", root.join("home"))
        .env("KRITIC_RUNS_DIR", root.join("runs"))
        .env("KRITIC_BACKEND", "off")
        .env("TOKIO_WORKER_THREADS", "7")
        .env_remove("KRITIC_CONFIG")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000);
    }
    let mut child = c.spawn().map_err(|e| e.to_string())?;
    child
        .stdin
        .take()
        .ok_or("missing stdin")?
        .write_all(request.to_string().as_bytes())
        .map_err(|e| e.to_string())?;
    let output = child.wait_with_output().map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into());
    }
    serde_json::from_slice(&output.stdout).map_err(|e| e.to_string())
}

#[test]
fn detached_job_runs_six_steps_once_across_cli_exit_and_keeps_full_results() {
    let root = tempfile::tempdir().unwrap();
    let home = root.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    let python = kritic::clirun::resolve(if cfg!(windows) { "python" } else { "python3" }).unwrap();
    std::fs::write(home.join("execution.json"),json!({"version":1,"enabled":true,"allowed_roots":[root.path()],"allowed_programs":[python],"max_active_jobs":2}).to_string()).unwrap();
    let marker = root.path().join("executions.txt");
    let commands:Vec<Value>=(0..6).map(|n|{
        let code=format!("import os;assert os.environ.get('TOKIO_WORKER_THREADS')=='7';from pathlib import Path;p=Path({:?});p.open('a').write('{}\\n');print('step-{}');print('x'*1000)",marker.display().to_string(),n,n);
        json!({"id":format!("step{n}"),"program":python,"args":["-c",code],"cwd":root.path(),"depends_on":if n==0{vec![]}else{vec![format!("step{}",n-1)]},"output":{"contains":"step-"}})
    }).collect();
    let plan = json!({"job_id":"six-steps","goal":"Run the six authorized fixture steps once","authorization":"Isolated integration fixture only","input_revision":"fixture-v1","completion_criteria":["Six ordered marker lines and matching step output"],"batch":{"commands":commands,"timeout_s":20,"max_output_chars":4000}});
    // The submit CLI exits, so the worker must survive its caller's process lifetime.
    let first = invoke(root.path(), "job", &json!({"action":"submit","plan":plan})).unwrap();
    let mut result = first.clone();
    let mut waits = 0;
    for _ in 0..20 {
        if result["terminal"] == true {
            break;
        }
        result = invoke(
            root.path(),
            "job",
            &json!({"action":"wait","job_id":"six-steps","after":result["cursor"],"wait_ms":30000}),
        )
        .unwrap();
        waits += 1;
    }
    assert_eq!(result["status"], "succeeded", "{result}");
    assert!(
        waits <= 1,
        "routine checkpoints must stay inside one completion wait: {waits}"
    );
    assert_eq!(result["goal_verified"], false);
    assert_eq!(
        std::fs::read_to_string(&marker)
            .unwrap()
            .lines()
            .collect::<Vec<_>>(),
        vec!["0", "1", "2", "3", "4", "5"]
    );
    let again = invoke(root.path(), "job", &json!({"action":"submit","plan":plan})).unwrap();
    assert_eq!(again["status"], "succeeded");
    assert_eq!(std::fs::read_to_string(marker).unwrap().lines().count(), 6);
    for n in 0..6 {
        assert_eq!(
            result["commands"][n]["stdout"]
                .as_str()
                .unwrap()
                .lines()
                .collect::<Vec<_>>(),
            vec![format!("step-{n}")]
        );
        let dir = Path::new(result["evidence_dir"].as_str().unwrap());
        assert!(
            std::fs::read_to_string(dir.join(format!("batch/step{n}/stdout.txt")))
                .unwrap()
                .len()
                > 1000
        );
    }
    let mut different = plan;
    different["goal"] = json!("Different work");
    assert!(
        invoke(
            root.path(),
            "job",
            &json!({"action":"submit","plan":different})
        )
        .unwrap_err()
        .contains("different plan")
    );
    // Record actual control requests; do not equate them with model tokens.
    let proof = json!({"internal_commands":6,"submit_requests":1,"wait_requests":waits,"commands_replayed":0,"outcomes_matched":true,"model_token_savings":null});
    std::fs::write(root.path().join("boundary-proof.json"), proof.to_string()).unwrap();
}

#[test]
fn mailbox_cli_coalesces_progress_and_retains_a_failed_result() {
    let t = tempfile::tempdir().unwrap();
    for n in 0..3 {
        invoke(t.path(),"mailbox",&json!({"action":"post","room":"fixture","recipient":"parent","sender":"child","task_id":"one","message_id":format!("update{n}"),"message":json!({"kind":"update","summary":format!("Progress {n}")}).to_string()})).unwrap();
    }
    let result = json!({"kind":"result","summary":"Validation failed","changes":[],"checks":[{"name":"fixture","status":"fail","detail":"exit7: exact failure"}],"evidence":["checks.log"]});
    invoke(t.path(),"mailbox",&json!({"action":"post","room":"fixture","recipient":"parent","sender":"child","task_id":"one","message_id":"final","message":result.to_string()})).unwrap();
    let read = invoke(
        t.path(),
        "mailbox",
        &json!({"action":"read","room":"fixture","recipient":"parent"}),
    )
    .unwrap();
    assert_eq!(read["events"].as_array().unwrap().len(), 1);
    assert_eq!(read["events"][0]["message"], result);
    let journal: Value =
        serde_json::from_slice(&std::fs::read(read["journal_path"].as_str().unwrap()).unwrap())
            .unwrap();
    assert_eq!(journal["events"].as_array().unwrap().len(), 4);
}
