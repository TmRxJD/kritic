use super::*;
use std::io::{BufRead, BufReader, Seek, SeekFrom, Write};

#[test]
fn completion_waits_are_distinct_from_short_polls_and_repeated_work() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("waits.jsonl");
    let rows = vec![
        meta(dir.path(), "wait-session"),
        json!({"type":"response_item","timestamp":time(1),"payload":{"type":"function_call","call_id":"w1","name":"wait_agent","arguments":"{\"timeout_ms\":60000}"}}),
        json!({"type":"response_item","timestamp":time(1),"payload":{"type":"function_call","call_id":"w2","name":"wait_agent","arguments":"{\"timeout_ms\":60000}"}}),
        json!({"type":"response_item","timestamp":time(1),"payload":{"type":"function_call","call_id":"p1","name":"write_stdin","arguments":"{\"session_id\":1,\"chars\":\"\",\"yield_time_ms\":1000}"}}),
        json!({"type":"response_item","timestamp":time(1),"payload":{"type":"function_call","call_id":"b1","name":"write_stdin","arguments":"{\"session_id\":1,\"chars\":\"\",\"yield_time_ms\":60000}"}}),
    ];
    write(dir.path(), "waits.jsonl", &rows);
    let report = collect_at(&request(dir.path(), &[path]), now()).unwrap();
    assert_eq!(report["totals"]["completion_waits"], 3);
    assert_eq!(report["totals"]["polls"], 1);
    assert_eq!(report["totals"]["repeated_inputs"], 1);
    assert_eq!(report["totals"]["repeated_completion_waits"], 1);
    assert_eq!(report["totals"]["repeated_work_candidates"], 0);
}

fn now() -> DateTime<Utc> {
    "2026-11-28T20:00:00Z".parse().unwrap()
}
fn time(minutes: i64) -> String {
    (now() - Duration::minutes(minutes)).to_rfc3339()
}
fn write(root: &Path, name: &str, rows: &[Value]) -> PathBuf {
    let path = root.join(name);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    let mut file = File::create(&path).unwrap();
    for row in rows {
        writeln!(file, "{row}").unwrap();
    }
    path
}
fn request(root: &Path, paths: &[PathBuf]) -> Request {
    Request {
        base_dir: root.to_string_lossy().into_owned(),
        transcripts: paths
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect(),
        ..Request::default()
    }
}
fn meta(root: &Path, id: &str) -> Value {
    json!({"type":"session_meta","timestamp":time(100),"payload":{"id":id,"cwd":root}})
}
fn codex(id: Option<&str>, minutes: i64, usage: Value) -> Value {
    json!({"type":"token_usage_record","timestamp":time(minutes),"payload":{"thread_id":"thread","response_id":id,"usage":usage,
        "turn_token_usage":{"input_tokens":9999999},"thread_token_usage":{"input_tokens":99999999}}})
}
fn claude(id: &str, minutes: i64, usage: Value) -> Value {
    json!({"type":"assistant","timestamp":time(minutes),"sessionId":"claude-session","message":{"id":id,"model":"claude-test","usage":usage,"content":[]}})
}

#[test]
fn codex_response_identity_dedupes_native_and_ignores_overlapping_cumulative_usage() {
    let root = tempfile::tempdir().unwrap();
    let usage = json!({"input_tokens":100,"cached_input_tokens":40,"cache_write_input_tokens":10,"output_tokens":20,"reasoning_output_tokens":5});
    let response = codex(Some("response"), 1, usage.clone());
    let path = write(
        root.path(),
        "codex.jsonl",
        &[
            meta(root.path(), "thread"),
            json!({"type":"turn_context","timestamp":time(20),"payload":{"model":"gpt-test"}}),
            response.clone(),
            response,
            json!({"type":"event_msg","timestamp":time(1),"payload":{"type":"token_count","info":{"last_token_usage":usage,"total_token_usage":{"input_tokens":9999999}}}}),
        ],
    );
    let report = collect_at(&request(root.path(), &[path]), now()).unwrap();
    assert_eq!(report["totals"]["calls"], 1);
    assert_eq!(report["totals"]["input_tokens"], 100);
    assert_eq!(report["totals"]["uncached_input_tokens"], 60);
    assert_eq!(report["totals"]["cache_write_tokens"], 10);
    assert_eq!(report["totals"]["output_tokens"], 20);
    assert_eq!(report["totals"]["reasoning_output_tokens"], 5);
    assert_eq!(report["sessions"][0]["model"], "gpt-test");
}

#[test]
fn missing_response_identity_preserves_distinct_equal_usage_occurrences() {
    let root = tempfile::tempdir().unwrap();
    let event = codex(None, 1, json!({"input_tokens":30,"output_tokens":4}));
    let path = write(
        root.path(),
        "missing.jsonl",
        &[meta(root.path(), "thread"), event.clone(), event],
    );
    let report = collect_at(&request(root.path(), &[path]), now()).unwrap();
    assert_eq!(report["totals"]["calls"], 2);
    assert_eq!(report["totals"]["input_tokens"], 60);
}

#[test]
fn missing_or_inconsistent_counters_are_not_zero_usage() {
    let root = tempfile::tempdir().unwrap();
    let path = write(
        root.path(),
        "invalid.jsonl",
        &[
            meta(root.path(), "thread"),
            codex(Some("missing"), 1, json!({"output_tokens":5})),
            codex(Some("null-usage"), 1, Value::Null),
            codex(
                Some("bad_cache"),
                1,
                json!({"input_tokens":10,"cached_input_tokens":20,"output_tokens":5}),
            ),
        ],
    );
    let report = collect_at(&request(root.path(), &[path]), now()).unwrap();
    assert_eq!(report["totals"]["calls"], 0);
    assert!(
        report["coverage"]["gaps"]
            .as_array()
            .unwrap()
            .iter()
            .any(|gap| gap.as_str().unwrap_or("").contains("not counted as zero"))
    );
}

#[test]
fn claude_stream_updates_merge_usage_but_count_distinct_tool_blocks() {
    let root = tempfile::tempdir().unwrap();
    let mut initial = claude(
        "message",
        2,
        json!({"input_tokens":10,"cache_read_input_tokens":20,"cache_creation_input_tokens":5,"output_tokens":2}),
    );
    initial["cwd"] = json!(root.path());
    initial["isSidechain"] = json!(true);
    initial["agentId"] = json!("worker");
    initial["message"]["content"] =
        json!([{"type":"tool_use","id":"call-a","name":"read_file","input":{"path":"a.rs"}}]);
    let mut update = initial.clone();
    update["timestamp"] = json!(time(1));
    update["message"]["usage"]["output_tokens"] = json!(12);
    update["message"]["usage"]["output_tokens_details"] = json!({"thinking_tokens":4});
    update["message"]["content"] = json!([{"type":"tool_use","id":"call-a","name":"read_file","input":{"path":"a.rs"}},
        {"type":"tool_use","id":"call-b","name":"read_file","input":{"path":"a.rs"}}]);
    let output = json!({"type":"user","timestamp":time(1),"sessionId":"claude-session","agentId":"worker","message":{"content":[{"type":"tool_result","tool_use_id":"call-a","content":"secret-tool-result"}]}});
    let path = write(
        root.path(),
        "claude.jsonl",
        &[initial, update.clone(), update, output],
    );
    let report = collect_at(&request(root.path(), &[path]), now()).unwrap();
    assert_eq!(report["totals"]["calls"], 1);
    assert_eq!(report["totals"]["input_tokens"], 35);
    assert_eq!(report["totals"]["uncached_input_tokens"], 15);
    assert_eq!(report["totals"]["output_tokens"], 12);
    assert_eq!(report["totals"]["reasoning_output_tokens"], 4);
    assert_eq!(report["totals"]["tool_calls"], 2);
    assert_eq!(report["totals"]["repeated_inputs"], 1);
    assert_eq!(report["totals"]["tool_output_chars"], 18);
    assert_eq!(report["sessions"][0]["agent"], "worker");
    assert!(!report.to_string().contains("secret-tool-result"));
}

#[test]
fn actual_timestamps_filter_window_and_streaming_deltas_do_not_recharge_baseline() {
    let root = tempfile::tempdir().unwrap();
    let mut old = claude(
        "spanning",
        60,
        json!({"input_tokens":10,"cache_read_input_tokens":20,"output_tokens":2}),
    );
    old["cwd"] = json!(root.path());
    let updated = claude(
        "spanning",
        1,
        json!({"input_tokens":10,"cache_read_input_tokens":20,"output_tokens":8,"output_tokens_details":{"thinking_tokens":3}}),
    );
    let outside = claude("old", 51, json!({"input_tokens":1000,"output_tokens":10}));
    let future = claude(
        "future",
        -1,
        json!({"input_tokens":2000,"output_tokens":10}),
    );
    let path = write(
        root.path(),
        "window.jsonl",
        &[old, updated, outside, future],
    );
    let report = collect_at(&request(root.path(), &[path]), now()).unwrap();
    assert_eq!(report["totals"]["calls"], 1);
    assert_eq!(report["totals"]["input_tokens"], 0);
    assert_eq!(report["totals"]["output_tokens"], 6);
    assert_eq!(report["totals"]["reasoning_output_tokens"], 3);
    assert_eq!(report["totals"]["context_peak"], 30);
    assert_eq!(report["last_activity"], time(1));
}

#[test]
fn copied_claude_messages_dedupe_across_transcript_agents_but_missing_ids_do_not() {
    let root = tempfile::tempdir().unwrap();
    let mut row = claude(
        "provider-message",
        1,
        json!({"input_tokens":12,"output_tokens":3}),
    );
    row["cwd"] = json!(root.path());
    let mut copy = row.clone();
    copy["agentId"] = json!("another-agent");
    copy["sessionId"] = json!("copied-session");
    let first = write(root.path(), "first.jsonl", &[row.clone()]);
    let second = write(root.path(), "copy.jsonl", &[copy]);
    let report = collect_at(&request(root.path(), &[first, second]), now()).unwrap();
    assert_eq!(report["totals"]["calls"], 1);
    row["message"]["id"] = Value::Null;
    let missing = write(root.path(), "missing-claude.jsonl", &[row.clone(), row]);
    let report = collect_at(&request(root.path(), &[missing]), now()).unwrap();
    assert_eq!(report["totals"]["calls"], 2);
    assert_eq!(report["totals"]["input_tokens"], 24);
}

#[test]
fn valid_final_json_without_newline_is_counted_and_counters_saturate() {
    let root = tempfile::tempdir().unwrap();
    let path = write(root.path(), "final.jsonl", &[meta(root.path(), "thread")]);
    let mut f = std::fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .unwrap();
    write!(
        f,
        "{}",
        codex(
            Some("final"),
            1,
            json!({"input_tokens":30,"output_tokens":5})
        )
    )
    .unwrap();
    drop(f);
    let report = collect_at(&request(root.path(), &[path]), now()).unwrap();
    assert_eq!(report["totals"]["input_tokens"], 30);
    let mut metrics = Metrics {
        input_tokens: u64::MAX,
        ..Metrics::default()
    };
    metrics.add(&Metrics {
        input_tokens: 1,
        ..Metrics::default()
    });
    assert_eq!(metrics.input_tokens, u64::MAX);
}

#[test]
fn project_scope_is_exact_and_children_inherit_the_actual_parent() {
    let root = tempfile::tempdir().unwrap();
    let project = root.path().join("project");
    std::fs::create_dir(&project).unwrap();
    let other = root.path().join("project-unrelated");
    std::fs::create_dir(&other).unwrap();
    let parent = write(root.path(), "parent.jsonl", &[meta(&project, "parent")]);
    let child = write(
        root.path(),
        "child.jsonl",
        &[
            json!({"type":"session_meta","timestamp":time(100),"payload":{"id":"thread","source":{"subagent":{"thread_spawn":{"parent_thread_id":"parent"}}}}}),
            codex(
                Some("child-response"),
                1,
                json!({"input_tokens":20,"output_tokens":0}),
            ),
        ],
    );
    let excluded = write(
        root.path(),
        "other.jsonl",
        &[meta(&other, "unrelated"), {
            let mut row = codex(
                Some("other-response"),
                1,
                json!({"input_tokens":9000,"output_tokens":0}),
            );
            row["payload"]["thread_id"] = json!("unrelated");
            row
        }],
    );
    let mut r = request(&project, &[parent, child, excluded]);
    r.session_ids = vec!["parent".into()];
    let report = collect_at(&r, now()).unwrap();
    assert_eq!(report["totals"]["input_tokens"], 20);
    assert_eq!(report["sessions"][0]["agent"], "subagent");
}

#[test]
fn registered_git_worktree_matches_without_path_name_guessing() {
    let root = tempfile::tempdir().unwrap();
    let main = root.path().join("main");
    let tree = root.path().join("other-location");
    std::fs::create_dir_all(main.join(".git/worktrees/worker")).unwrap();
    std::fs::create_dir(&tree).unwrap();
    std::fs::write(
        main.join(".git/worktrees/worker/gitdir"),
        tree.join(".git").to_string_lossy().as_bytes(),
    )
    .unwrap();
    std::fs::write(
        tree.join(".git"),
        format!("gitdir: {}", main.join(".git/worktrees/worker").display()),
    )
    .unwrap();
    std::fs::write(main.join(".git/worktrees/worker/commondir"), "../..").unwrap();
    let path = write(
        root.path(),
        "tree.jsonl",
        &[
            meta(&tree, "thread"),
            codex(
                Some("worktree"),
                1,
                json!({"input_tokens":42,"output_tokens":0}),
            ),
        ],
    );
    let report = collect_at(&request(&main, &[path]), now()).unwrap();
    assert_eq!(report["totals"]["input_tokens"], 42);
}

#[test]
fn wrappers_outputs_and_evidence_offsets_are_counted_without_returning_content() {
    let root = tempfile::tempdir().unwrap();
    let source =
        "await Promise.allSettled([tools.read_file({path:'a'}),tools.read_file({path:'b'})]);";
    let path = write(
        root.path(),
        "tools.jsonl",
        &[
            meta(root.path(), "thread"),
            json!({"type":"response_item","timestamp":time(2),"payload":{"type":"custom_tool_call","call_id":"exec-a","name":"functions.exec","input":source}}),
            json!({"type":"response_item","timestamp":time(1),"payload":{"type":"custom_tool_call_output","call_id":"exec-a","output":"x".repeat(21000)}}),
        ],
    );
    let report = collect_at(&request(root.path(), std::slice::from_ref(&path)), now()).unwrap();
    assert_eq!(report["totals"]["wrappers"], 1);
    assert_eq!(report["totals"]["single_wrappers"], 0);
    assert_eq!(report["totals"]["promise_batches"], 1);
    assert_eq!(report["totals"]["large_outputs"], 1);
    assert_eq!(report["totals"]["tool_output_chars"], 21000);
    let offset = report["sessions"][0]["evidence"][0]["offset"]
        .as_u64()
        .unwrap();
    let mut file = File::open(path).unwrap();
    file.seek(SeekFrom::Start(offset)).unwrap();
    let mut line = String::new();
    BufReader::new(file).read_line(&mut line).unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&line).unwrap()["payload"]["call_id"],
        "exec-a"
    );
    assert!(!report.to_string().contains(source));
}

#[test]
fn byte_file_and_partial_line_limits_remain_explicit() {
    let root = tempfile::tempdir().unwrap();
    let path = write(
        root.path(),
        "large.jsonl",
        &[
            meta(root.path(), "thread"),
            json!({"ignored":"x".repeat(10_000)}),
            codex(
                Some("recent"),
                1,
                json!({"input_tokens":3,"output_tokens":0}),
            ),
        ],
    );
    let mut r = request(root.path(), std::slice::from_ref(&path));
    r.max_bytes = 1024;
    let report = collect_at(&r, now()).unwrap();
    assert!(report["coverage"]["bytes"].as_u64().unwrap() <= 1024);
    assert_eq!(report["coverage"]["partial"], true);
    assert_eq!(report["totals"]["input_tokens"], 3);
    let second = write(
        root.path(),
        "second.jsonl",
        &[
            meta(root.path(), "thread"),
            codex(
                Some("second"),
                1,
                json!({"input_tokens":500,"output_tokens":0}),
            ),
        ],
    );
    r.transcripts.push(second.to_string_lossy().into_owned());
    r.max_files = 1;
    let report = collect_at(&r, now()).unwrap();
    assert_eq!(report["coverage"]["files"], 1);
    assert!(
        report["coverage"]["gaps"]
            .to_string()
            .contains("file budget")
    );
    let mut f = std::fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .unwrap();
    write!(f, "{{\"type\":").unwrap();
    r.max_bytes = 100_000;
    let report = collect_at(&r, now()).unwrap();
    assert!(
        report["coverage"]["gaps"]
            .to_string()
            .contains("Partial final")
    );
}

#[test]
fn unsupported_hermes_coverage_is_unknown_and_zero_budgets_are_rejected() {
    let root = tempfile::tempdir().unwrap();
    let path = write(root.path(), "empty.jsonl", &[]);
    let mut r = request(root.path(), &[path]);
    let report = collect_at(&r, now()).unwrap();
    assert!(
        report["coverage"]["gaps"]
            .to_string()
            .contains("Hermes project usage coverage is unknown")
    );
    r.max_bytes = 0;
    assert!(collect_at(&r, now()).is_err());
}

fn modified(path: &Path, minutes: i64) {
    let file = std::fs::OpenOptions::new().write(true).open(path).unwrap();
    file.set_times(
        std::fs::FileTimes::new().set_modified(std::time::SystemTime::from(
            now() - Duration::minutes(minutes),
        )),
    )
    .unwrap();
}

fn native_rows(project: &Path, id: &str, input: u64) -> Vec<Value> {
    let mut response = codex(Some(id), 1, json!({"input_tokens":input,"output_tokens":0}));
    response["payload"]["thread_id"] = json!(id);
    vec![meta(project, id), response]
}

#[test]
fn automatic_discovery_skips_inactive_bodies_but_keeps_active_old_created_sessions() {
    let root = tempfile::tempdir().unwrap();
    let project = root.path().join("project");
    std::fs::create_dir(&project).unwrap();
    let logs = root.path().join("logs");
    let archived = write(
        &logs,
        "old.jsonl",
        &[
            meta(&project, "old"),
            json!({"archive":"x".repeat(1_000_000)}),
        ],
    );
    modified(&archived, 100);
    // Directory/session creation time is irrelevant; the append's last-write time is current.
    let active = write(
        &logs,
        "2020/01/01/old-created-session.jsonl",
        &native_rows(&project, "active", 11),
    );
    modified(&active, 1);
    let r = request(&project, &[]);
    let report = collect_from_roots(&r, now(), Some(&[logs])).unwrap();
    assert_eq!(report["totals"]["input_tokens"], 11);
    assert_eq!(report["coverage"]["files"], 1);
    assert_eq!(
        report["coverage"]["discovery"]["inactive_bodies_skipped"],
        1
    );
    assert!(report["coverage"]["bytes"].as_u64().unwrap() < 10_000);
    assert!(
        report["coverage"]["gaps"]
            .to_string()
            .contains("append-only logs")
    );
}

#[test]
fn verified_project_metadata_gets_body_budget_before_newer_unrelated_logs() {
    let root = tempfile::tempdir().unwrap();
    let project = root.path().join("project");
    let unrelated = root.path().join("unrelated");
    std::fs::create_dir(&project).unwrap();
    std::fs::create_dir(&unrelated).unwrap();
    let logs = root.path().join("logs");
    for i in 0..5 {
        let p = write(
            &logs,
            &format!("other-{i}.jsonl"),
            &native_rows(&unrelated, &format!("other-{i}"), 1000),
        );
        modified(&p, 1);
    }
    let target = write(&logs, "target.jsonl", &native_rows(&project, "target", 7));
    modified(&target, 20);
    let mut r = request(&project, &[]);
    r.max_files = 1;
    let report = collect_from_roots(&r, now(), Some(&[logs])).unwrap();
    assert_eq!(report["totals"]["input_tokens"], 7);
    assert_eq!(
        report["coverage"]["discovery"]["prioritized_project_files"],
        1
    );
    assert!(
        report["coverage"]["gaps"]
            .to_string()
            .contains("file budget")
    );
}

#[test]
fn active_unknown_and_mixed_scope_logs_are_retained_instead_of_name_filtered() {
    let root = tempfile::tempdir().unwrap();
    let project = root.path().join("project");
    let other = root.path().join("other");
    std::fs::create_dir(&project).unwrap();
    std::fs::create_dir(&other).unwrap();
    let logs = root.path().join("directory-that-does-not-name-the-project");
    let mut rows = vec![json!({"padding":"x".repeat(40_000)})];
    rows.extend(native_rows(&project, "hidden-project", 13));
    rows.push(json!({"padding":"y".repeat(40_000)}));
    let unknown = write(&logs, "unknown.jsonl", &rows);
    modified(&unknown, 2);
    let outside = write(
        &logs,
        "newer-other.jsonl",
        &native_rows(&other, "outside", 999),
    );
    modified(&outside, 1);
    let mut r = request(&project, &[]);
    r.max_files = 1;
    let report = collect_from_roots(&r, now(), Some(std::slice::from_ref(&logs))).unwrap();
    assert_eq!(report["totals"]["input_tokens"], 13);
    assert!(
        report["coverage"]["discovery"]["mixed_or_unknown_files"]
            .as_u64()
            .unwrap()
            >= 1
    );
    r.max_files = 4;
    let mut mixed = native_rows(&other, "mixed", 1000);
    mixed.push(json!({"type":"turn_context","timestamp":time(2),"payload":{"cwd":project}}));
    let mut response = codex(
        Some("moved"),
        1,
        json!({"input_tokens":9,"output_tokens":0}),
    );
    response["payload"]["thread_id"] = json!("mixed");
    mixed.push(response);
    let p = write(&logs, "mixed.jsonl", &mixed);
    modified(&p, 1);
    let report = collect_from_roots(&r, now(), Some(&[logs])).unwrap();
    assert_eq!(report["totals"]["input_tokens"], 22);
}

#[test]
fn inactive_parent_metadata_preserves_child_scope_without_charging_parent_probe_rows() {
    let root = tempfile::tempdir().unwrap();
    let project = root.path().join("project");
    std::fs::create_dir(&project).unwrap();
    let logs = root.path().join("logs");
    let mut parent_rows = native_rows(&project, "parent", 500);
    parent_rows.push(json!({"archive":"x".repeat(1_000_000)}));
    let parent = write(&logs, "parent.jsonl", &parent_rows);
    modified(&parent, 100);
    let mut response = codex(
        Some("child-response"),
        1,
        json!({"input_tokens":20,"output_tokens":0}),
    );
    response["payload"]["thread_id"] = json!("child");
    let child = write(
        &logs,
        "child.jsonl",
        &[
            json!({"type":"session_meta","timestamp":time(100),"payload":{"id":"child","source":{"subagent":{"thread_spawn":{"parent_thread_id":"parent"}}}}}),
            response,
        ],
    );
    modified(&child, 1);
    let mut r = request(&project, &[]);
    r.session_ids = vec!["parent".into()];
    let report = collect_from_roots(&r, now(), Some(&[logs])).unwrap();
    assert_eq!(report["totals"]["input_tokens"], 20);
    assert_eq!(report["coverage"]["files"], 1);
    assert_eq!(report["coverage"]["discovery"]["metadata_files"], 2);
    assert!(report["coverage"]["bytes"].as_u64().unwrap() < 40_000);
}

#[test]
fn explicit_transcripts_ignore_last_write_filter_and_metadata_budgets_remain_bounded() {
    let root = tempfile::tempdir().unwrap();
    let logs = root.path().join("logs");
    let old = write(&logs, "old.jsonl", &native_rows(root.path(), "old", 3));
    modified(&old, 100);
    let explicit = collect_at(&request(root.path(), &[old]), now()).unwrap();
    assert_eq!(explicit["totals"]["input_tokens"], 3);
    assert!(explicit["coverage"].get("discovery").is_none());
    for i in 0..3 {
        let p = write(
            &logs,
            &format!("recent-{i}.jsonl"),
            &native_rows(root.path(), &format!("id-{i}"), 5),
        );
        modified(&p, 1);
    }
    let mut r = request(root.path(), &[]);
    r.max_bytes = 512;
    let report = collect_from_roots(&r, now(), Some(&[logs])).unwrap();
    assert!(report["coverage"]["bytes"].as_u64().unwrap() <= 512);
    assert!(
        report["coverage"]["gaps"]
            .to_string()
            .contains("Metadata probe budget")
    );
}

#[test]
fn configurable_native_roots_do_not_require_environment_mutation() {
    let home = Path::new("home");
    assert_eq!(
        configured_roots(home, None, None),
        vec![home.join(".codex/sessions"), home.join(".claude/projects")]
    );
    assert_eq!(
        configured_roots(
            home,
            Some(PathBuf::from("custom-codex")),
            Some(PathBuf::from("custom-claude"))
        ),
        vec![
            PathBuf::from("custom-codex/sessions"),
            PathBuf::from("custom-claude/projects")
        ]
    );
}

#[test]
fn native_null_usage_alone_is_reported_as_missing_coverage() {
    let root = tempfile::tempdir().unwrap();
    let path = write(
        root.path(),
        "null-only.jsonl",
        &[
            meta(root.path(), "thread"),
            codex(Some("null"), 1, Value::Null),
        ],
    );
    let report = collect_at(&request(root.path(), &[path]), now()).unwrap();
    assert_eq!(report["totals"]["calls"], 0);
    assert!(
        report["coverage"]["gaps"]
            .to_string()
            .contains("Invalid or missing Codex")
    );
}
