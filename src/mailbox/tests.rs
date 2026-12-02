use super::*;
fn cfg(root: &std::path::Path) -> Config {
    let mut c = Config::load();
    c.runs_dir = root.join("runs");
    c.backend = "off".into();
    c
}
fn publish(c: &Config, id: &str, kind: &str) -> Value {
    post(
        c,
        "room",
        "parent",
        "child",
        "task",
        id,
        &json!({"kind":kind,"summary":format!("Evidence changed {id}")}).to_string(),
    )
    .unwrap()
}

#[test]
fn progress_is_coalesced_but_critical_messages_and_history_are_preserved() {
    let t = tempfile::tempdir().unwrap();
    let c = cfg(t.path());
    publish(&c, "u1", "update");
    publish(&c, "u2", "update");
    post(&c,"room","parent","child","task","b1",r#"{"kind":"blocker","problem":"Missing input","evidence":["data/input.json"],"needs":["Provide current source"]}"#).unwrap();
    let r = read(&c, "room", "parent", 0, 8, 6000).unwrap();
    assert_eq!(r["events"].as_array().unwrap().len(), 1);
    assert_eq!(r["events"][0]["message"]["kind"], "blocker");
    let j = load(&directory(&c, "room", "parent").unwrap()).unwrap();
    assert_eq!(j.events.len(), 3);
}

#[tokio::test]
async fn pagination_ack_and_retry_preserve_identity_without_redelivery() {
    let t = tempfile::tempdir().unwrap();
    let c = cfg(t.path());
    publish(&c, "u1", "update");
    post(
        &c,
        "room",
        "parent",
        "other",
        "second",
        "q",
        r#"{"kind":"question","question":"Which revision is canonical?"}"#,
    )
    .unwrap();
    let a = read(&c, "room", "parent", 0, 1, 6000).unwrap();
    assert_eq!(a["cursor"], 1);
    assert_eq!(a["has_more"], true);
    let b = read(&c, "room", "parent", 1, 1, 6000).unwrap();
    assert_eq!(b["events"][0]["message_id"], "q");
    run(
        &c,
        Request::Ack {
            room: "room".into(),
            recipient: "parent".into(),
            through: 2,
        },
    )
    .await
    .unwrap();
    assert_eq!(publish(&c, "u1", "update")["deduplicated"], true);
    assert_eq!(
        read(&c, "room", "parent", 0, 8, 6000).unwrap()["events"],
        json!([])
    );
    assert!(
        post(
            &c,
            "room",
            "parent",
            "child",
            "task",
            "u1",
            r#"{"kind":"update","summary":"Different"}"#
        )
        .is_err()
    );
}

#[test]
fn concurrent_publishers_do_not_lose_events() {
    let t = tempfile::tempdir().unwrap();
    let c = cfg(t.path());
    let threads: Vec<_> = (0..12)
        .map(|n| {
            let c = c.clone();
            std::thread::spawn(move || publish(&c, &format!("u{n}"), "update"))
        })
        .collect();
    for th in threads {
        th.join().unwrap();
    }
    let j = load(&directory(&c, "room", "parent").unwrap()).unwrap();
    assert_eq!(j.events.len(), 12);
    assert_eq!(j.events.last().unwrap().sequence, 12);
}

#[tokio::test]
async fn bounded_wait_delivers_a_new_blocker_without_a_model_loop() {
    let t = tempfile::tempdir().unwrap();
    let c = cfg(t.path());
    let copy = c.clone();
    let wait = tokio::spawn(async move {
        run(
            &copy,
            Request::Wait {
                room: "room".into(),
                recipient: "parent".into(),
                after: 0,
                wait_ms: 1000,
            },
        )
        .await
    });
    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    post(&c,"room","parent","child","task","b",r#"{"kind":"blocker","problem":"Input missing","evidence":["input.json"],"needs":["Pin current input"]}"#).unwrap();
    let r = wait.await.unwrap().unwrap();
    assert_eq!(r["events"][0]["message"]["kind"], "blocker");
}

#[test]
fn invalid_message_shapes_and_pleasantries_are_rejected_without_rewriting() {
    for raw in [
        r#"{"kind":"update","summary":"Please inspect this"}"#,
        r#"{"kind":"update","summary":"One","summary":"Two"}"#,
        r#"{"kind":"task","goal":"Do work","scope":[],"done_when":["Checked"]}"#,
        r#"{"kind":"result","summary":"Done","changes":[],"checks":[{"name":"Test","status":"fail"}],"evidence":["log"]}"#,
        r#"{"kind":"update","summary":"todo"}"#,
    ] {
        assert!(message::validate(raw).is_err(), "{raw}");
    }
    assert!(
        message::validate(r#"{"kind":"update","summary":"Evidence ready","refs":["report.json"]}"#)
            .is_ok()
    );
}

#[test]
fn generated_schema_matches_canonical_contract() {
    let python = crate::clirun::resolve(if cfg!(windows) { "python" } else { "python3" }).unwrap();
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("integrations/agent-messages/contract.py");
    let mut command = std::process::Command::new(python);
    command.args([std::ffi::OsStr::new("-I"), path.as_os_str()]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    let output = command.output().unwrap();
    assert!(output.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stdout).unwrap(),
        message::schema()
    );
}

#[tokio::test]
async fn progress_stays_inside_wait_until_deadline() {
    let t = tempfile::tempdir().unwrap();
    let c = cfg(t.path());
    publish(&c, "u1", "update");
    let start = tokio::time::Instant::now();
    let r = run(
        &c,
        Request::Wait {
            room: "room".into(),
            recipient: "parent".into(),
            after: 0,
            wait_ms: 150,
        },
    )
    .await
    .unwrap();
    assert!(start.elapsed() >= std::time::Duration::from_millis(150));
    assert_eq!(r["events"][0]["message_id"], "u1");
}

#[tokio::test]
async fn urgent_messages_behind_progress_are_discoverable_without_skipping_delivery() {
    let t = tempfile::tempdir().unwrap();
    let c = cfg(t.path());
    for n in 0..8 {
        post(
            &c,
            "room",
            "parent",
            "child",
            &format!("task{n}"),
            &format!("u{n}"),
            r#"{"kind":"update","summary":"Running"}"#,
        )
        .unwrap();
    }
    post(&c,"room","parent","child","last","blocker",r#"{"kind":"blocker","problem":"Input missing","evidence":["input.json"],"needs":["Supply current input"]}"#).unwrap();
    let r = run(
        &c,
        Request::Wait {
            room: "room".into(),
            recipient: "parent".into(),
            after: 0,
            wait_ms: 1000,
        },
    )
    .await
    .unwrap();
    assert_eq!(r["cursor"], 8);
    assert_eq!(r["urgent_pending"][0]["message_id"], "blocker");
    let fetched = run(
        &c,
        Request::Get {
            room: "room".into(),
            recipient: "parent".into(),
            message_id: "blocker".into(),
        },
    )
    .await
    .unwrap();
    assert_eq!(fetched["event"]["message"]["kind"], "blocker");
    assert_eq!(fetched["cursor_unchanged"], true);
    assert_eq!(
        read(&c, "room", "parent", 8, 8, 6000).unwrap()["events"][0]["message_id"],
        "blocker"
    );
}
