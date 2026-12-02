//! Real CLI/ACS protocol fixtures; no models, user facts or effectful execution.
mod support;
use clap::Parser;
use kritic::{
    cli::Cli,
    pipeline::{context::digest, intake::VERSION},
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    process::Output,
};

fn retained_root() -> PathBuf {
    let root = std::env::var_os("KRITIC_TEST_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("kritic-pipeline");
    std::fs::create_dir_all(&root).unwrap();
    tempfile::Builder::new()
        .prefix("cli-")
        .tempdir_in(root)
        .unwrap()
        .keep()
}
fn write(path: &Path, value: &Value) {
    std::fs::write(path, serde_json::to_vec_pretty(value).unwrap()).unwrap();
}

fn invoke(root: &Path, args: &[&str]) -> Output {
    kritic::proc::hidden_command(env!("CARGO_BIN_EXE_kritic"))
        .args(args)
        .env("KRITIC_HOME", root.join("home"))
        .env("KRITIC_RUNS_DIR", root.join("runs"))
        .env("KRITIC_BACKEND", "off")
        .env("KRITIC_TELEMETRY_ENABLED", "false")
        .output()
        .unwrap()
}
fn packet(output: &Output) -> Value {
    serde_json::from_slice(&output.stdout).unwrap_or_else(|e| {
        panic!(
            "{e}: stderr={} stdout={}",
            String::from_utf8_lossy(&output.stderr),
            String::from_utf8_lossy(&output.stdout)
        )
    })
}

fn fixture(root: &Path) -> PathBuf {
    let home = root.join("home");
    let repo = root.join("repo");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(repo.join(".kritic")).unwrap();
    std::fs::create_dir_all(repo.join("src")).unwrap();
    support::companion_home(&home);
    std::fs::write(repo.join(".kritic/ungrep.toml"),"version=1\ncorpus=[\"src\"]\n[[layers]]\nid=\"domain\"\npaths=[\"src/lib.rs\"]\n[[resources]]\nid=\"inventory\"\nlabel=\"inventory state\"\nconcept=\"persistence\"\nstate_types=[\"crate::Inventory\"]\nallowed_layers=[\"domain\"]\n").unwrap();
    std::fs::write(repo.join("src/lib.rs"),"pub struct Inventory { saved:u32 }\nimpl Inventory {pub fn save(&mut self){self.saved=1;} pub fn update(&mut self){self.saved=2;} pub fn clear(&mut self){self.saved=0;} pub fn reset(&mut self){self.saved=3;}}\n").unwrap();
    research_plan(&repo, &home);
    repo
}

fn research_plan(repo: &Path, home: &Path) {
    support::research_plan(
        repo,
        home,
        BTreeMap::from([(
            "src/lib.rs".into(),
            digest(&std::fs::read(repo.join("src/lib.rs")).unwrap()),
        )]),
        ".kritic/research.json",
    );
}

fn request(repo: &Path, id: &str) -> Value {
    json!({"api_version":VERSION,"action":"submit","job_id":id,"source":{"original_prompt":"Inspect inventory ownership with source evidence","authority_ref":"fixture:user-1"},"interpretation":{"goal":"Inspect inventory ownership","scope":{"cwd":repo,"read":[repo],"write":[]},"constraints":["No effects"],"completion_criteria":["Relevant context and its gaps are inspectable"],"requested_capabilities":["read"]},"input_revision":"fixture-1","policy_ref":"fixture-policy"})
}

#[test]
fn grammar_preserves_job_mailbox_and_rejects_unknown_pipeline_flags() {
    for args in [
        vec!["kritic", "job", "--schema"],
        vec!["kritic", "mailbox", "--schema"],
        vec!["kritic", "pipeline", "schema"],
        vec!["kritic", "pipeline", "inspect", "a"],
    ] {
        assert!(Cli::try_parse_from(args).is_ok());
    }
    assert!(
        Cli::try_parse_from(["kritic", "pipeline", "submit", "--request", "a", "--force"]).is_err()
    );
    assert!(Cli::try_parse_from(["kritic", "pipeline", "fork", "a"]).is_err());
}

#[test]
fn real_acs_context_is_required_reused_and_invalidated_without_dispatch() {
    let root = retained_root();
    let repo = fixture(&root);
    let home = root.join("home");
    let analysis = invoke(&root, &["ungrep", "--base-dir", repo.to_str().unwrap()]);
    assert!(
        analysis.status.success(),
        "{}",
        String::from_utf8_lossy(&analysis.stderr)
    );
    let analysis_packet = packet(&analysis);
    let selected = analysis_packet["compartments"]
        .as_array()
        .and_then(|items| {
            items.iter().find(|item| {
                item["beliefs"]
                    .as_array()
                    .is_some_and(|beliefs| !beliefs.is_empty())
            })
        })
        .and_then(|item| item["id"].as_str())
        .expect("real extractor must expose a compartment")
        .to_owned();
    let policy = json!({"version":1,"policy_ref":"fixture-policy","authority_ref":"fixture:user-1","original_prompt_sha256":digest(b"Inspect inventory ownership with source evidence"),"root":repo,"compartments":[selected],"context_max_bytes":16000,"contracts":[],"known_failures":[],"unknowns":["Fixture architecture evidence does not establish runtime correctness"]});
    write(&home.join("pipeline-policy.json"), &policy);
    let path = root.join("request.json");
    write(&path, &request(&repo, "source-bound"));
    let first = invoke(
        &root,
        &["pipeline", "submit", "--request", path.to_str().unwrap()],
    );
    let first_packet = packet(&first);
    assert_eq!(
        first.status.code(),
        Some(5),
        "{}",
        first_packet["data"]["projection"]
    );
    assert_eq!(
        first_packet["data"]["projection"]["stage"], "authorize_plan",
        "{}",
        first_packet["data"]["projection"]
    );
    assert_eq!(
        first_packet["data"]["projection"]["execution_started"],
        false
    );
    assert_eq!(first_packet["data"]["projection"]["goal_verified"], false);
    let context = &first_packet["data"]["context_receipt"];
    assert!(
        !context["packet"]["supporting_observations"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_eq!(context["active_compartments"], json!([selected]));
    assert!(context["dependency_pins"].as_array().unwrap().len() > 3);
    let second = packet(&invoke(
        &root,
        &["pipeline", "submit", "--request", path.to_str().unwrap()],
    ));
    assert_eq!(second["data"]["reused"], true);
    assert_eq!(first_packet["data"]["head"], second["data"]["head"]);
    std::fs::write(
        repo.join("src/lib.rs"),
        "pub struct Inventory {changed:u32}\n",
    )
    .unwrap();
    write(&path, &request(&repo, "changed-source"));
    let changed = packet(&invoke(
        &root,
        &["pipeline", "submit", "--request", path.to_str().unwrap()],
    ));
    assert_eq!(changed["data"]["projection"]["stage"], "context");
    assert!(
        changed["data"]["projection"]["error"]
            .as_str()
            .unwrap()
            .contains("stale")
    );
    assert!(changed["data"]["context_receipt"].is_null());
    let historical = packet(&invoke(
        &root,
        &["pipeline", "project", "source-bound", "--through", "3"],
    ));
    assert_eq!(
        historical["data"]["projection"]["completed"],
        json!(["intake"])
    );
    assert_eq!(historical["data"]["projection"]["goal_verified"], false);
}

#[test]
fn malformed_cli_input_returns_one_machine_error_without_context_bootstrap() {
    let root = retained_root();
    let path = root.join("bad.json");
    std::fs::write(&path, "{\"api_version\":\"future\"}").unwrap();
    let output = invoke(
        &root,
        &["pipeline", "validate", "--request", path.to_str().unwrap()],
    );
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(packet(&output)["error"]["code"], "unsupported_version");
    assert!(!root.join("runs/jobs").exists());
}

#[test]
fn malformed_cli_submit_retains_sanitized_intake_and_refuses_other_actions() {
    let root = retained_root();
    let path = root.join("bad-submit.json");
    let sentinel = "fixture-private-sentinel-7f91";
    let mut field = request(&root, "rejected-field");
    field["source"][sentinel] = json!("untrusted field");
    let mut capability = request(&root, "rejected-capability");
    capability["interpretation"]["requested_capabilities"] = json!([sentinel]);
    let observation = json!({"api_version":VERSION,"action":"status","job_id":"must-not-observe"});
    for (index, value) in [field, capability, observation].iter().enumerate() {
        let raw = serde_json::to_vec(value).unwrap();
        std::fs::write(&path, &raw).unwrap();
        let output = invoke(
            &root,
            &["pipeline", "submit", "--request", path.to_str().unwrap()],
        );
        assert_eq!(output.status.code(), Some(2));
        assert!(!String::from_utf8_lossy(&output.stdout).contains(sentinel));
        let result = packet(&output);
        let retained = std::fs::read_to_string(
            result["error"]["retained_rejection"]
                .as_str()
                .expect("CLI submit rejection must be durable"),
        )
        .unwrap();
        assert!(!retained.contains(sentinel));
        assert!(!retained.contains("Inspect inventory ownership with source evidence"));
        let receipt: Value = serde_json::from_str(&retained).unwrap();
        assert_eq!(receipt["source_sha256"], digest(&raw));
        assert_eq!(receipt["diagnostic"]["code"], "invalid_request");
        if index < 2 {
            assert_eq!(receipt["diagnostic"]["category"], "data");
            assert!(receipt["diagnostic"]["location"]["line"].is_number());
        } else {
            assert!(
                result["error"]["message"]
                    .as_str()
                    .unwrap()
                    .contains("submit requires action=submit")
            );
        }
    }
    assert!(!root.join("runs/jobs/must-not-observe").exists());
}

fn durable_request(root: &Path, request: &Value) -> Output {
    use std::io::Write;
    use std::process::Stdio;
    let mut child = kritic::proc::hidden_command(env!("CARGO_BIN_EXE_kritic"))
        .arg("job")
        .env("KRITIC_HOME", root.join("home"))
        .env("KRITIC_RUNS_DIR", root.join("runs"))
        .env("KRITIC_BACKEND", "off")
        .env("KRITIC_TELEMETRY_ENABLED", "false")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(request.to_string().as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

#[test]
fn pipeline_namespaces_do_not_poison_real_durable_job_admission() {
    let root = retained_root();
    fixture(&root);
    let request_path = root.join("request.json");
    write(
        &request_path,
        &request(&root.join("repo"), "legacy-pipeline"),
    );
    let submitted = packet(&invoke(
        &root,
        &[
            "pipeline",
            "submit",
            "--request",
            request_path.to_str().unwrap(),
        ],
    ));
    assert_eq!(submitted["ok"], true, "{submitted}");
    assert!(!root.join("runs/jobs").exists());
    let current = root.join("runs/pipelines/legacy-pipeline/journal.json");
    let legacy = root.join("runs/jobs/legacy-pipeline/pipeline");
    std::fs::create_dir_all(&legacy).unwrap();
    // Copy retained bytes to simulate the old layout without removing evidence.
    std::fs::copy(&current, legacy.join("journal.json")).unwrap();
    let original = std::fs::read(legacy.join("journal.json")).unwrap();
    let python = support::python();
    write(
        &root.join("home/execution.json"),
        &json!({"version":1,"enabled":true,"allowed_roots":[root],"allowed_programs":[python],"max_active_jobs":2}),
    );
    let plan = json!({"job_id":"ordinary-job","goal":"Verify namespace compatibility","authorization":"Isolated fixture","input_revision":"fixture-v1","completion_criteria":["Command prints namespace-ok"],"batch":{"commands":[{"id":"once","program":python,"args":["-c","print('namespace-ok')"],"cwd":root}],"timeout_s":5,"max_output_chars":400}});
    let output = durable_request(&root, &json!({"action":"submit","plan":plan}));
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let mut result = packet(&output);
    if result["terminal"] != true {
        result = packet(&durable_request(
            &root,
            &json!({"action":"wait","job_id":"ordinary-job","after":result["cursor"],"wait_ms":30000}),
        ));
    }
    assert_eq!(result["status"], "succeeded", "{result}");
    assert_eq!(
        result["commands"][0]["stdout"].as_str().unwrap().trim_end(),
        "namespace-ok"
    );
    assert_eq!(
        std::fs::read(legacy.join("journal.json")).unwrap(),
        original
    );
    let mut conflicting = plan.clone();
    conflicting["job_id"] = json!("legacy-pipeline");
    assert!(
        !durable_request(&root, &json!({"action":"submit","plan":conflicting}))
            .status
            .success()
    );
    let corrupt = root.join("runs/jobs/corrupt-backend");
    std::fs::create_dir_all(&corrupt).unwrap();
    std::fs::write(corrupt.join("admission.json"), "{}").unwrap();
    let mut another = plan.clone();
    another["job_id"] = json!("blocked-job");
    let blocked = durable_request(&root, &json!({"action":"submit","plan":another}));
    assert!(!blocked.status.success());
    assert!(String::from_utf8_lossy(&blocked.stderr).contains("state.json"));
    assert!(!root.join("runs/jobs/blocked-job").exists());
}
