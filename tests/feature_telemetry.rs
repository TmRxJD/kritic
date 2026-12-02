//! Exercise the actual MCP dispatch boundary, including errors before method entry.
mod support;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

struct OwnedChild(std::process::Child);
impl std::ops::Deref for OwnedChild {
    type Target = std::process::Child;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
impl std::ops::DerefMut for OwnedChild {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}
impl Drop for OwnedChild {
    fn drop(&mut self) {
        if !matches!(self.0.try_wait(), Ok(Some(_))) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

#[test]
fn mcp_feature_boundary_records_success_bad_arguments_and_unknown_tools() {
    let dir = tempfile::tempdir().unwrap();
    support::companion_home(dir.path());
    let config = dir.path().join("kritic.toml");
    std::fs::write(&config, "").unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_kritic"));
    command
        .arg("serve")
        .env("KRITIC_HOME", dir.path())
        .env("KRITIC_CONFIG", config)
        .env("KRITIC_BACKEND", "off")
        .env("KRITIC_KEV_BACKEND", "off")
        .env("KRITIC_TELEMETRY_LEVEL", "stages")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(std::fs::File::create(dir.path().join("stderr.log")).unwrap());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    let mut child = OwnedChild(command.spawn().unwrap());
    let mut input = child.stdin.take().unwrap();
    let output = child.stdout.take().unwrap();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(output).lines().map_while(Result::ok) {
            if let Ok(v) = serde_json::from_str::<Value>(&line)
                && tx.send(v).is_err()
            {
                break;
            }
        }
    });
    let mut call = |request: Value| {
        writeln!(input, "{request}").unwrap();
        input.flush().unwrap();
        if request.get("id").is_none() {
            return Value::Null;
        }
        let deadline = std::time::Instant::now() + Duration::from_secs(15);
        loop {
            let response = rx
                .recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()))
                .unwrap_or_else(|error| {
                    panic!(
                        "MCP response {error}: {}",
                        std::fs::read_to_string(dir.path().join("stderr.log")).unwrap()
                    )
                });
            if response["id"] == request["id"] {
                break response;
            }
        }
    };
    let init = call(
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{
        "protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"codex-test","version":"1"}}}),
    );
    assert!(init.get("error").is_none());
    call(json!({"jsonrpc":"2.0","method":"notifications/initialized"}));
    call(
        json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"missing_feature","arguments":{"secret":"PRIVATE_SENTINEL"}}}),
    );
    let invalid = call(
        json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"contract_critic","arguments":{"base_dir":42}}}),
    );
    assert!(invalid["result"]["isError"] == true || invalid.get("error").is_some());
    let result = call(
        json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"artifact_validate","arguments":{"content":"{}","kind":"json","use_model":false}}}),
    );
    assert!(result.get("error").is_none());
    drop(input);
    let started = std::time::Instant::now();
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            assert!(status.success());
            break;
        }
        if started.elapsed() > Duration::from_secs(10) {
            let _ = child.kill();
            panic!("MCP child did not shut down");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let mut rows = Vec::new();
    for entry in std::fs::read_dir(dir.path().join("logs/features"))
        .unwrap()
        .flatten()
    {
        let body = std::fs::read_to_string(entry.path()).unwrap();
        assert!(!body.contains("PRIVATE_SENTINEL"));
        rows.extend(
            body.lines()
                .map(|line| serde_json::from_str::<Value>(line).unwrap()),
        );
    }
    for (feature, outcome) in [
        ("unknown_tool", "protocol_error"),
        ("contract_critic", "tool_error"),
        ("artifact_validate", "success"),
    ] {
        assert!(
            rows.iter().any(|r| r["surface"] == "mcp"
                && r["feature"] == feature
                && r["phase"] == "end"
                && r["outcome"] == outcome),
            "missing {feature}/{outcome}"
        );
    }
}
