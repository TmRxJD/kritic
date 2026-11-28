use super::*;
use crate::kev::{Answer, Decision};
use std::sync::Mutex;

#[tokio::test]
async fn planner_uses_scheduled_openai_endpoint_and_typed_response() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut bytes = Vec::new();
        loop {
            let mut chunk = [0; 4096];
            let n = stream.read(&mut chunk).await.unwrap();
            assert!(n > 0 && bytes.len() < 32768);
            bytes.extend_from_slice(&chunk[..n]);
            if let Some(end) = bytes.windows(4).position(|v| v == b"\r\n\r\n") {
                let headers = String::from_utf8_lossy(&bytes[..end]).to_lowercase();
                let length: usize = headers
                    .lines()
                    .find_map(|line| line.strip_prefix("content-length: "))
                    .unwrap()
                    .parse()
                    .unwrap();
                if bytes.len() >= end + 4 + length {
                    let body: Value = serde_json::from_slice(&bytes[end + 4..]).unwrap();
                    assert!(headers.starts_with("post /v1/chat/completions http/1.1"));
                    assert_eq!(body["reasoning_effort"], "low");
                    assert_eq!(body["max_completion_tokens"], 2048);
                    assert_eq!(body["response_format"]["type"], "json_schema");
                    assert_eq!(body["stream"], false);
                    let response = json!({"choices":[{"message":{"content":"{\"action\":\"search\",\"literal\":\"target\"}"},"finish_reason":"stop"}]}).to_string();
                    let wire = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        response.len(),
                        response
                    );
                    stream.write_all(wire.as_bytes()).await.unwrap();
                    break;
                }
            }
        }
    });
    let planner = HttpPlanner::new(&LocalModel {
        url: format!("http://{address}"),
        model: "qwen-test".into(),
        reasoning: true,
    })
    .unwrap();
    let trace = tempfile::tempdir().unwrap();
    planner.trace_to(trace.path()).unwrap();
    let action = planner
        .propose(&json!({"goal":"find target"}))
        .await
        .unwrap();
    assert!(matches!(action,Action::Search {literal} if literal=="target"));
    server.await.unwrap();
    assert!(
        trace
            .path()
            .join("planner-remaining-0-request.json")
            .is_file()
    );
    let raw: Value = serde_json::from_slice(
        &std::fs::read(trace.path().join("planner-remaining-0-response.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(raw["choices"][0]["finish_reason"], "stop");
}

struct MockPlanner(Mutex<std::collections::VecDeque<Result<Action, String>>>);
impl Planner for MockPlanner {
    async fn propose(&self, _: &Value) -> Result<Action, String> {
        self.0
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or_else(|| Err("mock exhausted".into()))
    }
}
struct MockDecider {
    uncertain: bool,
}
impl Decider for MockDecider {
    async fn decide(
        &self,
        state: &Value,
        questions: &BTreeMap<String, Question>,
    ) -> Result<Decision, String> {
        let selected = if state["proposal"]["action"] == "finish" {
            "finish"
        } else {
            "execute"
        };
        let criteria = questions["next"].criteria.as_ref().unwrap();
        assert_eq!(
            criteria
                .as_object()
                .unwrap()
                .keys()
                .next()
                .map(String::as_str),
            Some(selected)
        );
        assert!(criteria.get(selected).is_some());
        assert!(
            criteria
                .get(if selected == "finish" {
                    "execute"
                } else {
                    "finish"
                })
                .is_none()
        );
        Ok(Decision {
            answers: BTreeMap::from([(
                "next".into(),
                Answer {
                    value: if self.uncertain { 0.5 } else { 0.99 },
                    choice: Some(selected.into()),
                    probabilities: None,
                    confidence: 0.99,
                },
            )]),
            ..Default::default()
        })
    }
}
fn fixture() -> (tempfile::TempDir, Config, TaskParams) {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(
        tmp.path().join("sample.rs"),
        "fn first() {}\nfn target() {}\n",
    )
    .unwrap();
    let mut cfg = Config::load();
    cfg.runs_dir = tmp.path().join("evidence");
    let params = TaskParams {
        goal: Some("Find target definition".into()),
        cwd: Some(tmp.path().to_string_lossy().into()),
        corpus: vec!["sample.rs".into()],
        ..Default::default()
    };
    (tmp, cfg, params)
}
fn planner(actions: Vec<Action>) -> MockPlanner {
    MockPlanner(Mutex::new(actions.into_iter().map(Ok).collect()))
}
#[tokio::test]
async fn multi_step_loop_keeps_grounded_evidence() {
    let (_tmp, cfg, p) = fixture();
    let result = run_with_planner(
        &cfg,
        p,
        &MockDecider { uncertain: false },
        &planner(vec![
            Action::Search {
                literal: "target".into(),
            },
            Action::Read {
                path: "sample.rs".into(),
                start_line: 2,
                end_line: 2,
            },
            Action::Finish {
                evidence_ids: vec![1],
            },
        ]),
    )
    .await
    .unwrap();
    assert_eq!(result.status, "evidence_gathered");
    assert_eq!(result.steps, 3);
    assert_eq!(result.evidence.len(), 1);
    assert_eq!(result.evidence[0].id, 1);
    assert_eq!(result.evidence[0].start_line, 2);
    assert_eq!(result.evidence[0].excerpt_sha256, hash(b"fn target() {}"));
    let raw: Vec<Value> = serde_json::from_slice(
        &std::fs::read(Path::new(&result.evidence_dir).join("evidence.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(raw.len(), 2);
    assert!(
        Path::new(&result.evidence_dir)
            .join("result.json")
            .is_file()
    );
}
#[tokio::test]
async fn empty_finish_is_escalated() {
    let (_tmp, cfg, p) = fixture();
    let r = run_with_planner(
        &cfg,
        p,
        &MockDecider { uncertain: false },
        &planner(vec![Action::Finish {
            evidence_ids: vec![],
        }]),
    )
    .await
    .unwrap();
    assert_eq!(r.status, "escalated");
    assert!(r.reason.contains("vacuous"));
}
#[tokio::test]
async fn scope_escape_is_escalated() {
    let (tmp, cfg, p) = fixture();
    std::fs::write(tmp.path().join("other.rs"), "outside declared corpus").unwrap();
    let r = run_with_planner(
        &cfg,
        p,
        &MockDecider { uncertain: false },
        &planner(vec![Action::Read {
            path: "other.rs".into(),
            start_line: 1,
            end_line: 1,
        }]),
    )
    .await
    .unwrap();
    assert_eq!(r.status, "escalated");
    assert_eq!(r.reason, "read outside explicit corpus");
    assert!(r.evidence.is_empty());
}
#[tokio::test]
async fn repeated_actions_stop() {
    let (_tmp, cfg, p) = fixture();
    let action = Action::Search {
        literal: "target".into(),
    };
    let r = run_with_planner(
        &cfg,
        p,
        &MockDecider { uncertain: false },
        &planner(vec![action.clone(), action]),
    )
    .await
    .unwrap();
    assert_eq!(r.reason, "repeated action stopped");
}
#[tokio::test]
async fn budgets_fail_closed() {
    for budget in ["source", "output", "steps"] {
        let (_tmp, cfg, mut p) = fixture();
        match budget {
            "source" => p.budgets.source_bytes = 1,
            "output" => p.budgets.output_bytes = 1,
            _ => p.budgets.steps = 1,
        }
        let r = run_with_planner(
            &cfg,
            p,
            &MockDecider { uncertain: false },
            &planner(vec![Action::Search {
                literal: "target".into(),
            }]),
        )
        .await
        .unwrap();
        assert_eq!(r.status, "escalated");
        assert!(r.reason.contains("budget"));
    }
}
#[tokio::test]
async fn planner_error_and_uncertain_kev_escalate() {
    let (_tmp, cfg, p) = fixture();
    let bad = MockPlanner(Mutex::new(
        vec![Err("invalid/unsupported planner action".into())].into(),
    ));
    let r = run_with_planner(&cfg, p.clone(), &MockDecider { uncertain: false }, &bad)
        .await
        .unwrap();
    assert_eq!(r.reason, "invalid/unsupported planner action");
    let r = run_with_planner(
        &cfg,
        p,
        &MockDecider { uncertain: true },
        &planner(vec![Action::Search {
            literal: "target".into(),
        }]),
    )
    .await
    .unwrap();
    assert!(r.reason.contains("Kev uncertain"));
    assert!(r.evidence.is_empty());
}
#[test]
fn schemas_reject_unknown_and_mutating_actions() {
    assert!(
        serde_json::from_value::<Action>(json!({"action":"shell","command":"whoami"})).is_err()
    );
    assert!(
        serde_json::from_value::<Action>(
            json!({"action":"search","literal":"x","command":"whoami"})
        )
        .is_err()
    );
    assert!(serde_json::from_value::<TaskParams>(json!({"schema":true,"surprise":1})).is_err());
}
#[test]
fn endpoint_rejects_remote_and_redirect_inputs() {
    for url in [
        "http://example.com/",
        "http://localhost/",
        "http://127.0.0.1/path",
        "http://127.0.0.1/?x=1",
        "https://127.0.0.1/",
    ] {
        assert!(
            HttpPlanner::new(&LocalModel {
                url: url.into(),
                model: "qwen3:8b".into(),
                reasoning: true,
            })
            .is_err()
        );
    }
    assert!(
        HttpPlanner::new(&LocalModel {
            url: "http://127.0.0.1:11434".into(),
            model: "qwen3:8b".into(),
            reasoning: true,
        })
        .is_ok()
    );
}
#[tokio::test]
async fn excluded_corpus_never_reaches_planner() {
    let (tmp, cfg, mut p) = fixture();
    std::fs::create_dir(tmp.path().join("node_modules")).unwrap();
    p.corpus = vec!["node_modules".into()];
    let r = run_with_planner(&cfg, p, &MockDecider { uncertain: false }, &planner(vec![]))
        .await
        .unwrap();
    assert!(r.reason.contains("excluded"));
}

#[tokio::test]
async fn planner_timeout_is_persisted_escalation() {
    struct Slow;
    impl Planner for Slow {
        async fn propose(&self, _: &Value) -> Result<Action, String> {
            tokio::time::sleep(Duration::from_secs(3)).await;
            Err("should be cancelled".into())
        }
    }
    let (_tmp, cfg, mut p) = fixture();
    p.budgets.timeout_s = 1;
    let result = run_with_planner(&cfg, p, &MockDecider { uncertain: false }, &Slow)
        .await
        .unwrap();
    assert_eq!(result.reason, "time budget exhausted during planner");
    assert!(
        Path::new(&result.evidence_dir)
            .join("result.json")
            .is_file()
    );
}

#[tokio::test]
async fn parent_corpus_escape_and_file_budget_escalate() {
    let (_tmp, cfg, mut p) = fixture();
    p.corpus = vec!["..".into()];
    let result = run_with_planner(&cfg, p, &MockDecider { uncertain: false }, &planner(vec![]))
        .await
        .unwrap();
    assert_eq!(result.reason, "corpus path escapes cwd");
    let (tmp, cfg, mut p) = fixture();
    std::fs::write(tmp.path().join("other.rs"), "second file").unwrap();
    p.corpus.push("other.rs".into());
    p.budgets.files = 1;
    let result = run_with_planner(&cfg, p, &MockDecider { uncertain: false }, &planner(vec![]))
        .await
        .unwrap();
    assert_eq!(result.reason, "corpus file budget exceeded");
}
