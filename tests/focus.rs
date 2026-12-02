//! Bounded replay regressions for the focus monitor.
use kritic::focus::{self, Request};
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

fn root() -> tempfile::TempDir {
    let parent = std::env::var_os("KRITIC_TEST_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    fs::create_dir_all(&parent).unwrap();
    tempfile::tempdir_in(parent).unwrap()
}

fn scope(actor: &str) -> Value {
    json!({"project":"project","thread":"thread","actor":actor,"task":"task"})
}

fn row(id: u64, actor: &str, kind: Value) -> String {
    json!({"version":1,"scope":scope(actor),"sequence":id,"id":format!("event-{id}"),"observed":kind}).to_string()
}

fn request(root: &Path) -> Request {
    serde_json::from_value(
        json!({"base_dir":root,"scope":scope("main"),"criterion":"correctness",
        "stream":"observations.jsonl","use_model":true}),
    )
    .unwrap()
}

#[tokio::test]
async fn partial_rows_concurrent_actor_and_duplicate_sequences_are_bounded() {
    let root = root();
    let path = root.path().join("observations.jsonl");
    let row_a = row(
        1,
        "main",
        json!({"kind":"tool_wait","tool":"write_stdin","blocking_ms":30000,"interactive":false}),
    );
    let row_b = row(
        2,
        "main",
        json!({"kind":"tool_wait","tool":"write_stdin","blocking_ms":1000,"interactive":false}),
    );
    fs::write(
        &path,
        format!(
            "{row_a}\n{}\n{row_a}\n{}",
            row(1, "child", json!({"kind":"coverage_gap"})),
            &row_b[..30]
        ),
    )
    .unwrap();
    let mut q = request(root.path());
    let report = focus::execute(q.clone(), None).await.unwrap();
    assert_eq!(
        (
            report.coverage.accepted,
            report.coverage.replayed,
            report.coverage.other_scope
        ),
        (1, 1, 1)
    );
    assert_eq!(report.coverage.completion_waits, 1);
    assert!(report.coverage.partial_line);
    assert_eq!(report.state, "insufficient_evidence");
    assert!(report.recommendation.is_none());
    assert_eq!(
        serde_json::to_value(report.model).unwrap()["status"],
        "quiet"
    );
    fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .unwrap()
        .write_all(format!("{}\n", &row_b[30..]).as_bytes())
        .unwrap();
    q.checkpoint =
        Some(serde_json::from_value(serde_json::to_value(report.checkpoint).unwrap()).unwrap());
    let expected_bytes = row_b.len() + 1;
    let report = focus::execute(q, None).await.unwrap();
    assert_eq!(report.coverage.read_bytes, expected_bytes);
    assert_eq!(report.coverage.accepted, 1);
    assert_eq!(report.coverage.completion_waits, 0);
    assert!(!report.coverage.partial_line);
}

#[tokio::test]
async fn replacement_resumes_with_preserved_sequence_and_records_gap() {
    let root = root();
    let path = root.path().join("observations.jsonl");
    let first = row(
        1,
        "main",
        json!({"kind":"tool_wait","tool":"wait_agent","interactive":false}),
    );
    fs::write(&path, format!("{first}\n")).unwrap();
    let mut q = request(root.path());
    let report = focus::execute(q.clone(), None).await.unwrap();
    q.checkpoint = Some(report.checkpoint);
    let later = row(2, "main", json!({"kind":"coverage_gap"}));
    // Rewrite an already-consumed prefix to exercise byte seals, even when file identity remains.
    fs::write(&path, format!("{later}\n")).unwrap();
    let report = focus::execute(q, None).await.unwrap();
    assert_eq!(report.coverage.accepted, 1);
    assert!(
        report
            .coverage
            .gaps
            .iter()
            .any(|gap| gap.contains("restarting at byte zero"))
    );
}

#[test]
fn deferred_request_accepts_only_exact_schema_query_and_scoped_pins() {
    let root = root();
    let bytes = serde_json::to_vec(&request(root.path())).unwrap();
    fs::write(root.path().join("request.json"), &bytes).unwrap();
    let pin = json!({"base_dir":root.path(),"request_file":{
        "path":"request.json","sha256":kritic::continuity::evidence::digest(&bytes)
    }});
    assert!(
        focus::parse_request(json!({"schema":true}))
            .unwrap()
            .is_none()
    );
    assert!(focus::parse_request(json!({"schema":true,"extra":true})).is_err());
    assert!(focus::parse_request(pin.clone()).unwrap().is_some());
    fs::write(root.path().join("request.json"), b"changed").unwrap();
    assert!(
        focus::parse_request(pin)
            .unwrap_err()
            .contains("Stale evidence hash")
    );
}

#[tokio::test]
async fn fabricated_safe_boundary_and_missing_human_intent_do_not_emit_notice() {
    let root = root();
    let first = row(
        1,
        "main",
        json!({"kind":"safe_boundary","receipt":{
        "path":"missing.json","sha256":"a".repeat(64)}}),
    );
    fs::write(root.path().join("observations.jsonl"), format!("{first}\n")).unwrap();
    let report = focus::execute(request(root.path()), None).await.unwrap();
    assert!(
        report
            .coverage
            .gaps
            .iter()
            .any(|gap| gap.contains("Boundary receipt"))
    );
    assert_eq!(report.delivery, "report_only");
    assert!(report.recommendation.is_none());
}

#[tokio::test]
async fn native_receipts_require_exact_session_actor_and_turn_occurrence() {
    let root = root();
    for (thread, actor, name, child) in [
        ("thread", "root:thread", "Stop", false),
        ("child", "subagent:thread:child", "SubagentStop", true),
    ] {
        let scope = json!({"project":"project","task":"task","thread":thread,"actor":actor});
        let mut request = request(root.path());
        request.scope = serde_json::from_value(scope.clone()).unwrap();
        let mut prompt = json!({"hook_event_name":"UserPromptSubmit","session_id":"thread",
            "turn_id":"native-turn","cwd":root.path(),"prompt":"Exact human text","focus_scope":scope});
        if child {
            prompt["agent_id"] = json!("child");
            prompt["agent_type"] = json!("worker");
        }
        let mut stop = prompt.clone();
        stop["hook_event_name"] = json!(name);
        stop["stop_hook_active"] = json!(false);
        stop.as_object_mut().unwrap().remove("prompt");

        for (kind, id, event, wanted_gap, rejected) in [
            (
                "human_turn",
                "human:native-turn",
                prompt.clone(),
                "Human turn receipt",
                false,
            ),
            (
                "safe_boundary",
                "boundary:native-turn",
                stop.clone(),
                "Boundary receipt",
                false,
            ),
            (
                "human_turn",
                "human:other-turn",
                prompt.clone(),
                "Human turn receipt",
                true,
            ),
            (
                "safe_boundary",
                "boundary:other-turn",
                stop.clone(),
                "Boundary receipt",
                true,
            ),
            (
                "human_turn",
                "human:native-turn",
                {
                    let mut event = prompt.clone();
                    event["session_id"] = json!("another-session");
                    event
                },
                "Human turn receipt",
                true,
            ),
            (
                "safe_boundary",
                "boundary:native-turn",
                {
                    let mut event = stop.clone();
                    event["thread_id"] = json!(thread);
                    event
                },
                "Boundary receipt",
                true,
            ),
        ] {
            let bytes = serde_json::to_vec(&event).unwrap();
            let hash = kritic::continuity::evidence::digest(&bytes);
            let path = format!("{hash}.json");
            fs::write(root.path().join(&path), bytes).unwrap();
            let row = json!({"version":1,"scope":scope,"sequence":1,"id":id,
                "observed":{"kind":kind,"receipt":{"path":path,"sha256":hash}}});
            fs::write(root.path().join("observations.jsonl"), format!("{row}\n")).unwrap();
            let report = focus::execute(request.clone(), None).await.unwrap();
            assert_eq!(
                report
                    .coverage
                    .gaps
                    .iter()
                    .any(|gap| gap.contains(wanted_gap)),
                rejected,
                "{thread}: {event}",
            );
        }
    }
}
