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
    std::fs::write(repo.join("src/lib.rs"),"pub struct Inventory { saved:u32 }\nimpl Inventory {pub fn save(&mut self){self.saved=1;} pub fn update(&mut self){self.saved=2;} pub fn clear(&mut self){self.saved=0;} pub fn reset(&mut self){self.saved=3;}}\n#[cfg(test)] mod regression {#[test] fn updated_inventory(){let mut i=super::Inventory{saved:0};i.update();assert_eq!(i.saved,4);}}\n").unwrap();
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
fn rustc() -> PathBuf {
    std::env::var_os("RUSTC").map_or_else(|| PathBuf::from("rustc"), PathBuf::from)
}

fn rust_check(repo: &Path, label: &str) -> (bool, String) {
    let binary = repo.join(format!("rust-{label}.exe"));
    let compile = kritic::proc::hidden_command(rustc())
        .args([
            "--test",
            repo.join("src/lib.rs").to_str().unwrap(),
            "-o",
            binary.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        compile.status.success(),
        "{}",
        String::from_utf8_lossy(&compile.stderr)
    );
    let check = kritic::proc::hidden_command(binary).output().unwrap();
    let text = String::from_utf8_lossy(&check.stdout).to_string();
    write(
        &repo.join(format!("rust-{label}-proof.json")),
        &json!({"compile_exit":compile.status.code(),"test_exit":check.status.code(),"stdout":text,"stderr":String::from_utf8_lossy(&check.stderr)}),
    );
    (check.status.success(), text)
}
impl Fixture {
    fn mutation() -> Self {
        let mut f = Self::new();
        let before = std::fs::read(f.repo.join("src/lib.rs")).unwrap();
        let after = String::from_utf8(before.clone())
            .unwrap()
            .replace("self.saved=2", "self.saved=4")
            .into_bytes();
        assert_ne!(before, after);
        let corpus = f.repo.join(".kritic/corpus-after.json");
        let baseline: Value =
            serde_json::from_slice(&std::fs::read(f.repo.join(".kritic/corpus.json")).unwrap())
                .unwrap();
        let mut snapshot = baseline;
        snapshot["source_inventory"]["src/lib.rs"] = json!(digest(&after));
        write(&corpus, &snapshot);
        let mut research: Value =
            serde_json::from_slice(&std::fs::read(f.repo.join(".kritic/research.json")).unwrap())
                .unwrap();
        research["pins"]["corpus"] =
            json!({"path":corpus,"sha256":digest(&std::fs::read(&corpus).unwrap())});
        let research_path = f.repo.join(".kritic/research-after.json");
        write(&research_path, &research);
        let python = f.plan["job"]["batch"]["commands"][0]["program"].clone();
        let edit = format!(
            "from pathlib import Path;p=Path('src/lib.rs');p.write_bytes(bytes.fromhex('{}'));q=Path('edit-count');q.write_text(str(int(q.read_text())+1) if q.exists() else '1')",
            after.iter().map(|b| format!("{b:02x}")).collect::<String>()
        );
        let verify = r#"import subprocess, sys
from pathlib import Path
flags = getattr(subprocess, 'CREATE_NO_WINDOW', 0)
compile_after = subprocess.run(
    [sys.argv[1], '--test', 'src/lib.rs', '-o', 'rust-after.exe'],
    capture_output=True,
    creationflags=flags,
)
Path('compile-after.json').write_text(str(compile_after))
assert compile_after.returncode == 0, compile_after.stderr
test_after = subprocess.run(['./rust-after.exe'], capture_output=True, creationflags=flags)
Path('test-after.json').write_text(str(test_after))
assert test_after.returncode == 0, test_after.stdout
sys.stdout.write('verified')
"#;
        f.plan["job"]["batch"]["commands"] = json!([{"id":"edit","program":python,"args":["-I","-B","-c",edit],"cwd":f.repo},{"id":"emit","program":python,"args":["-I","-B","-c",verify,rustc()],"cwd":f.repo,"depends_on":["edit"]}]);
        f.plan["mutation"] = json!({"steps":[{"command_id":"edit","writes":[{"path":"src/lib.rs","before":digest(&before),"after":digest(&after)}]}],"research_plan":{"path":research_path,"sha256":digest(&std::fs::read(&research_path).unwrap())}});
        f.policy["execution"]["capture_outcomes"] = json!(true);
        let mut request: Value =
            serde_json::from_slice(&std::fs::read(&f.request).unwrap()).unwrap();
        request["interpretation"]["scope"]["write"] = json!([f.repo]);
        request["interpretation"]["requested_capabilities"] = json!(["read", "command", "write"]);
        write(&f.request, &request);
        f.configure();
        f
    }
    fn finish(&self) -> Value {
        let first = self.submit();
        assert_eq!(first["ok"], true, "{first}");
        let mut last = first;
        for _ in 0..4 {
            last = self.advance().1;
            if last["data"]["projection"]["terminal"] == true {
                break;
            }
        }
        last
    }
    fn state_dir(&self) -> PathBuf {
        self.journal().parent().unwrap().to_owned()
    }
}
#[test]
fn real_rust_mutation_refreshes_both_contexts_and_publishes_one_episode() {
    let f = Fixture::mutation();
    let (passed, before) = rust_check(&f.repo, "before");
    assert!(!passed, "before must fail: {before}");
    let done = f.finish();
    assert_eq!(done["data"]["projection"]["goal_verified"], true, "{done}");
    let (passed, after) = rust_check(&f.repo, "after-repeat");
    assert!(passed, "{after}");
    let report: Value =
        serde_json::from_slice(&std::fs::read(f.state_dir().join("report.json")).unwrap()).unwrap();
    let lineage = &report["verification"]["mutation_lineage"];
    assert_ne!(lineage["before_model"], lineage["after_model"]);
    assert_ne!(lineage["before_context"], lineage["after_context"]);
    let capture = &report["memory_capture"];
    assert_eq!(capture["captured"], true, "{report}");
    for _ in 0..2 {
        assert_eq!(f.advance().1["data"]["projection"]["goal_verified"], true);
    }
    assert_eq!(
        std::fs::read_to_string(f.repo.join("edit-count")).unwrap(),
        "1"
    );
    let memory = kritic::ungrep::memory_context::execute(
        &serde_json::from_value(f.policy["execution"]["memory"].clone()).unwrap(),
    )
    .unwrap();
    assert_eq!(memory.generation, 1);
    assert_eq!(memory.records.len(), 1);
    assert_eq!(
        memory.records[0].record.verified_snapshot,
        lineage["after_model"].as_str().map(str::to_string)
    );
}
#[test]
fn nonzero_verifier_captures_the_completed_mutation_without_replay() {
    for delay_refresh in [false, true] {
        let mut f = Fixture::mutation();
        f.plan["job"]["batch"]["commands"][1]["args"][3] = json!(
            "from pathlib import Path;import sys;Path('verifier-count').open('a').write('x');sys.exit(1)"
        );
        f.configure();
        let corpus = f.repo.join(".kritic/corpus-after.json");
        let original = std::fs::read(&corpus).unwrap();
        if delay_refresh {
            std::fs::write(&corpus, b"{}").unwrap();
        }

        let done = f.finish();
        assert_eq!(done["data"]["projection"]["state"], "failed", "{done}");
        assert_eq!(done["data"]["projection"]["goal_verified"], false);
        let dir = f.state_dir();
        let read_json = |name| -> Value {
            serde_json::from_slice(&std::fs::read(dir.join(name)).unwrap()).unwrap()
        };
        let receipt = read_json("failed-mutation-receipt.json");
        assert_eq!(receipt["job_status"], "failed");
        assert_eq!(receipt["commands"][1]["exit_code"], 1);
        if delay_refresh {
            assert_eq!(read_json("memory-capture.json")["pending"], true);
            assert!(!dir.join("mutation-refresh.json").exists());
            std::fs::write(&corpus, original).unwrap();
        } else {
            assert_eq!(read_json("memory-capture.json")["captured"], true);
        }

        for _ in 0..2 {
            assert_eq!(f.advance().1["data"]["projection"]["state"], "failed");
        }
        let capture = read_json("memory-capture.json");
        assert_eq!(capture["captured"], true, "{capture}");
        let observed = read_json("mutation-source-after.json");
        let digest_after = digest(&std::fs::read(f.repo.join("src/lib.rs")).unwrap());
        assert_eq!(observed["inventory"]["src/lib.rs"], digest_after);
        assert_eq!(observed["sources"][0]["artifact"]["sha256"], digest_after);
        let refresh = read_json("mutation-refresh.json");
        assert_ne!(
            refresh["before_context"]["snapshot"],
            refresh["after_context"]["snapshot"]
        );
        assert!(!dir.join("report.json").exists());
        let episode_path = f.repo.join(capture["evidence"]["path"].as_str().unwrap());
        let episode: Value = serde_json::from_slice(&std::fs::read(episode_path).unwrap()).unwrap();
        let receipt_sha = digest(&std::fs::read(dir.join("failed-mutation-receipt.json")).unwrap());
        assert_eq!(
            episode["evidence"]["terminal_receipt"]["sha256"],
            receipt_sha
        );
        let memory = kritic::ungrep::memory_context::execute(
            &serde_json::from_value(f.policy["execution"]["memory"].clone()).unwrap(),
        )
        .unwrap();
        assert_eq!(memory.generation, 1);
        assert_eq!(memory.records.len(), 1);
        assert_eq!(
            memory.records[0].record.verified_snapshot.as_deref(),
            refresh["after_context"]["snapshot"].as_str()
        );
        assert_eq!(
            memory.records[0].record.id.to_string(),
            "pipeline-pipeline-run-process_failed"
        );
        for (file, count) in [("edit-count", "1"), ("verifier-count", "x")] {
            assert_eq!(std::fs::read_to_string(f.repo.join(file)).unwrap(), count);
        }
    }
}

#[test]
fn wrong_bytes_and_undeclared_corpus_effects_refuse_later_child() {
    for extra in [false, true] {
        let mut f = Fixture::mutation();
        let args = f.plan["job"]["batch"]["commands"][0]["args"]
            .as_array_mut()
            .unwrap();
        let code = args[3].as_str().unwrap().to_owned();
        args[3] = json!(if extra {
            format!("{code};Path('src/extra.rs').write_text('pub fn unplanned() {{}}')")
        } else {
            format!("{code};p.write_bytes(p.read_bytes()+b'// wrong bytes')")
        });
        f.configure();
        let done = f.finish();
        assert_ne!(done["data"]["projection"]["goal_verified"], true, "{done}");
        assert!(!f.repo.join("rust-after.exe").exists());
        assert_eq!(
            std::fs::read_to_string(f.repo.join("edit-count")).unwrap(),
            "1"
        );
        f.advance();
        assert_eq!(
            std::fs::read_to_string(f.repo.join("edit-count")).unwrap(),
            "1"
        );
    }
}
#[test]
fn immutable_refresh_authority_and_serial_transition_contract_are_required() {
    for kind in ["wrong-before", "parallel", "unordered", "scope"] {
        let mut f = Fixture::mutation();
        match kind {
            "wrong-before" => {
                f.plan["mutation"]["steps"][0]["writes"][0]["before"] = json!("0".repeat(64))
            }
            "parallel" => f.plan["job"]["batch"]["concurrency"] = json!(2),
            "unordered" => f.plan["job"]["batch"]["commands"][1]["depends_on"] = json!([]),
            _ => {
                let mut request: Value =
                    serde_json::from_slice(&std::fs::read(&f.request).unwrap()).unwrap();
                request["interpretation"]["scope"]["write"] = json!([]);
                write(&f.request, &request);
            }
        }
        f.configure();
        let done = f.submit();
        assert_ne!(
            done["data"]["projection"]["execution_started"], true,
            "{kind}: {done}"
        );
        assert!(!f.repo.join("edit-count").exists());
    }
}

fn archive(path: &Path, label: &str) {
    if path.exists() {
        let target = path.with_file_name(format!(
            "retained-{label}-{}",
            path.file_name().unwrap().to_string_lossy()
        ));
        std::fs::rename(path, target).unwrap();
    }
}
#[test]
fn mutation_checkpoint_matrix_converges_exactly_once() {
    for checkpoint in [
        "source",
        "model-orphan",
        "model-pointer",
        "context",
        "verified",
        "capture-intent",
        "imported",
        "captured",
        "report",
    ] {
        let f = Fixture::mutation();
        let pointer = f.repo.join(".kritic/ungrep/current.json");
        let before_pointer = std::fs::read(&pointer).unwrap();
        let done = f.finish();
        assert_eq!(
            done["data"]["projection"]["state"], "succeeded",
            "{checkpoint}: {}",
            done["data"]["projection"]
        );
        let directory = f.state_dir();
        let mut j: kritic::pipeline::journal::Journal =
            serde_json::from_slice(&std::fs::read(f.journal()).unwrap()).unwrap();
        let stop = if matches!(
            checkpoint,
            "source" | "model-orphan" | "model-pointer" | "context"
        ) {
            j.events
                .iter()
                .position(|e| {
                    e.stage == kritic::pipeline::stages::Stage::Verify && e.kind == "stage_enter"
                })
                .unwrap()
                + 1
        } else {
            j.events
                .iter()
                .position(|e| {
                    e.stage == kritic::pipeline::stages::Stage::Publish && e.kind == "stage_enter"
                })
                .unwrap()
                + 1
        };
        j.events.truncate(stop);
        j.save(&f.journal()).unwrap();
        archive(&directory.join("report.json"), checkpoint);
        if checkpoint != "report" {
            archive(&directory.join("memory-capture.json"), checkpoint);
        }
        if !matches!(checkpoint, "imported" | "captured" | "report") {
            archive(
                &f.repo.join(".kritic/ungrep-memory/current.json"),
                checkpoint,
            );
            std::fs::write(
                f.repo.join(".kritic/ungrep-memory/writer-v2.lock"),
                b"retained stale create_new writer marker; no live OS lock",
            )
            .unwrap();
        }
        if matches!(
            checkpoint,
            "source" | "model-orphan" | "model-pointer" | "context" | "verified"
        ) {
            archive(
                &directory.join("capture-intent-goal_verified.json"),
                checkpoint,
            );
            archive(&f.repo.join(".kritic/pipeline-memory"), checkpoint);
        }
        if matches!(checkpoint, "source" | "model-orphan" | "model-pointer") {
            archive(&directory.join("mutation-refresh.json"), checkpoint);
        }
        if matches!(checkpoint, "source" | "model-orphan") {
            let current: Value = serde_json::from_slice(&std::fs::read(&pointer).unwrap()).unwrap();
            if checkpoint == "source" {
                archive(
                    &f.repo
                        .join(".kritic/ungrep/snapshots")
                        .join(current["snapshot"].as_str().unwrap()),
                    checkpoint,
                );
                archive(&directory.join("mutation-refresh-intent.json"), checkpoint);
                archive(&directory.join("mutation-model-candidate.json"), checkpoint);
            }
            std::fs::write(&pointer, &before_pointer).unwrap();
        }
        if checkpoint == "captured" {
            // this boundary already has durable capture, unlike imported
            let captured =
                std::fs::read(directory.join(format!("retained-{checkpoint}-memory-capture.json")))
                    .unwrap();
            std::fs::write(directory.join("memory-capture.json"), captured).unwrap();
        }
        for _ in 0..2 {
            let v = f.advance().1;
            assert_eq!(
                v["data"]["projection"]["state"], "succeeded",
                "{checkpoint}: {} {}",
                v["error"], v["data"]["projection"]
            );
        }
        assert_eq!(
            std::fs::read_to_string(f.repo.join("edit-count")).unwrap(),
            "1",
            "{checkpoint}"
        );
        let mem = kritic::ungrep::memory_context::execute(
            &serde_json::from_value(f.policy["execution"]["memory"].clone()).unwrap(),
        )
        .unwrap();
        assert_eq!(mem.generation, 1, "{checkpoint}");
        assert_eq!(mem.records.len(), 1, "{checkpoint}");
    }
}
#[test]
fn denied_refresh_retains_pending_capture_and_recovers_without_replaying_edit() {
    let f = Fixture::mutation();
    let corpus = f.repo.join(".kritic/corpus-after.json");
    let original = std::fs::read(&corpus).unwrap();
    std::fs::write(&corpus, b"{}").unwrap();
    let submitted = f.submit();
    assert_eq!(submitted["ok"], true, "{submitted}");
    let capture = f.state_dir().join("memory-capture.json");
    let mut last = submitted;
    for _ in 0..4 {
        last = f.advance().1;
        assert_eq!(last["ok"], true, "{last}");
        let projection = &last["data"]["projection"];
        assert_eq!(projection["terminal"], false, "{last}");
        if capture.is_file() {
            break;
        }
        assert_eq!(projection["stage"], "execute", "{last}");
    }
    assert!(
        capture.is_file(),
        "pending capture was not retained: {last}"
    );
    assert_ne!(
        last["data"]["projection"]["goal_verified"], true,
        "{}",
        last["data"]["projection"]
    );
    assert_eq!(
        std::fs::read_to_string(f.repo.join("edit-count")).unwrap(),
        "1"
    );
    let pending: Value = serde_json::from_slice(&std::fs::read(&capture).unwrap()).unwrap();
    assert_eq!(pending["pending"], true);
    assert_eq!(pending["captured"], false);
    std::fs::write(corpus, original).unwrap();
    let v = f.advance().1;
    assert_eq!(
        v["data"]["projection"]["state"], "succeeded",
        "{} {}",
        v["error"], v["data"]["projection"]
    );
    assert_eq!(
        std::fs::read_to_string(f.repo.join("edit-count")).unwrap(),
        "1"
    );
}
#[test]
fn active_memory_os_lock_blocks_capture_then_recovers_without_lock_stealing() {
    let f = Fixture::mutation();
    let d = f.repo.join(".kritic/ungrep-memory");
    std::fs::create_dir_all(&d).unwrap();
    let p = d.join("writer-v2.lock");
    std::fs::write(&p, b"retained lock marker").unwrap();
    let lock = std::fs::OpenOptions::new().write(true).open(&p).unwrap();
    lock.try_lock().unwrap();
    f.submit();
    let v = f.advance().1;
    assert_eq!(
        v["data"]["projection"]["goal_verified"], true,
        "{}",
        v["data"]["projection"]
    );
    assert_ne!(v["data"]["projection"]["state"], "succeeded");
    let capture: Value =
        serde_json::from_slice(&std::fs::read(f.state_dir().join("memory-capture.json")).unwrap())
            .unwrap();
    assert_eq!(capture["captured"], false);
    assert!(
        capture["error"]
            .as_str()
            .unwrap()
            .contains("Memory writer busy")
    );
    drop(lock);
    assert_eq!(std::fs::read(&p).unwrap(), b"retained lock marker");
    assert_eq!(f.advance().1["data"]["projection"]["state"], "succeeded");
    assert_eq!(
        std::fs::read_to_string(f.repo.join("edit-count")).unwrap(),
        "1"
    );
}
#[test]
fn failed_post_edit_criterion_is_a_durable_failure_episode() {
    let mut f = Fixture::mutation();
    f.plan["criteria"][0]["sha256"] = json!(digest(b"wrong criterion"));
    f.configure();
    let v = f.finish();
    assert_eq!(v["data"]["projection"]["goal_verified"], false);
    assert!(
        v["data"]["projection"]["error"]
            .as_str()
            .unwrap()
            .contains("criterion_unmet")
    );
    let mem = kritic::ungrep::memory_context::execute(
        &serde_json::from_value(f.policy["execution"]["memory"].clone()).unwrap(),
    )
    .unwrap();
    assert_eq!(mem.records.len(), 1);
    let record = serde_json::to_value(&mem.records[0].record).unwrap();
    assert_eq!(record["content"]["outcome"], "criterion_failed");
    assert_ne!(record["verified_snapshot"], f.plan["context_snapshot"]);
    assert_eq!(
        std::fs::read_to_string(f.repo.join("edit-count")).unwrap(),
        "1"
    );
}

#[test]
fn legacy_marker_needs_exact_trusted_terminal_receipt_and_is_preserved() {
    for mode in ["absent", "untrusted", "wrong-marker", "running", "terminal"] {
        let mut f = Fixture::mutation();
        let d = f.repo.join(".kritic/ungrep-memory");
        std::fs::create_dir_all(&d).unwrap();
        let marker = b"legacy create_new marker";
        std::fs::write(d.join("writer.lock"), marker).unwrap();
        if mode != "absent" {
            let receipt = f.repo.join(".kritic/legacy-writer-terminal.json");
            write(
                &receipt,
                &json!({"schema_revision":1,"terminal":mode!="running","legacy_marker_sha256":if mode=="wrong-marker"{digest(b"wrong")}else{digest(marker)},"writer_identity":"fixture old writer-1","reason":"Controller supplied terminal receipt for fixture old writer; not OS authentication"}),
            );
            let raw = std::fs::read(&receipt).unwrap();
            f.plan["mutation"]["memory_lock_recovery"] =
                json!({"path":receipt,"sha256":digest(&raw)});
            if mode != "untrusted" {
                let p = f.repo.join(".kritic/ungrep-memory-policy.json");
                let mut policy: Value =
                    serde_json::from_slice(&std::fs::read(&p).unwrap()).unwrap();
                policy["authority_sources"] = json!([{"path":".kritic/legacy-writer-terminal.json","sha256":digest(&raw),"start":0,"end":raw.len()}]);
                write(&p, &policy);
            }
        }
        f.configure();
        let v = f.finish();
        if mode == "terminal" {
            assert_eq!(
                v["data"]["projection"]["state"], "succeeded",
                "{}",
                v["data"]["projection"]
            );
        } else {
            assert_ne!(v["data"]["projection"]["state"], "succeeded");
            let capture: Value = serde_json::from_slice(
                &std::fs::read(f.state_dir().join("memory-capture.json")).unwrap(),
            )
            .unwrap();
            assert_eq!(capture["captured"], false, "{mode}");
        }
        assert_eq!(std::fs::read(d.join("writer.lock")).unwrap(), marker);
        assert_eq!(
            std::fs::read_to_string(f.repo.join("edit-count")).unwrap(),
            "1"
        );
    }
}

#[test]
fn post_model_requires_prepublication_candidate_and_rejects_foreign_bytes() {
    for mode in ["missing", "changed"] {
        let f = Fixture::mutation();
        assert_eq!(f.finish()["data"]["projection"]["state"], "succeeded");
        let directory = f.state_dir();
        let mut j: kritic::pipeline::journal::Journal =
            serde_json::from_slice(&std::fs::read(f.journal()).unwrap()).unwrap();
        let stop = j
            .events
            .iter()
            .position(|e| {
                e.stage == kritic::pipeline::stages::Stage::Verify && e.kind == "stage_enter"
            })
            .unwrap()
            + 1;
        j.events.truncate(stop);
        j.save(&f.journal()).unwrap();
        archive(&directory.join("mutation-refresh.json"), mode);
        archive(&directory.join("report.json"), mode);
        archive(&directory.join("memory-capture.json"), mode);
        archive(&directory.join("capture-intent-goal_verified.json"), mode);
        archive(&f.repo.join(".kritic/pipeline-memory"), mode);
        archive(&f.repo.join(".kritic/ungrep-memory/current.json"), mode);
        let candidate = directory.join("mutation-model-candidate.json");
        let original = std::fs::read(&candidate).unwrap();
        if mode == "missing" {
            archive(&candidate, mode);
        } else {
            let mut v: Value = serde_json::from_slice(&original).unwrap();
            v["model_sha256"] = json!("0".repeat(64));
            write(&candidate, &v);
        }
        let v = f.advance().1;
        assert_ne!(v["data"]["projection"]["goal_verified"], true);
        let pending: Value =
            serde_json::from_slice(&std::fs::read(directory.join("memory-capture.json")).unwrap())
                .unwrap();
        assert_eq!(pending["pending"], true);
        assert_eq!(
            std::fs::read_to_string(f.repo.join("edit-count")).unwrap(),
            "1"
        );
        std::fs::write(candidate, original).unwrap();
        assert_eq!(f.advance().1["data"]["projection"]["state"], "succeeded");
    }
}
#[test]
fn unknown_mutation_job_keeps_backend_identity_and_never_replays() {
    let f = Fixture::mutation();
    assert_eq!(f.finish()["data"]["projection"]["state"], "succeeded");
    let mut j: kritic::pipeline::journal::Journal =
        serde_json::from_slice(&std::fs::read(f.journal()).unwrap()).unwrap();
    let stop = j
        .events
        .iter()
        .position(|e| e.stage == kritic::pipeline::stages::Stage::Execute && e.kind == "dispatch")
        .unwrap()
        + 1;
    j.events.truncate(stop);
    j.save(&f.journal()).unwrap();
    let backend = f.root.join("runs/jobs/backend-run");
    archive(&backend.join("receipt.json"), "unknown");
    write(
        &backend.join("state.json"),
        &json!({"status":"outcome_unknown","error":"fixture interrupted after source mutation; terminal evidence withheld"}),
    );
    for _ in 0..2 {
        let v = f.advance().1;
        assert_ne!(v["data"]["projection"]["goal_verified"], true);
    }
    assert_eq!(
        std::fs::read_to_string(f.repo.join("edit-count")).unwrap(),
        "1"
    );
    assert!(backend.join("claim.json").exists());
    assert_eq!(
        std::fs::read_dir(f.root.join("runs/jobs"))
            .unwrap()
            .filter(|e| e.as_ref().unwrap().path().is_dir())
            .count(),
        1
    );
}
#[test]
fn stale_controls_and_revoked_authority_after_source_edit_refuse_verifier() {
    for mode in ["controls", "authority"] {
        let mut f = Fixture::mutation();
        if mode == "controls" {
            let code = f.plan["job"]["batch"]["commands"][0]["args"][3]
                .as_str()
                .unwrap()
                .to_owned();
            f.plan["job"]["batch"]["commands"][0]["args"][3] = json!(format!(
                "{code};Path({:?}).write_text('{{}}')",
                f.root.join("home/execution.json").to_str().unwrap()
            ));
        } else {
            std::fs::write(f.root.join("gate.py"),"import sys,json\nx=json.load(sys.stdin)\nallowed=not (x.get('phase')=='child_launch' and x.get('child',{}).get('id')=='emit')\nprint(json.dumps({'allowed':allowed,'binding_sha256':x['binding_sha256']}))\n").unwrap();
        }
        f.configure();
        let v = f.finish();
        assert_ne!(
            v["data"]["projection"]["goal_verified"], true,
            "{}",
            v["data"]["projection"]
        );
        assert!(!f.repo.join("rust-after.exe").exists());
        assert_eq!(
            std::fs::read_to_string(f.repo.join("edit-count")).unwrap(),
            "1"
        );
    }
}

#[test]
fn declared_create_and_remove_transitions_retain_intermediate_source_bytes() {
    let mut f = Fixture::mutation();
    let temp = b"pub fn temporary_source() {}\n";
    let hex = temp.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let edit = f.plan["job"]["batch"]["commands"][0]["args"][3]
        .as_str()
        .unwrap()
        .to_owned();
    f.plan["job"]["batch"]["commands"][0]["args"][3] = json!(format!(
        "{edit};Path('src/transient.rs').write_bytes(bytes.fromhex('{hex}'))"
    ));
    f.plan["mutation"]["steps"][0]["writes"]
        .as_array_mut()
        .unwrap()
        .push(json!({"path":"src/transient.rs","before":null,"after":digest(temp)}));
    let mut remove = f.plan["job"]["batch"]["commands"][0].clone();
    remove["id"] = json!("remove");
    remove["depends_on"] = json!(["edit"]);
    remove["args"] = json!([
        "-I",
        "-B",
        "-c",
        "from pathlib import Path;Path('src/transient.rs').unlink()"
    ]);
    let mut emit = f.plan["job"]["batch"]["commands"][1].clone();
    emit["depends_on"] = json!(["remove"]);
    let edit = f.plan["job"]["batch"]["commands"][0].clone();
    f.plan["job"]["batch"]["commands"] = json!([edit, remove, emit]);
    f.plan["mutation"]["steps"].as_array_mut().unwrap().push(json!({"command_id":"remove","writes":[{"path":"src/transient.rs","before":digest(temp),"after":null}]}));
    f.configure();
    let v = f.finish();
    assert_eq!(
        v["data"]["projection"]["state"], "succeeded",
        "{}",
        v["data"]["projection"]
    );
    let raw = std::fs::read(
        f.root
            .join("runs/jobs/backend-run/batch/remove/launch-gate.json"),
    )
    .unwrap();
    let gate: Value = serde_json::from_slice(&raw).unwrap();
    assert_eq!(
        gate["mutation_revision"]["inventory"]["src/transient.rs"],
        digest(temp)
    );
    let retained = gate["mutation_revision"]["sources"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["source_path"] == "src/transient.rs")
        .unwrap();
    assert_eq!(
        std::fs::read(retained["artifact"]["path"].as_str().unwrap()).unwrap(),
        temp
    );
    assert!(!f.repo.join("src/transient.rs").exists());
}
