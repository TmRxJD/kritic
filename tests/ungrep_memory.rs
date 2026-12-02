//! Retained actual-source and restart fixtures; no model, no remembered-effect executor.
mod support;
use kritic::ungrep::{memory, memory_context};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};
fn hash(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
fn invoke(root: &Path, args: &[&str]) -> std::process::Output {
    kritic::proc::hidden_command(env!("CARGO_BIN_EXE_kritic"))
        .args(args)
        .env("KRITIC_HOME", root.join("home"))
        .env("KRITIC_RUNS_DIR", root.join("runs"))
        .env("KRITIC_BACKEND", "off")
        .env("KRITIC_TELEMETRY_ENABLED", "false")
        .env("KRITIC_CAP_FOCUS", "true")
        .output()
        .unwrap()
}
struct Fixture {
    root: PathBuf,
    repo: PathBuf,
    compartment: String,
    snapshot: String,
}
impl Fixture {
    fn new() -> Self {
        let parent = std::env::var_os("KRITIC_TEST_ROOT")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir)
            .join("memory-cli");
        fs::create_dir_all(&parent).unwrap();
        let root = tempfile::Builder::new()
            .prefix("case-")
            .tempdir_in(parent)
            .unwrap()
            .keep();
        let repo = root.join("repo");
        fs::create_dir_all(repo.join("src")).unwrap();
        fs::create_dir_all(repo.join(".kritic")).unwrap();
        support::companion_home(&root.join("home"));
        let mut inventory = BTreeMap::new();
        for (p, s) in [
            (
                "src/lib.rs",
                "mod a;mod b;pub fn start(){crate::a::run();}\n",
            ),
            ("src/a.rs", "pub fn run(){crate::b::work();}\n"),
            ("src/b.rs", "pub fn work(){}\n"),
        ] {
            fs::write(repo.join(p), s).unwrap();
            inventory.insert(p.into(), hash(s.as_bytes()));
        }
        fs::write(
            repo.join(".kritic/ungrep.toml"),
            "version=1\ncorpus=[\"src\"]\n",
        )
        .unwrap();
        support::research_plan(
            &repo,
            &root.join("home"),
            inventory,
            ".kritic/research.json",
        );
        let output = invoke(
            &root,
            &["ungrep", "--base-dir", &repo.to_string_lossy(), "--full"],
        );
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        fs::write(root.join("analysis.json"), &output.stdout).unwrap();
        let compartment = report["compartments"][0]["id"].as_str().unwrap().to_owned();
        let snapshot = report["snapshot"].as_str().unwrap().to_owned();
        fs::write(
            repo.join("envelope.txt"),
            "Original request: inspect failed command and remember what happened.",
        )
        .unwrap();
        fs::write(
            repo.join("receipt.txt"),
            "exit=0; criterion=fail; no goal verified",
        )
        .unwrap();
        fs::write(
            repo.join("correction.txt"),
            "Use the exact source reference; do not retry unknown mutations.",
        )
        .unwrap();
        let f = Self {
            root,
            repo,
            compartment,
            snapshot,
        };
        let policy = json!({"schema_revision":1,"capture_enabled":true,"project":"fixture-project","allowed_scopes":["resource-a"],"authority_sources":[f.binding("correction.txt")]});
        f.write(".kritic/ungrep-memory-policy.json", &policy);
        f
    }
    fn write(&self, path: &str, v: &Value) {
        fs::write(self.repo.join(path), serde_json::to_vec_pretty(v).unwrap()).unwrap();
    }
    fn binding(&self, path: &str) -> Value {
        let b = fs::read(self.repo.join(path)).unwrap();
        json!({"path":path,"sha256":hash(&b),"start":0,"end":b.len()})
    }
    fn record(&self, id: &str, content: Value) -> Value {
        json!({"schema_revision":1,"id":id,"project":"fixture-project","scope":"resource-a","task":"original-task","compartment":self.compartment,"additional_compartments":[],"source_envelope":self.binding("envelope.txt"),"observed_at":{"availability":"unavailable","reason":"fixture has no wallclock observation"},"recorded_at":{"availability":"known","utc":"2026-12-02T00:00:00Z"},"provenance":{"origin":{"User":{"id":"fixture-user"}},"sequence":1,"parents":[]},"summary":format!("Memory {id}"),"evidence":[self.binding("receipt.txt")],"preconditions":["tool-v1"],"verified_snapshot":self.snapshot,"external_freshness_required":false,"entities":[],"content":content})
    }
    fn semantic(&self, id: &str) -> Value {
        self.record(
            id,
            json!({"kind":"semantic","claim":"Interpretation with evidence","counterevidence":[]}),
        )
    }
    fn episode(&self, id: &str, outcome: &str, status: &str) -> Value {
        self.record(id,json!({"kind":"episodic","trace":"trace-1","operation":"operation-1","attempt":id,"action":"invalid command --remembered","outcome":outcome,"criteria":[{"name":"goal criterion","status":status,"evidence":self.binding("receipt.txt")}]}))
    }
    fn import(
        &self,
        generation: u64,
        records: Vec<Value>,
        associations: Vec<Value>,
    ) -> Result<memory::ImportReport, String> {
        let r=serde_json::from_value(json!({"base_dir":self.repo,"expected_generation":generation,"records":records,"associations":associations})).unwrap();
        memory::import(&r)
    }
    fn activation(&self) -> Value {
        json!({"base_dir":self.repo,"scope":"resource-a","compartments":[self.compartment],"seeds":[],"current_preconditions":["tool-v1"],"max_records":32,"max_examined":8192,"max_depth":4,"max_bytes":64000})
    }
    fn activate(&self, q: Value) -> Result<Value, String> {
        memory_context::execute(&serde_json::from_value(q).unwrap())
            .map(|r| serde_json::to_value(r).unwrap())
    }
    fn association(&self, from: &str, to: &str, kind: &str) -> Value {
        json!({"from":from,"to":to,"kind":kind,"basis":"imported_assertion","evidence":self.binding("receipt.txt"),"explanation":"Fixture typed association with exact source"})
    }
}
#[tokio::test]
async fn focus_replays_exact_original_goal_and_additive_complaint_at_a_safe_boundary() {
    let f = Fixture::new();
    let goal = "Trace the cause and verify the behavior against the observed run.";
    let complaint = "You keep validating the same thing. Check the actual symptom.";
    let scope = json!({"project":"fixture-project","task":"original-task","thread":"thread","actor":"root:thread"});
    let source = |kind: &str, thread: &str, turn: &str, prompt: &str| {
        let mut source_scope = scope.clone();
        source_scope["thread"] = json!(thread);
        source_scope["actor"] = json!(format!("root:{thread}"));
        json!({"hook_event_name":kind,"session_id":thread,"turn_id":turn,"cwd":f.repo,
            "transcript_path":null,"model":"fixture","permission_mode":"default",
            "prompt":prompt,"focus_scope":source_scope})
    };
    f.write(
        "goal.json",
        &source("UserPromptSubmit", "thread", "original", goal),
    );
    f.write(
        "feedback.json",
        &source("UserPromptSubmit", "thread", "correction", complaint),
    );
    f.write(
        "tool-feedback.json",
        &source("PostToolUse", "thread", "correction", complaint),
    );
    f.write(
        "foreign.json",
        &source("UserPromptSubmit", "another-thread", "foreign", complaint),
    );
    let long = "Long historical feedback. ".repeat(2420);
    f.write(
        "history.json",
        &source("UserPromptSubmit", "thread", "old", &long),
    );
    f.write(".kritic/ungrep-memory-policy.json", &json!({
        "schema_revision":1, "capture_enabled":true, "project":"fixture-project",
        "allowed_scopes":["resource-a"], "authority_sources":[f.binding("goal.json"), f.binding("feedback.json"), f.binding("tool-feedback.json"), f.binding("foreign.json"), f.binding("history.json")]
    }));
    let record = |id: &str, path: &str, intent: &str, text: &str| {
        let envelope: Value =
            serde_json::from_slice(&fs::read(f.repo.join(path)).unwrap()).unwrap();
        let occurrence = json!({"thread":envelope["session_id"],"turn":envelope["turn_id"]});
        let mut record = f.record(id, json!({"kind":"human_intent","intent":intent,"occurrence":occurrence,"exact_text":text,"authority":f.binding(path)}));
        record["source_envelope"] = f.binding(path);
        record
    };
    let goal_record = record("original-goal", "goal.json", "goal", goal);
    let feedback = record("first-complaint", "feedback.json", "feedback", complaint);
    let tool_quote = record("tool-claim", "tool-feedback.json", "feedback", complaint);
    assert!(
        f.import(0, vec![tool_quote], vec![])
            .unwrap_err()
            .contains("Human intent authority")
    );
    let mut forged = feedback.clone();
    forged["provenance"]["origin"] = json!({"Agent":{"id":"fixture-agent"}});
    assert!(
        f.import(0, vec![goal_record.clone(), forged], vec![])
            .is_err()
    );
    let foreign = record("foreign", "foreign.json", "feedback", complaint);
    let mut retargeted = foreign.clone();
    retargeted["content"]["occurrence"]["thread"] = json!("thread");
    assert!(f.import(0, vec![retargeted], vec![]).is_err());
    let mut records = vec![
        goal_record,
        feedback,
        foreign,
        record("long-history", "history.json", "feedback", &long),
    ];
    for i in 0..34 {
        records.push(record(
            &format!("historic-{i}"),
            "feedback.json",
            "feedback",
            complaint,
        ));
    }
    f.import(0, records, vec![]).unwrap();
    let pin =
        |file: &str| json!({"path":file,"sha256":hash(&fs::read(f.repo.join(file)).unwrap())});
    f.write("intent-case.json",&json!({
        "version":1, "host":"codex", "session_id":"thread", "task_id":"original-task",
        "task_state":"active", "goal":goal, "scope":["resource-a"], "overarching_requests":[],
        "capture":{"file":pin("goal.json"),"format":"codex_hook_prompt","complete":true,"gaps":[]},
        "policy":{"enabled":true,"fresh_context_max_bytes":64000}, "workspace":{"revision":"fixture","files":[]},
        "facts":[], "fixtures":[]
    }));
    let ledger = |event_id: &str| {
        json!({
            "version":1,"generation":1,"task_id":"original-task","previous":null,
            "entries":[{"id":"original-goal","kind":"requirement","source_case":pin("intent-case.json"),"event_id":event_id,"quote":goal,"artifacts":[]}]
        })
    };
    f.write("goal-ledger.json", &ledger("turn:original"));
    f.write("tool-ledger.json", &ledger("turn:wrong"));
    f.write(
        "gate.json",
        &json!({"version":1,"scope":scope,"criterion":"observable-behavior",
        "gate_id":"required-platform-check","check_sha256":"b".repeat(64)}),
    );
    let mut capture_policy: Value = serde_json::from_slice(
        &fs::read(f.repo.join(".kritic/ungrep-memory-policy.json")).unwrap(),
    )
    .unwrap();
    capture_policy["authority_sources"]
        .as_array_mut()
        .unwrap()
        .push(f.binding("gate.json"));
    f.write(".kritic/ungrep-memory-policy.json", &capture_policy);
    let row = |i: u64, observed: Value| {
        json!({"version":1,"scope":scope,"sequence":i,"id":format!("event-{i}"),
        "excerpt":"The run repeated the same outcome without reproducing the original symptom.", "observed":observed})
    };
    let validated = |basis: &str, gate: Option<&str>| {
        json!({
            "kind":"validation","criterion":"observable-behavior","basis_sha256":basis.repeat(64),
            "check_sha256":"b".repeat(64),"result_sha256":"c".repeat(64),"independent_gate":gate
        })
    };
    let report_request = |goal_ledger: Value| {
        json!({
            "base_dir":f.repo, "stream":"focus-events.jsonl","scope":scope, "criterion":"observable-behavior", "use_model":true, "include_quotes":true,
            "criterion_summary":"Reproduce and explain the original failure against the observed run.",
            "required_gates":{"required-platform-check":pin("gate.json")},
            "intent":{"goal_id":"original-goal","goal_ledger":goal_ledger,"scope":"resource-a",
                "compartment_ids":[f.compartment],"preconditions":["tool-v1"],"criterion_feedback_ids":["first-complaint"]}
        })
    };
    let event_path = f.repo.join("focus-events.jsonl");
    let append = |rows: &[Value]| {
        use std::io::Write;
        let mut out = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&event_path)
            .unwrap();
        for row in rows {
            writeln!(out, "{row}").unwrap();
        }
    };
    append(&[
        row(1, validated("a", None)),
        row(2, validated("d", None)),
        row(3, validated("d", Some("required-platform-check"))),
        row(
            4,
            json!({"kind":"tool_wait","tool":"write_stdin","blocking_ms":30000,"interactive":false}),
        ),
    ]);
    let q = |value: Value| serde_json::from_value::<kritic::focus::Request>(value).unwrap();
    let error = kritic::focus::execute(q(report_request(pin("tool-ledger.json"))), None)
        .await
        .unwrap_err();
    assert!(error.contains("event is absent"), "{error}");
    let mut stale_feedback = report_request(pin("goal-ledger.json"));
    stale_feedback["intent"]["criterion_feedback_ids"] = json!(["foreign"]);
    let foreign = kritic::focus::execute(q(stale_feedback), None)
        .await
        .unwrap();
    assert!(foreign.intent.feedback.is_empty());
    assert!(!foreign.intent.gaps.is_empty());
    let mut request = q(report_request(pin("goal-ledger.json")));
    let report = kritic::focus::execute(request.clone(), None).await.unwrap();
    assert!(report.recommendation.is_none());
    assert_eq!(report.coverage.completion_waits, 1);
    assert_eq!(
        report.intent.goal.unwrap().exact_text.as_deref(),
        Some(goal)
    );
    assert_eq!(
        report.intent.feedback[0].exact_text.as_deref(),
        Some(complaint)
    );
    assert_eq!(report.intent.feedback[0].role, "additive_feedback");
    request.checkpoint = Some(report.checkpoint);

    let boundary = |sequence, turn: &str| {
        let source = serde_json::to_vec(&json!({"hook_event_name":"Stop","session_id":"thread",
            "turn_id":turn,"cwd":f.repo,"transcript_path":null,"model":"fixture",
            "permission_mode":"default","stop_hook_active":false,"last_assistant_message":null,
            "focus_scope":scope}))
        .unwrap();
        let source_name = format!("{}.json", hash(&source));
        fs::write(f.repo.join(&source_name), &source).unwrap();
        let mut observed = row(
            sequence,
            json!({"kind":"safe_boundary","receipt":pin(&source_name)}),
        );
        observed["id"] = json!(format!("boundary:{turn}"));
        observed
    };
    append(&[
        row(5, validated("d", None)),
        row(6, validated("d", None)),
        row(7, validated("d", None)),
        boundary(8, "t2"),
    ]);
    let report = kritic::focus::execute(request.clone(), None).await.unwrap();
    assert_eq!(report.state, "needs_reframe");
    assert_eq!(report.delivery, "boundary_observed_delivery_unverified");
    let candidate = report.recommendation.unwrap();
    assert_eq!(candidate.signal, kritic::focus::Signal::UnchangedValidation);
    assert_eq!(candidate.evidence_ids, ["event-5", "event-6", "event-7"]);
    assert_eq!(
        serde_json::to_value(report.model).unwrap()["status"],
        "unavailable"
    );
    request.checkpoint = Some(report.checkpoint);
    append(&[boundary(9, "t3")]);
    let report = kritic::focus::execute(request.clone(), None).await.unwrap();
    assert!(report.recommendation.is_none());
    request.checkpoint = Some(report.checkpoint);

    let progressed = |i: u64, handled: Vec<&str>| {
        row(
            i,
            json!({"kind":"progress","criterion":"observable-behavior",
        "basis_sha256":"d".repeat(64),"result_sha256":"e".repeat(64),"considered_feedback":handled}),
        )
    };
    append(&[
        progressed(10, vec![]),
        progressed(11, vec![]),
        progressed(12, vec![]),
    ]);
    let report = kritic::focus::execute(request.clone(), None).await.unwrap();
    assert_eq!(
        report.recommendation.unwrap().signal,
        kritic::focus::Signal::ApplicableFeedback
    );
    request.checkpoint = Some(report.checkpoint);
    append(&[progressed(13, vec!["first-complaint"])]);
    let report = kritic::focus::execute(request.clone(), None).await.unwrap();
    assert_eq!(report.state, "progressing");
    assert!(report.recommendation.is_none());
    request.checkpoint = Some(report.checkpoint);

    let denied = |i: u64, proven_blocker: bool| {
        row(
            i,
            json!({"kind":"denial","criterion":"observable-behavior",
        "basis_sha256":"d".repeat(64),"gate_sha256":"e".repeat(64),"proven_blocker":proven_blocker}),
        )
    };
    append(&[denied(14, false), denied(15, false), denied(16, false)]);
    let report = kritic::focus::execute(request.clone(), None).await.unwrap();
    assert_eq!(
        report.recommendation.unwrap().signal,
        kritic::focus::Signal::RepeatedDenial
    );
    request.checkpoint = Some(report.checkpoint);
    append(&[denied(17, true)]);
    let report = kritic::focus::execute(request.clone(), None).await.unwrap();
    assert_eq!(report.state, "blocked");
    assert_eq!(
        report.recommendation.unwrap().signal,
        kritic::focus::Signal::ProvenBlocker
    );
    request.checkpoint = Some(report.checkpoint);

    let failed_attempt = |i: u64| {
        row(
            i,
            json!({"kind":"attempt","criterion":"observable-behavior",
        "basis_sha256":"d".repeat(64),"hypothesis_sha256":"a".repeat(64),
        "result_sha256":"e".repeat(64),"failed":true}),
        )
    };
    append(&[failed_attempt(18), failed_attempt(19), failed_attempt(20)]);
    let report = kritic::focus::execute(request, None).await.unwrap();
    assert_eq!(
        report.recommendation.unwrap().signal,
        kritic::focus::Signal::RepeatedFailedAttempt
    );

    // A backlogged crossing remains pending; a proved gate is credited only
    // once at that effective input/outcome, and an old coverage gap recovers.
    let backlog_stream = f.repo.join("backlog.jsonl");
    let mut backlog_rows = vec![row(1, json!({"kind":"coverage_gap"}))];
    for i in 2..=5 {
        backlog_rows.push(row(i, validated("a", Some("required-platform-check"))));
    }
    for i in 6..=340 {
        let mut foreign = row(i, json!({"kind":"coverage_gap"}));
        foreign["scope"]["actor"] = json!("unrelated");
        backlog_rows.push(foreign);
    }
    fs::write(
        &backlog_stream,
        backlog_rows
            .iter()
            .map(|event| format!("{event}\n"))
            .collect::<String>(),
    )
    .unwrap();
    let mut backlog_request = report_request(pin("goal-ledger.json"));
    backlog_request["stream"] = json!("backlog.jsonl");
    backlog_request["max_bytes"] = json!(32768);
    let mut pending = q(backlog_request);
    let mut seen = 0;
    loop {
        let report = kritic::focus::execute(pending.clone(), None).await.unwrap();
        if !report.coverage.backlog {
            assert!(report.coverage.current_episode_complete);
            assert!(!report.coverage.gaps.is_empty());
            assert_eq!(
                report.recommendation.unwrap().evidence_ids,
                ["event-3", "event-4", "event-5"]
            );
            assert_eq!(
                serde_json::to_value(report.model).unwrap()["reason"],
                "No local reviewer supplied"
            );
            pending.checkpoint = Some(report.checkpoint);
            break;
        }
        assert!(report.recommendation.is_none());
        seen += 1;
        assert!(seen < 10);
        pending.checkpoint = Some(report.checkpoint);
    }
    assert!(seen > 0);
    // Mutate a cited row outside both checkpoint anchors without changing its length.
    let text = fs::read_to_string(&backlog_stream).unwrap();
    let row_id = "\"id\":\"event-3\"";
    let offset = text.find(row_id).unwrap();
    assert!(offset > 512 && offset + 512 < text.len());
    let tampered = text.replacen(row_id, "\"id\":\"event-x\"", 1);
    assert_eq!(tampered.len(), text.len());
    fs::write(&backlog_stream, tampered).unwrap();
    let stale = kritic::focus::execute(pending, None).await.unwrap();
    assert!(!stale.coverage.current_episode_complete);
    assert!(stale.recommendation.is_none());
    assert!(
        !stale
            .coverage
            .gaps
            .iter()
            .any(|gap| gap.contains("restarting at byte zero"))
    );

    // Exercise the actual native producer, compiled observer and hook stdout consumer.
    use std::io::Write;
    use std::process::Stdio;
    let native_inputs = json!({"check":"observable-behavior"});
    f.write(
        "native-basis.json",
        &json!({"revision":"known-integration-fixture"}),
    );
    f.write("session-policy.json", &json!({"version":1,"mode":"observe",
        "authorization":"explicit native focus fixture","conversation_limits":{"model_responses":100}}));
    f.write("enrollment.json", &json!({"version":1,"projects":[{
        "root":f.repo,"task_id":"original-task","policy":f.repo.join("session-policy.json"),
        "database":f.repo.join("native.sqlite3"),"evidence":f.repo.join("native-evidence"),
        "focus":{"project":"fixture-project","thread":"thread","actor":"root:thread","stream":"native-focus.jsonl",
            "notice":"native-notice.json","validation":[{
                "tool":"Bash","input_sha256":hash(&serde_json::to_vec(&native_inputs).unwrap()),
                "criterion":"observable-behavior","basis":pin("native-basis.json"),
                "excerpt":"An unchanged validation has yet to exercise the user-reported symptom."
            }]}
    }]}));
    let hook_script =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("integrations/session-lifecycle/codex_host.py");
    let invoke_hook = |args: &[&str], event: Option<Value>| {
        let mut child = kritic::proc::hidden_command(support::python())
            .args(["-I", "-B"])
            .arg(&hook_script)
            .arg("--enrollment")
            .arg(f.repo.join("enrollment.json"))
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        if let Some(event) = event {
            child
                .stdin
                .take()
                .unwrap()
                .write_all(serde_json::to_string(&event).unwrap().as_bytes())
                .unwrap();
        }
        let output = child.wait_with_output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    let hook = |name: &str, data: Value| {
        let mut event = json!({"hook_event_name":name,"session_id":"thread","turn_id":"t-native",
            "cwd":f.repo,"transcript_path":null,"model":"fixture","permission_mode":"default"});
        event
            .as_object_mut()
            .unwrap()
            .extend(data.as_object().unwrap().clone());
        invoke_hook(&[], Some(event))
    };
    assert_eq!(
        hook("UserPromptSubmit", json!({"prompt":complaint})),
        json!({})
    );
    for i in 0..3 {
        assert_eq!(
            hook(
                "PostToolUse",
                json!({"tool_name":"Bash","tool_use_id":format!("native-{i}"),
            "tool_input":native_inputs,"tool_response":"private raw output"})
            ),
            json!({})
        );
    }
    let native_stream = fs::read_to_string(f.repo.join("native-focus.jsonl")).unwrap();
    assert!(!native_stream.contains("private raw output"));
    let native_prompt: Value = serde_json::from_str(native_stream.lines().next().unwrap()).unwrap();
    let mut observe = report_request(pin("goal-ledger.json"));
    observe["stream"] = json!("native-focus.jsonl");
    observe["use_model"] = json!(false);
    observe["intent"]["human_frontier_sha256"] =
        native_prompt["observed"]["receipt"]["sha256"].clone();
    f.write("native-request.json", &observe);
    let result = invoke(
        &f.root,
        &[
            "focus",
            "observe",
            "--request",
            &f.repo.join("native-request.json").to_string_lossy(),
            "--state",
            "native-state.json",
            "--notice",
            "native-notice.json",
            "--once",
        ],
    );
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let injected = hook(
        "PreToolUse",
        json!({"tool_name":"Bash","tool_use_id":"safe-boundary","tool_input":{}}),
    );
    let advice = injected["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap();
    assert!(advice.starts_with("Kritic focus advisory."));
    assert!(injected.get("decision").is_none());
    assert_eq!(
        hook(
            "PreToolUse",
            json!({"tool_name":"Bash","tool_use_id":"another-boundary","tool_input":{}})
        ),
        json!({})
    );
    let ack: Value =
        serde_json::from_str(advice.split("receipt with focus_critic ").nth(1).unwrap()).unwrap();
    let mut wrong_ack = ack.clone();
    wrong_ack["request"]["ack"]["nonce"] = json!("0".repeat(32));
    assert_eq!(
        hook(
            "PreToolUse",
            json!({"tool_name":"mcp__kritic__focus_critic","tool_use_id":"wrong-ack","tool_input":wrong_ack})
        ),
        json!({})
    );
    let attempted = invoke_hook(
        &[
            "--status",
            "--session",
            "thread",
            "--cwd",
            &f.repo.to_string_lossy(),
        ],
        None,
    );
    assert_eq!(
        attempted["focus_delivery"][0]["status"],
        "attempted_forwarding"
    );
    assert_eq!(
        hook(
            "PreToolUse",
            json!({"tool_name":"mcp__kritic__focus_critic","tool_use_id":"model-ack","tool_input":ack})
        ),
        json!({})
    );
    let status = invoke_hook(
        &[
            "--status",
            "--session",
            "thread",
            "--cwd",
            &f.repo.to_string_lossy(),
        ],
        None,
    );
    assert_eq!(
        status["focus_delivery"][0]["status"],
        "acknowledgement_observed"
    );
    assert_eq!(status["focus_delivery"][0]["ack_tool_id"], "model-ack");
}

#[test]
fn restart_retains_correction_failed_attempt_and_unknown_effect_without_transcript_or_replay() {
    let f = Fixture::new();
    let old = f.semantic("obsolete");
    let correction=f.record("correction",json!({"kind":"corrective","exact_text":fs::read_to_string(f.repo.join("correction.txt")).unwrap(),"authority":f.binding("correction.txt"),"supersedes":["obsolete"]}));
    let pending=f.record("pending",json!({"kind":"prospective","goal":"Resolve interrupted operation","hypothesis":"Effect may already have occurred","next_check":"Inspect exact operation receipt before any retry","status":"blocked","operation":"pending-operation","effect_unknown":true}));
    let failed = f.episode("failed", "process_failed", "unknown");
    let request = json!({"expected_generation":0,"records":[old,correction,pending,failed],"associations":[]});
    f.write("import.json", &request);
    let out = invoke(
        &f.root,
        &[
            "ungrep",
            "--base-dir",
            &f.repo.to_string_lossy(),
            "memory-import",
            "--request",
            &f.repo.join("import.json").to_string_lossy(),
        ],
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let imported: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(imported["effects_executed"], 0);
    let mut q = f.activation();
    q["seeds"] = json!(["obsolete"]);
    f.write("activate.json", &q);
    let out = invoke(
        &f.root,
        &[
            "ungrep",
            "--base-dir",
            &f.repo.to_string_lossy(),
            "memory-activate",
            "--request",
            &f.repo.join("activate.json").to_string_lossy(),
        ],
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    fs::write(f.root.join("restart-activation.json"), &out.stdout).unwrap();
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["records"].as_array().unwrap().len(), 4);
    assert_eq!(report["effects_executed"], 0);
    assert_eq!(report["planning_blocked"], true);
    assert_eq!(report["unknown_operations"], json!(["pending-operation"]));
    let obsolete = report["records"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["record"]["id"] == "obsolete")
        .unwrap();
    assert_eq!(obsolete["applicability"], "superseded");
    let correction = report["records"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["record"]["id"] == "correction")
        .unwrap();
    assert_eq!(correction["applicability"], "source_verified");
    // The new task cue is independent of source wording; exact scope/IDs retain correction.
    q["seeds"] = json!([]);
    let second = f.activate(q).unwrap();
    assert!(
        second["records"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["record"]["id"] == "failed")
    );
}
#[test]
fn idempotency_conflict_generation_and_unpublished_snapshot_survive_restart() {
    let f = Fixture::new();
    let r = f.semantic("one");
    let first = f.import(0, vec![r.clone()], vec![]).unwrap();
    assert_eq!(first.generation, 1);
    assert!(f.import(1, vec![r.clone()], vec![]).unwrap().idempotent);
    let before = fs::read(f.repo.join(".kritic/ungrep-memory/current.json")).unwrap();
    let mut changed = r.clone();
    changed["summary"] = json!("Conflicting bytes");
    assert!(
        f.import(1, vec![changed], vec![])
            .unwrap_err()
            .contains("Conflicting immutable")
    );
    assert!(
        f.import(0, vec![r], vec![])
            .unwrap_err()
            .contains("generation changed")
    );
    fs::write(
        f.repo
            .join(".kritic/ungrep-memory/pending-interrupted.json"),
        "partial",
    )
    .unwrap();
    assert_eq!(f.activate(f.activation()).unwrap()["generation"], 1);
    assert_eq!(
        before,
        fs::read(f.repo.join(".kritic/ungrep-memory/current.json")).unwrap()
    );
    // A leftover owned writer lock requires reconciliation, never automatic replay.
    fs::write(
        f.repo.join(".kritic/ungrep-memory/writer.lock"),
        "interrupted",
    )
    .unwrap();
    assert!(
        f.import(1, vec![f.semantic("two")], vec![])
            .unwrap_err()
            .contains("requires explicit bound terminal reconciliation")
    );
    assert_eq!(f.activate(f.activation()).unwrap()["generation"], 1);
}
#[test]
fn exit_zero_failed_criterion_unknown_and_goal_verified_remain_distinct() {
    let f = Fixture::new();
    let bad = f.episode("forged-success", "goal_verified", "fail");
    assert!(
        f.import(0, vec![bad], vec![])
            .unwrap_err()
            .contains("Invalid typed")
    );
    let failed = f.episode("criterion-failed", "criterion_failed", "fail");
    let unknown = f.episode("unknown", "unknown", "unknown");
    let success = f.episode("verified", "goal_verified", "pass");
    f.import(0, vec![failed, unknown, success], vec![]).unwrap();
    let recipe = |id: &str, episode: &str| {
        f.record(id,json!({"kind":"procedural","applicability":"Exact tool-v1 fixture","prerequisites":["tool-v1"],"steps":["Run separately admitted operation"],"checks":["Check exact criterion receipt"],"failure_exits":["Stop on unknown outcome"],"verified_episode":episode}))
    };
    assert!(
        f.import(1, vec![recipe("bad-recipe", "unknown")], vec![])
            .unwrap_err()
            .contains("goal-verified")
    );
    f.import(1, vec![recipe("recipe", "verified")], vec![])
        .unwrap();
    let report = f.activate(f.activation()).unwrap();
    let contents: Vec<_> = report["records"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|r| r["record"]["content"]["outcome"].as_str())
        .collect();
    assert!(
        contents.contains(&"criterion_failed")
            && contents.contains(&"unknown")
            && contents.contains(&"goal_verified")
    );
}
#[test]
fn forged_corrections_stale_evidence_and_changed_preconditions_never_create_current_truth() {
    let f = Fixture::new();
    let old = f.semantic("old");
    let mut forged=f.record("forged",json!({"kind":"corrective","exact_text":"Invented permission to retry","authority":f.binding("receipt.txt"),"supersedes":["old"]}));
    assert!(
        f.import(0, vec![old.clone(), forged.clone()], vec![])
            .unwrap_err()
            .contains("Correction authority")
    );
    forged["provenance"]["origin"] = json!({"Agent":{"id":"agent"}});
    assert!(
        f.import(0, vec![old.clone(), forged], vec![])
            .unwrap_err()
            .contains("Invalid typed")
    );
    f.import(0, vec![old], vec![]).unwrap();
    let mut q = f.activation();
    q["current_preconditions"] = json!(["tool-v2"]);
    assert_eq!(
        f.activate(q).unwrap()["records"][0]["applicability"],
        "historical"
    );
    fs::write(f.repo.join("receipt.txt"), "changed receipt").unwrap();
    let report = f.activate(f.activation()).unwrap();
    assert_eq!(report["records"][0]["applicability"], "stale");
    assert_eq!(report["complete_within_requested_scope"], false);
    fs::write(f.repo.join("src/b.rs"), "pub fn changed(){}\n").unwrap();
    assert!(f.activate(f.activation()).unwrap_err().contains("stale"));
}
#[test]
fn mandatory_overlays_survive_eviction_and_budgets_fail_closed() {
    let f = Fixture::new();
    let old = f.semantic("old");
    let correction=f.record("correction",json!({"kind":"corrective","exact_text":fs::read_to_string(f.repo.join("correction.txt")).unwrap(),"authority":f.binding("correction.txt"),"supersedes":["old"]}));
    f.import(0, vec![old, correction, f.semantic("optional")], vec![])
        .unwrap();
    let mut q = f.activation();
    q["max_records"] = json!(1);
    let report = f.activate(q.clone()).unwrap();
    assert_eq!(report["records"][0]["record"]["id"], "correction");
    let coverage = report["coverage"].as_array().unwrap();
    assert_eq!(coverage.len(), 7);
    assert!(coverage.iter().any(|kind| kind["kind"] == "human_intent"));
    assert_eq!(report["complete_within_requested_scope"], false);
    assert_eq!(
        f.activate(f.activation()).unwrap()["records"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
    q["max_bytes"] = json!(2000);
    assert!(f.activate(q).unwrap_err().contains("Mandatory"));
    let mut q = f.activation();
    q["max_examined"] = json!(1);
    assert!(f.activate(q).unwrap_err().contains("coverage"));
    fs::write(f.repo.join("correction.txt"), "changed correction").unwrap();
    assert!(f.activate(f.activation()).unwrap_err().contains("stale"));
}
#[test]
fn typed_associations_cycles_and_scope_do_not_change_syntax_adjacency() {
    let f = Fixture::new();
    f.import(
        0,
        vec![f.semantic("a"), f.semantic("b")],
        vec![
            f.association("a", "b", "requires"),
            f.association("b", "a", "requires"),
        ],
    )
    .unwrap();
    let mut q = f.activation();
    q["seeds"] = json!(["a"]);
    let report = f.activate(q).unwrap();
    assert_eq!(report["records"].as_array().unwrap().len(), 2);
    assert_eq!(report["planning_blocked"], true);
    let mut outside = f.semantic("outside");
    outside["scope"] = json!("other-resource");
    assert!(
        f.import(1, vec![outside], vec![])
            .unwrap_err()
            .contains("scope/project denied")
    );
    let mut q = f.activation();
    q["compartments"] = json!(["absent-compartment"]);
    assert!(f.activate(q).unwrap_err().contains("absent"));
    let a = f.association("a", "b", "causal_hypothesis");
    assert!(
        f.import(1, vec![f.semantic("a")], vec![a])
            .unwrap_err()
            .contains("inferred")
    );
    // Memory associations inhabit their own typed adapter; syntax snapshot is unchanged.
    let current: Value =
        serde_json::from_slice(&fs::read(f.repo.join(".kritic/ungrep/current.json")).unwrap())
            .unwrap();
    assert_eq!(current["snapshot"], f.snapshot);
}
#[test]
fn entity_taxonomy_preserves_source_identity_multirole_unknowns_and_revision() {
    let f = Fixture::new();
    let mut r = f.semantic("entity");
    r["entities"] = json!([
        {"taxonomy_revision":1,"entity":"crate::one::LIMIT","source":f.binding("src/a.rs"),"basis":"inferred","roles":[{"role":"constant","purposes":["limit","default"],"units":null}]},
        {"taxonomy_revision":1,"entity":"crate::two::LIMIT","source":f.binding("src/b.rs"),"basis":"imported_assertion","roles":[{"role":"constant","purposes":["timeout"],"units":"ms"},{"role":"unknown","reason":"Conflicting documentation requires investigation"}]}
    ]);
    let mut invalid = r.clone();
    invalid["entities"][0]["taxonomy_revision"] = json!(2);
    assert!(
        f.import(0, vec![invalid], vec![])
            .unwrap_err()
            .contains("taxonomy")
    );
    f.import(0, vec![r], vec![]).unwrap();
    let report = f.activate(f.activation()).unwrap();
    assert_eq!(
        report["records"][0]["record"]["entities"][0]["roles"][0]["purposes"],
        json!(["limit", "default"])
    );
    assert_eq!(
        report["records"][0]["record"]["entities"][1]["roles"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn corrections_outside_activation_scope_and_conflicting_or_cyclic_overlays_fail_closed() {
    let f = Fixture::new();
    let analysis: Value =
        serde_json::from_slice(&fs::read(f.root.join("analysis.json")).unwrap()).unwrap();
    let other = analysis["compartments"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] != f.compartment)
        .expect("fixture includes separate architecture/style compartments")["id"]
        .clone();
    let mut old = f.semantic("old");
    old["compartment"] = other.clone();
    let correction = |id: &str, targets: Vec<&str>| {
        f.record(id,json!({"kind":"corrective","exact_text":fs::read_to_string(f.repo.join("correction.txt")).unwrap(),"authority":f.binding("correction.txt"),"supersedes":targets}))
    };
    f.import(0, vec![old, correction("c1", vec!["old"])], vec![])
        .unwrap();
    let mut q = f.activation();
    q["compartments"] = json!([other]);
    assert!(
        f.activate(q.clone())
            .unwrap_err()
            .contains("outside authorized compartments")
    );
    q["compartments"] = json!([other, f.compartment]);
    assert_eq!(
        f.activate(q.clone()).unwrap()["records"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["record"]["id"] == "old")
            .unwrap()["applicability"],
        "superseded"
    );
    f.import(1, vec![correction("c2", vec!["old"])], vec![])
        .unwrap();
    let report = f.activate(q).unwrap();
    assert!(
        report["blocked_reasons"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r
                .as_str()
                .unwrap()
                .contains("Conflicting active corrections"))
    );
    assert!(
        f.import(
            2,
            vec![
                correction("cycle-a", vec!["cycle-b"]),
                correction("cycle-b", vec!["cycle-a"])
            ],
            vec![]
        )
        .unwrap_err()
        .contains("Cyclic correction")
    );
}
#[test]
fn absent_policy_missing_receipts_external_freshness_and_recipe_dependencies_stay_explicit() {
    let f = Fixture::new();
    let empty = f.activate(f.activation()).unwrap();
    assert_eq!(empty["generation"], 0);
    assert!(
        empty["coverage"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["supported"] == true && c["queried"] == true && c["available"] == 0)
    );
    let success = f.episode("success", "goal_verified", "pass");
    let mut recipe=f.record("recipe",json!({"kind":"procedural","applicability":"Bound fixture","prerequisites":["tool-v1"],"steps":["Admit operation"],"checks":["Verify criterion"],"failure_exits":["Stop"],"verified_episode":"success"}));
    fs::write(f.repo.join("recipe.txt"), "recipe source").unwrap();
    recipe["evidence"] = json!([f.binding("recipe.txt")]);
    let mut external = f.semantic("external");
    external["external_freshness_required"] = json!(true);
    f.import(0, vec![success, recipe, external], vec![])
        .unwrap();
    fs::rename(
        f.repo.join("receipt.txt"),
        f.repo.join("retained-receipt.txt"),
    )
    .unwrap();
    let report = f.activate(f.activation()).unwrap();
    let records = report["records"].as_array().unwrap();
    assert_eq!(
        records
            .iter()
            .find(|r| r["record"]["id"] == "recipe")
            .unwrap()["applicability"],
        "stale"
    );
    fs::rename(
        f.repo.join("retained-receipt.txt"),
        f.repo.join("receipt.txt"),
    )
    .unwrap();
    let report = f.activate(f.activation()).unwrap();
    assert_eq!(
        report["records"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["record"]["id"] == "external")
            .unwrap()["applicability"],
        "unknown"
    );
    let mut policy: Value = serde_json::from_slice(
        &fs::read(f.repo.join(".kritic/ungrep-memory-policy.json")).unwrap(),
    )
    .unwrap();
    policy["capture_enabled"] = json!(false);
    f.write(".kritic/ungrep-memory-policy.json", &policy);
    assert!(
        f.activate(f.activation())
            .unwrap_err()
            .contains("explicit enabled")
    );
    assert!(
        f.import(1, vec![f.semantic("new")], vec![])
            .unwrap_err()
            .contains("explicit enabled")
    );
}

#[test]
fn recipe_dependencies_require_explicit_compartment_and_correction_coverage() {
    let f = Fixture::new();
    let analysis: Value =
        serde_json::from_slice(&fs::read(f.root.join("analysis.json")).unwrap()).unwrap();
    let other = analysis["compartments"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] != f.compartment)
        .unwrap()["id"]
        .clone();
    let success = f.episode("success", "goal_verified", "pass");
    let correction=f.record("correction",json!({"kind":"corrective","exact_text":fs::read_to_string(f.repo.join("correction.txt")).unwrap(),"authority":f.binding("correction.txt"),"supersedes":["success"]}));
    let mut recipe=f.record("recipe",json!({"kind":"procedural","applicability":"Only matched inputs","prerequisites":["tool-v1"],"steps":["Admit operation"],"checks":["Verify criterion"],"failure_exits":["Stop"],"verified_episode":"success"}));
    recipe["compartment"] = other.clone();
    f.import(0, vec![success, correction, recipe], vec![])
        .unwrap();
    let mut q = f.activation();
    q["compartments"] = json!([other]);
    assert!(
        f.activate(q.clone())
            .unwrap_err()
            .contains("Required recipe episode")
    );
    q["compartments"] = json!([other, f.compartment]);
    let report = f.activate(q).unwrap();
    let recipe = report["records"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["record"]["id"] == "recipe")
        .unwrap();
    assert_eq!(recipe["applicability"], "superseded");
}
#[test]
fn duplicate_correction_targets_are_rejected_before_publication() {
    let f = Fixture::new();
    let duplicate=f.record("duplicate",json!({"kind":"corrective","exact_text":fs::read_to_string(f.repo.join("correction.txt")).unwrap(),"authority":f.binding("correction.txt"),"supersedes":["old","old"]}));
    assert!(
        f.import(0, vec![f.semantic("old"), duplicate], vec![])
            .unwrap_err()
            .contains("Invalid typed")
    );
    assert_eq!(f.activate(f.activation()).unwrap()["generation"], 0);
}
#[test]
fn stale_association_cannot_drive_neighbors_or_complete_coverage() {
    let f = Fixture::new();
    fs::write(
        f.repo.join("association.txt"),
        "One exact association receipt",
    )
    .unwrap();
    let mut a = f.association("a", "b", "shared_context");
    a["evidence"] = f.binding("association.txt");
    f.import(0, vec![f.semantic("a"), f.semantic("b")], vec![a])
        .unwrap();
    let mut q = f.activation();
    q["seeds"] = json!(["a"]);
    assert_eq!(
        f.activate(q.clone()).unwrap()["records"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    fs::write(
        f.repo.join("association.txt"),
        "changed association receipt",
    )
    .unwrap();
    let report = f.activate(q).unwrap();
    assert_eq!(report["records"].as_array().unwrap().len(), 1);
    assert_eq!(report["association_verification_gaps"], 1);
    assert_eq!(report["complete_within_requested_scope"], false);
    let report = f.activate(f.activation()).unwrap();
    assert_eq!(report["associations"][0]["applicability"], "stale");
}

#[test]
fn unrelated_stale_prerequisite_does_not_block_isolated_compartment_but_in_scope_it_does() {
    let f = Fixture::new();
    let analysis: Value =
        serde_json::from_slice(&fs::read(f.root.join("analysis.json")).unwrap()).unwrap();
    let other = analysis["compartments"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] != f.compartment)
        .unwrap()["id"]
        .clone();
    let mut b = f.semantic("b");
    b["compartment"] = other.clone();
    let mut c = f.semantic("c");
    c["compartment"] = other.clone();
    fs::write(f.repo.join("requires.txt"), "Scoped prerequisite receipt").unwrap();
    let mut relation = f.association("b", "c", "requires");
    relation["evidence"] = f.binding("requires.txt");
    f.import(0, vec![f.semantic("isolated"), b, c], vec![relation])
        .unwrap();
    fs::write(
        f.repo.join("requires.txt"),
        "changed unrelated prerequisite receipt",
    )
    .unwrap();
    let isolated = f.activate(f.activation()).unwrap();
    assert_eq!(isolated["planning_blocked"], false);
    assert_eq!(isolated["association_verification_gaps"], 0);
    assert_eq!(isolated["omitted_associations"], 0);
    assert_eq!(isolated["complete_within_requested_scope"], true);
    let mut q = f.activation();
    q["compartments"] = json!([other]);
    q["seeds"] = json!(["b"]);
    let relevant = f.activate(q).unwrap();
    assert_eq!(relevant["planning_blocked"], true);
    assert_eq!(relevant["association_verification_gaps"], 1);
    assert_eq!(relevant["complete_within_requested_scope"], false);
    assert!(
        relevant["blocked_reasons"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s.as_str().unwrap().contains("Prerequisite association"))
    );
}
