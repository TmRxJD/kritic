//! Real CLI executions against pinned operations and mandatory typed memory.
mod support;
use kritic::pipeline::{context::digest, intake::VERSION};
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

struct Fixture {
    root: PathBuf,
    repo: PathBuf,
    request: PathBuf,
    policy: Value,
    plan: Value,
}
impl Fixture {
    fn new() -> Self {
        let root = retained_root();
        let repo = fixture(&root);
        let home = root.join("home");
        let analyzed = packet(&invoke(
            &root,
            &["ungrep", "--base-dir", repo.to_str().unwrap()],
        ));
        let selected = analyzed["compartments"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["beliefs"].as_array().is_some_and(|v| !v.is_empty()))
            .unwrap()["id"]
            .clone();
        write(
            &repo.join(".kritic/ungrep-memory-policy.json"),
            &json!({"schema_revision":1,"capture_enabled":true,"project":"fixture","allowed_scopes":["task"],"authority_sources":[]}),
        );
        let memory = json!({"base_dir":repo,"scope":"task","compartments":[selected],"seeds":[],"current_preconditions":[],"max_records":32,"max_examined":8192,"max_depth":4,"max_bytes":64000});
        let activated = kritic::ungrep::memory_context::execute(
            &serde_json::from_value(memory.clone()).unwrap(),
        )
        .unwrap();
        let python = support::python();
        let gate = root.join("gate.py");
        std::fs::write(&gate,"import sys,json\nx=json.load(sys.stdin)\nprint(json.dumps({'allowed':True,'binding_sha256':x['binding_sha256']}))\n").unwrap();
        write(
            &home.join("execution.json"),
            &json!({"version":1,"enabled":true,"allowed_roots":[repo],"allowed_programs":[python],"max_active_jobs":1}),
        );
        let mut source = request(&repo, "pipeline-run");
        source["interpretation"]["goal"] = json!("Inspect inventory ownership");
        source["interpretation"]["requested_capabilities"] = json!(["read", "command"]);
        source["interpretation"]["completion_criteria"] = json!(["Exact fixture output"]);
        source["interpretation"]["constraints"] =
            json!(["Cooperative fixture gate tests binding protocol only"]);
        let plan = json!({"version":1,"original_prompt_sha256":digest(b"Inspect inventory ownership with source evidence"),"input_revision":"fixture-1","context_snapshot":analyzed["snapshot"],"memory_sha256":activated.memory_sha256,"job":{"job_id":"backend-run","goal":"Inspect inventory ownership","authorization":"caller proposal","input_revision":"fixture-1","completion_criteria":["Exact fixture output"],"batch":{"commands":[{"id":"emit","program":python,"args":["-I","-B","-c","import sys;sys.stdout.write('verified')"],"cwd":repo}],"timeout_s":15}},"criteria":[{"kind":"stdout_sha256","description":"Exact fixture output","command_id":"emit","sha256":digest(b"verified")}]});
        let planpath = root.join("plan.json");
        write(&planpath, &plan);
        let policy = json!({"version":1,"policy_ref":"fixture-policy","authority_ref":"fixture:user-1","original_prompt_sha256":digest(b"Inspect inventory ownership with source evidence"),"root":repo,"compartments":[selected],"context_max_bytes":16000,"contracts":[],"known_failures":[],"unknowns":[],"execution":{"plan":{"path":planpath,"sha256":digest(&std::fs::read(root.join("plan.json")).unwrap())},"memory":memory,"required_gates":["fixture_binding"],"gates":[{"name":"fixture_binding","program":{"path":python,"sha256":digest(&std::fs::read(&python).unwrap())},"args":["-I","-B",gate]}]}});
        let request = root.join("request.json");
        write(&request, &source);
        write(&home.join("pipeline-policy.json"), &policy);
        Self {
            root,
            repo,
            request,
            policy,
            plan,
        }
    }
    fn configure(&mut self) {
        write(&self.root.join("plan.json"), &self.plan);
        self.policy["execution"]["plan"]["sha256"] =
            json!(digest(&std::fs::read(self.root.join("plan.json")).unwrap()));
        write(&self.root.join("home/pipeline-policy.json"), &self.policy);
    }
    fn submit(&self) -> Value {
        packet(&invoke(
            &self.root,
            &[
                "pipeline",
                "submit",
                "--request",
                self.request.to_str().unwrap(),
            ],
        ))
    }
    fn advance(&self) -> (Output, Value) {
        let out = invoke(
            &self.root,
            &["pipeline", "advance", "pipeline-run", "--wait-ms", "10000"],
        );
        let v = packet(&out);
        (out, v)
    }
    fn journal(&self) -> PathBuf {
        self.root.join("runs/pipelines/pipeline-run/journal.json")
    }
}
#[test]
fn real_cli_pinned_job_verifies_and_publishes_with_restart_safe_observation() {
    let f = Fixture::new();
    let initial = f.submit();
    assert_eq!(initial["ok"], true, "{initial}");
    let (out, done) = f.advance();
    assert_eq!(out.status.code(), Some(0), "{}", done["data"]["projection"]);
    assert_eq!(
        done["data"]["projection"]["state"], "succeeded",
        "{}",
        done["data"]["projection"]
    );
    assert_eq!(done["data"]["projection"]["goal_verified"], true);
    assert!(
        f.root
            .join("runs/pipelines/pipeline-run/report.json")
            .is_file()
    );
    let before = std::fs::read(f.journal()).unwrap();
    let inspect = packet(&invoke(&f.root, &["pipeline", "inspect", "pipeline-run"]));
    assert_eq!(inspect["data"]["projection"]["goal_verified"], true);
    assert_eq!(before, std::fs::read(f.journal()).unwrap());
    let again = f.submit();
    assert_eq!(again["data"]["reused"], true);
    assert_eq!(before, std::fs::read(f.journal()).unwrap());
}
#[test]
fn stale_plan_and_missing_required_gate_do_not_dispatch() {
    for mode in ["plan", "gate", "context"] {
        let mut f = Fixture::new();
        match mode {
            "plan" => f.plan["memory_sha256"] = json!("wrong"),
            "gate" => f.policy["execution"]["required_gates"] = json!(["unavailable_permissions"]),
            _ => {
                std::fs::write(f.repo.join("src/lib.rs"), "pub fn changed(){}\n").unwrap();
            }
        };
        f.configure();
        let v = f.submit();
        assert_eq!(
            v["data"]["projection"]["execution_started"], false,
            "{mode}: {v}"
        );
        assert_eq!(v["data"]["projection"]["terminal"], true);
        assert!(!f.root.join("runs/jobs/backend-run").exists());
    }
}
#[test]
fn exit_zero_does_not_satisfy_wrong_typed_criterion() {
    let mut f = Fixture::new();
    f.plan["criteria"][0]["sha256"] = json!(digest(b"different"));
    f.configure();
    f.submit();
    let (out, v) = f.advance();
    assert_eq!(out.status.code(), Some(5), "{}", v["data"]["projection"]);
    assert_eq!(v["data"]["projection"]["goal_verified"], false);
    assert!(
        v["data"]["projection"]["error"]
            .as_str()
            .unwrap()
            .contains("criterion_unmet")
    );
    assert!(
        !f.root
            .join("runs/pipelines/pipeline-run/report.json")
            .exists()
    );
}
#[test]
fn changed_policy_during_reconnect_cannot_readmit_or_replay() {
    let f = Fixture::new();
    f.submit();
    let mut policy = f.policy.clone();
    policy["unknowns"] = json!(["changed policy"]);
    write(&f.root.join("home/pipeline-policy.json"), &policy);
    let (out, v) = f.advance();
    assert_eq!(out.status.code(), Some(5), "{}", v["data"]["projection"]);
    assert!(
        v["data"]["projection"]["error"]
            .as_str()
            .unwrap()
            .contains("stale")
    );
    assert!(
        f.root
            .join("runs/pipelines/pipeline-run/intent.json")
            .exists()
    );
}
#[test]
fn gate_denial_at_launch_has_no_command_effects() {
    let f = Fixture::new();
    std::fs::write(f.root.join("gate.py"),"import sys,json\nx=json.load(sys.stdin)\nprint(json.dumps({'allowed':False,'binding_sha256':x['binding_sha256']}))\n").unwrap();
    f.submit();
    let (out, v) = f.advance();
    assert_eq!(out.status.code(), Some(5), "{}", v["data"]["projection"]);
    assert_eq!(v["data"]["projection"]["goal_verified"], false);
    assert!(
        !f.root
            .join("runs/jobs/backend-run/batch/launches.json")
            .exists()
    );
}

#[test]
fn project_capture_remembers_verified_outcome_and_failed_criterion() {
    for good in [true, false] {
        let mut f = Fixture::new();
        f.policy["execution"]["capture_outcomes"] = json!(true);
        let mut q: Value = serde_json::from_slice(&std::fs::read(&f.request).unwrap()).unwrap();
        q["interpretation"]["scope"]["write"] = json!([f.repo.join(".kritic")]);
        write(&f.request, &q);
        if !good {
            f.plan["criteria"][0]["sha256"] = json!(digest(b"wrong"));
        }
        f.configure();
        f.submit();
        let (_, v) = f.advance();
        let query = serde_json::from_value(f.policy["execution"]["memory"].clone()).unwrap();
        let memory = kritic::ungrep::memory_context::execute(&query).unwrap();
        assert_eq!(memory.records.len(), 1, "{}", v["data"]["projection"]);
        let value = serde_json::to_value(&memory).unwrap();
        assert_eq!(
            value["records"][0]["record"]["content"]["outcome"],
            if good {
                "goal_verified"
            } else {
                "criterion_failed"
            }
        );
    }
}
#[test]
fn conflicting_backend_id_and_tampered_intent_never_dispatch_again() {
    let f = Fixture::new();
    let backend = f.root.join("runs/jobs/backend-run");
    std::fs::create_dir_all(&backend).unwrap();
    let v = f.submit();
    assert!(
        v["data"]["projection"]["error"]
            .as_str()
            .unwrap()
            .contains("job_id_conflict")
    );
    assert!(!backend.join("claim.json").exists());
    let f = Fixture::new();
    f.submit();
    let p = f.root.join("runs/pipelines/pipeline-run/intent.json");
    let mut i: Value = serde_json::from_slice(&std::fs::read(&p).unwrap()).unwrap();
    i["job"]["goal"] = json!("tampered");
    write(&p, &i);
    let (out, v) = f.advance();
    assert_eq!(out.status.code(), Some(2), "{}", v["data"]["projection"]);
    assert!(
        v["error"]["message"]
            .as_str()
            .unwrap()
            .contains("intent_integrity")
    );
}
#[test]
fn cancelled_job_and_retained_unknown_state_never_verify_or_replay() {
    let mut f = Fixture::new();
    enable_capture(&mut f);
    f.plan["job"]["batch"]["commands"][0]["args"] =
        json!(["-I", "-B", "-c", "import time;time.sleep(4)"]);
    f.configure();
    f.submit();
    let out = invoke(&f.root, &["pipeline", "cancel", "pipeline-run"]);
    assert_eq!(packet(&out)["ok"], true);
    let (_, v) = f.advance();
    assert_eq!(
        v["data"]["projection"]["goal_verified"], false,
        "{}",
        v["data"]["projection"]
    );
    let mut f = Fixture::new();
    enable_capture(&mut f);
    f.configure();
    f.submit();
    let backend = f.root.join("runs/jobs/backend-run");
    // Observe actual finite completion through the backend CLI, without finalizing pipeline.
    let mut child = kritic::proc::hidden_command(env!("CARGO_BIN_EXE_kritic"))
        .arg("job")
        .env("KRITIC_HOME", f.root.join("home"))
        .env("KRITIC_RUNS_DIR", f.root.join("runs"))
        .env("KRITIC_BACKEND", "off")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    use std::io::Write;
    child
        .stdin
        .take()
        .unwrap()
        .write_all(br#"{"action":"status","job_id":"backend-run"}"#)
        .unwrap();
    let o = child.wait_with_output().unwrap();
    let state: Value = serde_json::from_slice(&o.stdout).unwrap();
    // Retain the real receipt after bounded Wait, then inject a recovered unknown mirror.
    if !backend.join("receipt.json").exists() {
        let cfg = kritic::config::Config {
            home: f.root.join("home"),
            runs_dir: f.root.join("runs"),
            ..kritic::config::Config::load()
        };
        tokio::runtime::Runtime::new()
            .unwrap()
            .block_on(kritic::jobs::run(
                &cfg,
                kritic::jobs::Request::Wait {
                    job_id: "backend-run".into(),
                    after: state["cursor"].as_str().unwrap().into(),
                    wait_ms: 10000,
                },
            ))
            .unwrap();
    }
    std::fs::rename(
        backend.join("receipt.json"),
        backend.join("receipt.withheld.json"),
    )
    .unwrap();
    write(
        &backend.join("state.json"),
        &json!({"status":"outcome_unknown","error":"fixture retained uncertain worker outcome"}),
    );
    let before = std::fs::read(backend.join("claim.json")).unwrap();
    let (_, v) = f.advance();
    assert_eq!(
        v["data"]["projection"]["goal_verified"], false,
        "{}",
        v["data"]["projection"]
    );
    assert!(
        v["data"]["projection"]["error"]
            .as_str()
            .unwrap()
            .contains("outcome_unknown")
    );
    assert_eq!(before, std::fs::read(backend.join("claim.json")).unwrap());
}
#[test]
#[ignore = "Requires explicitly configured current live worker authority; executed during governed adapter qualification"]
fn live_installed_native_gates_qualify_actual_bound_launch() {
    let proof = std::env::var("KRITIC_PIPELINE_NATIVE_GATES")
        .expect("explicit live native gates evidence file");
    let gates: Value = serde_json::from_slice(&std::fs::read(proof).unwrap()).unwrap();
    let mut f = Fixture::new();
    second_command(&mut f);
    f.policy["execution"]["gates"] = gates.clone();
    f.policy["execution"]["required_gates"] = json!(["ownership", "updates", "resources"]);
    f.configure();
    f.submit();
    let (out, v) = f.advance();
    assert_eq!(out.status.code(), Some(0), "{}", v["data"]["projection"]);
    assert_eq!(v["data"]["projection"]["goal_verified"], true);
    let receipt: Value = serde_json::from_slice(
        &std::fs::read(f.root.join("runs/pipelines/pipeline-run/launch-gates.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(receipt["receipts"].as_array().unwrap().len(), 3);
    let backend = backend_receipt(&f);
    for child in backend["commands"].as_array().unwrap() {
        assert_eq!(child["process_started"], true);
        let pin = &child["launch_gate"];
        let raw = std::fs::read(pin["path"].as_str().unwrap()).unwrap();
        assert_eq!(pin["sha256"], digest(&raw));
        let value: Value = serde_json::from_slice(&raw).unwrap();
        assert_eq!(value["receipts"].as_array().unwrap().len(), 3);
        let reports = value["receipts"][1]["receipt"]["reports"].as_array();
        if let Some(reports) = reports {
            assert_eq!(reports.len(), 1);
        }
    }
    let mut f = Fixture::new();
    f.policy["execution"]["gates"] = gates;
    f.policy["execution"]["required_gates"] = json!(["ownership", "updates", "resources"]);
    f.policy["execution"]["gates"][0]["native"]["generation"] = json!(999999);
    f.configure();
    f.submit();
    let (_, v) = f.advance();
    assert_eq!(v["data"]["projection"]["goal_verified"], false);
    assert!(
        v["data"]["projection"]["error"]
            .as_str()
            .unwrap()
            .contains("ownership_denied"),
        "{}",
        v["data"]["projection"]
    );
}

#[test]
fn terminal_receipt_tampering_is_visible_on_read_only_inspection() {
    let f = Fixture::new();
    f.submit();
    let (_, v) = f.advance();
    assert_eq!(
        v["data"]["projection"]["state"], "succeeded",
        "{}",
        v["data"]["projection"]
    );
    let path = f.root.join("runs/jobs/backend-run/receipt.json");
    let mut receipt: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    receipt["job_status"] = json!("failed");
    write(&path, &receipt);
    let out = invoke(&f.root, &["pipeline", "inspect", "pipeline-run"]);
    let v = packet(&out);
    assert_eq!(out.status.code(), Some(2));
    assert!(
        v["error"]["message"]
            .as_str()
            .unwrap()
            .contains("journal_integrity")
    );
}

fn second_command(f: &mut Fixture) {
    let mut second = f.plan["job"]["batch"]["commands"][0].clone();
    second["id"] = json!("second");
    second["depends_on"] = json!(["emit"]);
    f.plan["job"]["batch"]["commands"]
        .as_array_mut()
        .unwrap()
        .push(second);
}
fn backend_snapshot(f: &Fixture) -> Value {
    let cfg = kritic::config::Config {
        home: f.root.join("home"),
        runs_dir: f.root.join("runs"),
        ..kritic::config::Config::load()
    };
    tokio::runtime::Runtime::new()
        .unwrap()
        .block_on(kritic::jobs::run(
            &cfg,
            kritic::jobs::Request::Status {
                job_id: "backend-run".into(),
            },
        ))
        .unwrap()
}
fn backend_receipt(f: &Fixture) -> Value {
    serde_json::from_slice(
        &std::fs::read(f.root.join("runs/jobs/backend-run/receipt.json")).unwrap(),
    )
    .unwrap()
}
#[test]
fn multiple_commands_receive_exact_independent_pre_spawn_gates() {
    let mut f = Fixture::new();
    second_command(&mut f);
    f.configure();
    assert_eq!(f.submit()["ok"], true);
    let (_, done) = f.advance();
    assert_eq!(done["data"]["projection"]["state"], "succeeded", "{done}");
    let receipt = backend_receipt(&f);
    let mut bindings = Vec::new();
    for (n, id) in ["emit", "second"].iter().enumerate() {
        let pin = &receipt["commands"][n]["launch_gate"];
        let path = Path::new(pin["path"].as_str().unwrap());
        let raw = std::fs::read(path).unwrap();
        assert_eq!(pin["sha256"], digest(&raw));
        let v: Value = serde_json::from_slice(&raw).unwrap();
        assert_eq!(v["binding"]["child"]["id"], *id);
        assert_eq!(
            v["binding"]["child"]["args"],
            f.plan["job"]["batch"]["commands"][n]["args"]
        );
        assert_eq!(
            Path::new(v["binding"]["child"]["cwd"].as_str().unwrap()),
            std::fs::canonicalize(
                f.plan["job"]["batch"]["commands"][n]["cwd"]
                    .as_str()
                    .unwrap()
            )
            .unwrap()
        );
        assert_eq!(v["binding"]["phase"], "child_launch");
        assert_eq!(v["receipts"].as_array().unwrap().len(), 1);
        bindings.push(v["binding"]["binding_sha256"].clone());
    }
    assert_ne!(bindings[0], bindings[1]);
    let before = std::fs::read(f.journal()).unwrap();
    assert_eq!(f.advance().1["data"]["projection"]["state"], "succeeded");
    assert_eq!(before, std::fs::read(f.journal()).unwrap());
}
#[test]
fn live_authority_and_control_drift_between_children_refuses_only_unstarted_effects() {
    for mode in ["authority", "controls"] {
        let mut f = Fixture::new();
        second_command(&mut f);
        let first = f.root.join("first-effect");
        let second = f.root.join("second-effect");
        let profile = f.root.join("home/execution.json");
        let code = format!(
            "from pathlib import Path;import sys;Path({:?}).write_text('once');sys.stdout.write('verified');{}",
            first.to_str().unwrap(),
            if mode == "controls" {
                format!("Path({:?}).write_text('{{}}')", profile.to_str().unwrap())
            } else {
                "pass".into()
            }
        );
        f.plan["job"]["batch"]["commands"][0]["args"][3] = json!(code);
        f.plan["job"]["batch"]["commands"][1]["args"][3] = json!(format!(
            "from pathlib import Path;Path({:?}).write_text('forbidden')",
            second.to_str().unwrap()
        ));
        if mode == "authority" {
            std::fs::write(f.root.join("gate.py"), format!("import sys,json,pathlib\nx=json.load(sys.stdin)\nallow=not pathlib.Path({:?}).exists()\nprint(json.dumps({{'allowed':allow,'binding_sha256':x['binding_sha256']}}))\n",first.to_str().unwrap())).unwrap();
        }
        f.configure();
        assert_eq!(f.submit()["ok"], true);
        let (_, failed) = f.advance();
        assert_eq!(failed["data"]["projection"]["state"], "failed", "{failed}");
        assert_eq!(std::fs::read_to_string(&first).unwrap(), "once");
        assert!(!second.exists());
        let receipt = backend_receipt(&f);
        assert_eq!(receipt["commands"][0]["status"], "succeeded");
        assert_eq!(receipt["commands"][1]["status"], "failed");
        assert!(
            receipt["commands"][1]["error"]
                .as_str()
                .unwrap()
                .contains("command_gate_denied")
        );
        assert!(
            f.root
                .join("runs/jobs/backend-run/batch/second/launch-denied.json")
                .exists()
        );
        let counts = backend_snapshot(&f);
        assert_eq!(counts["claimed_commands"], 2);
        assert_eq!(counts["known_spawned_commands"], 1);
        assert_eq!(counts["denied_before_spawn_commands"], 1);
        assert_eq!(counts["unknown_spawn_commands"], 0);

        f.advance();
        assert_eq!(std::fs::read_to_string(&first).unwrap(), "once");
        assert!(!second.exists());
    }
}
#[test]
fn cancellation_arriving_during_child_admission_prevents_spawn() {
    let mut f = Fixture::new();
    second_command(&mut f);
    let marker = f.root.join("forbidden-effect");
    f.plan["job"]["batch"]["commands"][1]["args"][3] = json!(format!(
        "from pathlib import Path;Path({:?}).write_text('forbidden')",
        marker.to_str().unwrap()
    ));
    std::fs::write(f.root.join("gate.py"), "import sys,json,pathlib\nx=json.load(sys.stdin)\nif x.get('child',{}).get('id')=='second': pathlib.Path(x['child']['evidence_dir']).parents[1].joinpath('cancel.json').write_text('{}')\nprint(json.dumps({'allowed':True,'binding_sha256':x['binding_sha256']}))\n").unwrap();
    f.configure();
    assert_eq!(f.submit()["ok"], true);
    let (_, done) = f.advance();
    assert_ne!(done["data"]["projection"]["state"], "succeeded", "{done}");
    assert!(!marker.exists());
    let receipt = backend_receipt(&f);
    assert_eq!(receipt["job_status"], "cancelled");
    assert_eq!(receipt["commands"][0]["status"], "succeeded");
    assert!(
        receipt["commands"][1]["error"]
            .as_str()
            .unwrap()
            .contains("during gate")
    );
    f.advance();
    assert!(!marker.exists());
}
#[test]
fn multi_command_unknown_recovery_never_replays_completed_effects() {
    let mut f = Fixture::new();
    second_command(&mut f);
    for (n, name) in ["first-effect", "second-effect"].iter().enumerate() {
        f.plan["job"]["batch"]["commands"][n]["args"][3] = json!(format!(
            "from pathlib import Path;import sys;p=Path({:?});p.write_text((p.read_text() if p.exists() else '')+'once');sys.stdout.write('verified')",
            f.root.join(name).to_str().unwrap()
        ));
    }
    f.configure();
    assert_eq!(f.submit()["ok"], true);
    assert_eq!(backend_snapshot_after_completion(&f)["status"], "succeeded");
    let backend = f.root.join("runs/jobs/backend-run");
    std::fs::rename(
        backend.join("receipt.json"),
        backend.join("receipt.withheld.json"),
    )
    .unwrap();
    write(
        &backend.join("state.json"),
        &json!({"status":"outcome_unknown","error":"fixture interrupted after effect; terminal receipt unavailable"}),
    );
    for _ in 0..2 {
        f.advance();
    }
    for name in ["first-effect", "second-effect"] {
        assert_eq!(std::fs::read_to_string(f.root.join(name)).unwrap(), "once");
    }
    assert_eq!(backend_snapshot(&f)["status"], "outcome_unknown");
    assert!(backend.join("claim.json").exists());
}
fn backend_snapshot_after_completion(f: &Fixture) -> Value {
    let cfg = kritic::config::Config {
        home: f.root.join("home"),
        runs_dir: f.root.join("runs"),
        ..kritic::config::Config::load()
    };
    let rt = tokio::runtime::Runtime::new().unwrap();
    let status = backend_snapshot(f);
    if status["terminal"] == true {
        return status;
    }
    rt.block_on(kritic::jobs::run(
        &cfg,
        kritic::jobs::Request::Wait {
            job_id: "backend-run".into(),
            after: status["cursor"].as_str().unwrap().into(),
            wait_ms: 10000,
        },
    ))
    .unwrap()
}
#[test]
fn child_gate_receipt_tamper_blocks_readonly_success_claim() {
    for field in ["bytes", "binding", "missing"] {
        let mut f = Fixture::new();
        second_command(&mut f);
        f.configure();
        assert_eq!(f.submit()["ok"], true);
        assert_eq!(f.advance().1["data"]["projection"]["state"], "succeeded");
        let path = f
            .root
            .join("runs/jobs/backend-run/batch/second/launch-gate.json");
        let mut v: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        if field == "bytes" {
            v["allowed"] = json!(false);
            write(&path, &v);
        } else if field == "binding" {
            v["binding"]["child"]["id"] = json!("emit");
            write(&path, &v);
        } else {
            std::fs::rename(&path, path.with_extension("withheld")).unwrap();
        }
        let observed = packet(&invoke(&f.root, &["pipeline", "inspect", "pipeline-run"]));
        assert_ne!(
            observed["data"]["projection"]["goal_verified"], true,
            "{observed}"
        );
    }
}

fn enable_capture(f: &mut Fixture) {
    f.policy["execution"]["capture_outcomes"] = json!(true);
    let mut q: Value = serde_json::from_slice(&std::fs::read(&f.request).unwrap()).unwrap();
    q["interpretation"]["scope"]["write"] = json!([f.repo.join(".kritic")]);
    write(&f.request, &q);
}
#[test]
fn cancellation_after_policy_drift_still_stops_same_admitted_live_job() {
    let mut f = Fixture::new();
    f.plan["job"]["batch"]["commands"][0]["args"] =
        json!(["-I", "-B", "-c", "import time;time.sleep(4)"]);
    f.configure();
    f.submit();
    let cfg = kritic::config::Config {
        home: f.root.join("home"),
        runs_dir: f.root.join("runs"),
        ..kritic::config::Config::load()
    };
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let status = runtime
        .block_on(kritic::jobs::run(
            &cfg,
            kritic::jobs::Request::Status {
                job_id: "backend-run".into(),
            },
        ))
        .unwrap();
    let waiting = runtime
        .block_on(kritic::jobs::run(
            &cfg,
            kritic::jobs::Request::Wait {
                job_id: "backend-run".into(),
                after: status["cursor"].as_str().unwrap().into(),
                wait_ms: 1000,
            },
        ))
        .unwrap();
    assert_eq!(
        waiting["started_commands"], 1,
        "must prove a live command before policy drift"
    );
    f.policy["unknowns"] = json!(["policy drift must not prevent authorized stopping"]);
    write(&f.root.join("home/pipeline-policy.json"), &f.policy);
    let output = invoke(&f.root, &["pipeline", "cancel", "pipeline-run"]);
    assert_eq!(packet(&output)["ok"], true);
    let (_, v) = f.advance();
    assert_eq!(v["data"]["projection"]["goal_verified"], false);
    assert!(
        v["data"]["projection"]["error"]
            .as_str()
            .unwrap()
            .contains("cancelled"),
        "{}",
        v["data"]["projection"]
    );
}
#[test]
fn durable_checkpoint_recovery_matrix_never_replays_or_duplicates_capture() {
    // Each row is a durable boundary in mod.rs: dispatch, Execute receipt/exit,
    // Verify entry/receipt/exit, then source/outcome/import/capture/report writes
    // and Publish receipt/exit. Unlogged external effects must remain blocked.
    let cases = [
        ("execute", "stage_enter", "before_dispatch"),
        ("execute", "dispatch", "none"),
        ("execute", "invariant", "none"),
        ("execute", "stage_exit", "none"),
        ("verify", "stage_enter", "none"),
        ("verify", "invariant", "none"),
        ("verify", "stage_exit", "none"),
        ("publish", "stage_enter", "before_source"),
        ("publish", "stage_enter", "after_source"),
        ("publish", "stage_enter", "after_outcome"),
        ("publish", "stage_enter", "before_import"),
        ("publish", "stage_enter", "after_import"),
        ("publish", "stage_enter", "after_capture"),
        ("publish", "stage_enter", "after_report"),
        ("publish", "invariant", "none"),
        ("publish", "stage_exit", "none"),
    ];
    for (stage, kind, artifacts) in cases {
        let mut f = Fixture::new();
        enable_capture(&mut f);
        f.configure();
        f.submit();
        let (_, v) = f.advance();
        assert_eq!(
            v["data"]["projection"]["state"], "succeeded",
            "{}",
            v["data"]["projection"]
        );
        let full: Value = serde_json::from_slice(&std::fs::read(f.journal()).unwrap()).unwrap();
        let claim = std::fs::read(f.root.join("runs/jobs/backend-run/claim.json")).unwrap();
        let count = full["events"]
            .as_array()
            .unwrap()
            .iter()
            .position(|e| e["stage"] == stage && e["kind"] == kind)
            .unwrap()
            + 1;
        let mut interrupted = full.clone();
        interrupted["events"]
            .as_array_mut()
            .unwrap()
            .truncate(count);
        write(&f.journal(), &interrupted);
        let dir = f.root.join("runs/pipelines/pipeline-run");
        let early_capture = matches!(stage, "execute" | "verify") && artifacts != "before_dispatch";
        let pre_import = early_capture
            || matches!(
                artifacts,
                "before_source" | "after_source" | "after_outcome" | "before_import"
            );
        if pre_import || artifacts == "after_import" {
            std::fs::rename(
                dir.join("memory-capture.json"),
                dir.join("memory-capture.retained.json"),
            )
            .unwrap();
        }
        if pre_import || matches!(artifacts, "after_import" | "after_capture") {
            std::fs::rename(dir.join("report.json"), dir.join("report.retained.json")).unwrap();
        }
        if pre_import {
            let pointer = f.repo.join(".kritic/ungrep-memory/current.json");
            std::fs::rename(&pointer, pointer.with_file_name("current.retained.json")).unwrap();
        }
        if matches!(
            artifacts,
            "before_source" | "after_source" | "after_outcome"
        ) {
            let path = dir.join("capture-intent-goal_verified.json");
            std::fs::rename(&path, path.with_file_name("capture-intent.retained.json")).unwrap();
        }
        let project_capture = f.repo.join(".kritic/pipeline-memory/pipeline-run");
        if early_capture || artifacts == "before_source" {
            let path = project_capture.join("source.json");
            std::fs::rename(&path, path.with_file_name("source.retained.json")).unwrap();
        }
        if early_capture || matches!(artifacts, "before_source" | "after_source") {
            let path = project_capture.join("goal_verified.json");
            std::fs::rename(&path, path.with_file_name("goal_verified.retained.json")).unwrap();
        }
        for repeat in 0..2 {
            let (output, v) = f.advance();
            if artifacts == "before_dispatch" {
                assert_eq!(output.status.code(), Some(2));
                assert!(
                    v["error"]["message"]
                        .as_str()
                        .unwrap()
                        .contains("reconciliation_required")
                );
            } else {
                assert_eq!(
                    output.status.code(),
                    Some(0),
                    "{stage}/{kind}/{artifacts}/{repeat}: {}",
                    v["data"]["projection"]
                );
                assert_eq!(v["data"]["projection"]["state"], "succeeded");
            }
            assert_eq!(
                claim,
                std::fs::read(f.root.join("runs/jobs/backend-run/claim.json")).unwrap()
            );
        }
        let memory = kritic::ungrep::memory_context::execute(
            &serde_json::from_value(f.policy["execution"]["memory"].clone()).unwrap(),
        )
        .unwrap();
        assert_eq!(memory.records.len(), 1);
        assert_eq!(memory.generation, 1);
    }
}

#[test]
fn immediate_submit_failures_capture_terminal_memory_without_later_advance() {
    for mode in ["gate", "process", "criterion"] {
        let mut f = Fixture::new();
        enable_capture(&mut f);
        f.policy["execution"]["initial_wait_ms"] = json!(10000);
        match mode {
            "gate" => {
                std::fs::write(f.root.join("gate.py"),"import sys,json\nx=json.load(sys.stdin)\nprint(json.dumps({'allowed':False,'binding_sha256':x['binding_sha256']}))\n").unwrap();
            }
            "process" => {
                f.plan["job"]["batch"]["commands"][0]["args"] =
                    json!(["-I", "-B", "-c", "raise SystemExit(7)"])
            }
            _ => f.plan["criteria"][0]["sha256"] = json!(digest(b"wrong")),
        };
        f.configure();
        let v = f.submit();
        assert_eq!(
            v["data"]["projection"]["terminal"], true,
            "{mode}: {}",
            v["data"]["projection"]
        );
        let memory = kritic::ungrep::memory_context::execute(
            &serde_json::from_value(f.policy["execution"]["memory"].clone()).unwrap(),
        )
        .unwrap();
        assert_eq!(memory.records.len(), 1, "{mode}");
        let before = memory.generation;
        f.advance();
        let again = kritic::ungrep::memory_context::execute(
            &serde_json::from_value(f.policy["execution"]["memory"].clone()).unwrap(),
        )
        .unwrap();
        assert_eq!(again.generation, before);
    }
}

#[test]
fn successful_launch_gate_receipt_remains_byte_bound_during_observation() {
    let f = Fixture::new();
    f.submit();
    let (_, v) = f.advance();
    assert_eq!(v["data"]["projection"]["state"], "succeeded");
    let path = f.root.join("runs/pipelines/pipeline-run/launch-gates.json");
    let mut receipt: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    receipt["intent_sha256"] = json!("tampered");
    write(&path, &receipt);
    let output = invoke(&f.root, &["pipeline", "inspect", "pipeline-run"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(
        packet(&output)["error"]["message"]
            .as_str()
            .unwrap()
            .contains("journal_integrity")
    );
}

#[test]
fn unrelated_external_memory_revision_cannot_masquerade_as_self_capture_recovery() {
    let mut f = Fixture::new();
    enable_capture(&mut f);
    f.configure();
    f.submit();
    let (_, v) = f.advance();
    assert_eq!(v["data"]["projection"]["state"], "succeeded");
    let query = serde_json::from_value(f.policy["execution"]["memory"].clone()).unwrap();
    let before = kritic::ungrep::memory_context::execute(&query).unwrap();
    let mut record = serde_json::to_value(&before.records[0].record).unwrap();
    record["id"] = json!("unrelated-external-change");
    record["summary"] = json!("Separately imported evidence");
    record["content"] = json!({"kind":"semantic","claim":"External evidence requires explicit new planning","counterevidence":[]});
    kritic::ungrep::memory::import(&serde_json::from_value(json!({"base_dir":f.repo,"expected_generation":before.generation,"records":[record],"associations":[]})).unwrap()).unwrap();
    let mut journal: Value = serde_json::from_slice(&std::fs::read(f.journal()).unwrap()).unwrap();
    let count = journal["events"]
        .as_array()
        .unwrap()
        .iter()
        .position(|e| e["stage"] == "publish" && e["kind"] == "stage_enter")
        .unwrap()
        + 1;
    journal["events"].as_array_mut().unwrap().truncate(count);
    write(&f.journal(), &journal);
    let report = f.root.join("runs/pipelines/pipeline-run/report.json");
    std::fs::rename(
        &report,
        report.with_file_name("report.external-drift-retained.json"),
    )
    .unwrap();
    for _ in 0..2 {
        let (output, v) = f.advance();
        assert_eq!(output.status.code(), Some(5));
        assert!(
            v["data"]["projection"]["error"]
                .as_str()
                .unwrap()
                .contains("stale_memory")
        );
        assert!(!report.exists());
    }
    let after = kritic::ungrep::memory_context::execute(&query).unwrap();
    assert_eq!(after.generation, 2);
    assert_eq!(after.records.len(), 2);
}

#[test]
fn unchanged_memory_hash_does_not_excuse_changed_self_capture_evidence() {
    let mut f = Fixture::new();
    enable_capture(&mut f);
    f.configure();
    f.submit();
    let (_, v) = f.advance();
    assert_eq!(v["data"]["projection"]["state"], "succeeded");
    let mut journal: Value = serde_json::from_slice(&std::fs::read(f.journal()).unwrap()).unwrap();
    let count = journal["events"]
        .as_array()
        .unwrap()
        .iter()
        .position(|e| e["stage"] == "publish" && e["kind"] == "stage_enter")
        .unwrap()
        + 1;
    journal["events"].as_array_mut().unwrap().truncate(count);
    write(&f.journal(), &journal);
    std::fs::write(
        f.repo
            .join(".kritic/pipeline-memory/pipeline-run/source.json"),
        "changed source evidence",
    )
    .unwrap();
    let (output, v) = f.advance();
    assert_eq!(output.status.code(), Some(5));
    assert!(
        v["data"]["projection"]["error"]
            .as_str()
            .unwrap()
            .contains("stale_memory")
    );
}
#[test]
fn local_publication_receipt_is_hash_checked_during_read_only_inspection() {
    let f = Fixture::new();
    f.submit();
    let (_, v) = f.advance();
    assert_eq!(v["data"]["projection"]["state"], "succeeded");
    std::fs::write(f.root.join("runs/pipelines/pipeline-run/report.json"), "{}").unwrap();
    let output = invoke(&f.root, &["pipeline", "inspect", "pipeline-run"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(
        packet(&output)["error"]["message"]
            .as_str()
            .unwrap()
            .contains("journal_integrity")
    );
}
