use super::*;
use crate::kev::{Decider, Decision, Question};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};

struct NoModels(AtomicUsize);
impl NoModels {
    fn new() -> Self {
        Self(AtomicUsize::new(0))
    }
}
impl Decider for NoModels {
    async fn decide(&self, _: &Value, _: &BTreeMap<String, Question>) -> Result<Decision, String> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Err("unexpected model call".into())
    }
}

fn root() -> PathBuf {
    let root = std::env::var_os("KRITIC_TEST_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".kritic/pipeline-foundation/cases")
        })
        .join("pipeline-unit");
    std::fs::create_dir_all(&root).unwrap();
    tempfile::Builder::new()
        .prefix("unit-")
        .tempdir_in(root)
        .unwrap()
        .keep()
}

fn source(root: &Path) -> Submit {
    Submit {
        job_id: "fixture-v1".into(),
        source: intake::Source {
            original_prompt: "Preserve relevant context and inspect each reached stage".into(),
            authority_ref: "fixture-user:1".into(),
        },
        interpretation: intake::Interpretation {
            goal: "Inspect source-bound compartment context".into(),
            scope: intake::Scope {
                cwd: root.to_string_lossy().into(),
                read: vec![root.to_string_lossy().into()],
                write: vec![],
            },
            constraints: vec!["No mutation executor".into()],
            completion_criteria: vec!["Source context is explicit and inspectable".into()],
            requested_capabilities: vec![intake::Capability::Read],
        },
        input_revision: "fixture-revision-1".into(),
        policy_ref: "fixture-policy".into(),
    }
}

fn bytes(source: &Submit) -> Vec<u8> {
    let mut value = serde_json::to_value(source).unwrap();
    value["api_version"] = json!(intake::VERSION);
    value["action"] = json!("submit");
    serde_json::to_vec(&value).unwrap()
}

fn cfg(root: &Path) -> Config {
    let mut cfg = Config::load();
    cfg.home = root.join("home");
    cfg.runs_dir = root.join("runs");
    cfg
}

fn completed_intake(root: &Path) -> Journal {
    let source = source(root);
    let fingerprint = store::hash(&source).unwrap();
    let mut journal = Journal::new(source, fingerprint);
    let clock = "fixture-clock";
    let start = Instant::now();
    journal
        .append(
            Stage::Intake,
            "stage_enter",
            "pending",
            json!({}),
            clock,
            start,
        )
        .unwrap();
    let receipt = json!({"original_bytes_preserved":true});
    journal
        .append(
            Stage::Intake,
            "invariant",
            "pass",
            json!({"receipt_sha256":store::hash(&receipt).unwrap(),"receipt":receipt}),
            clock,
            start,
        )
        .unwrap();
    journal
        .append(
            Stage::Intake,
            "stage_exit",
            "completed",
            json!({"receipt_sha256":store::hash(&receipt).unwrap()}),
            clock,
            start,
        )
        .unwrap();
    journal
}

#[test]
fn stage_machine_rejects_planning_without_context() {
    let mut projection = stages::Projection::default();
    assert!(
        projection
            .enter(Stage::Plan)
            .unwrap_err()
            .contains("invalid_transition")
    );
    projection.enter(Stage::Intake).unwrap();
    assert!(projection.exit(Stage::Intake, false).is_err());
}

#[test]
fn intake_rejects_unknown_duplicate_fields_and_byte_overflow() {
    let root = root();
    let source = source(&root);
    let raw = bytes(&source);
    assert!(intake::decode(&raw).is_ok());
    let mut unknown: Value = serde_json::from_slice(&raw).unwrap();
    unknown["self_authorized"] = json!(true);
    assert!(intake::decode(&serde_json::to_vec(&unknown).unwrap()).is_err());
    let duplicate = String::from_utf8(raw).unwrap().replacen(
        "\"job_id\":",
        "\"job_id\":\"first\",\"job_id\":",
        1,
    );
    assert!(intake::decode(duplicate.as_bytes()).is_err());
    let mut source = source;
    source.source.original_prompt = "é".repeat(32769);
    assert!(
        intake::decode(&bytes(&source))
            .unwrap_err()
            .contains("original_prompt")
    );
}

#[tokio::test]
async fn invalid_version_never_creates_job_or_calls_model() {
    let root = root();
    let cfg = cfg(&root);
    let decider = NoModels::new();
    let result = run(
        &cfg,
        br#"{"api_version":"future","action":"submit"}"#,
        &decider,
    )
    .await;
    assert_eq!(result["error"]["code"], "unsupported_version");
    assert!(result["error"]["retained_rejection"].is_string());
    assert!(!cfg.runs_dir.join("jobs/fixture-v1").exists());
    assert_eq!(decider.0.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn missing_policy_preserves_intake_and_failure_without_downstream_stages() {
    let root = root();
    let cfg = cfg(&root);
    let decider = NoModels::new();
    let raw = bytes(&source(&root));
    let result = run(&cfg, &raw, &decider).await;
    assert_eq!(result["data"]["projection"]["stage"], "admit");
    assert_eq!(result["data"]["projection"]["state"], "failed");
    assert_eq!(result["data"]["projection"]["completed"], json!(["intake"]));
    let journal = Journal::load(&cfg.runs_dir.join("pipelines/fixture-v1/journal.json")).unwrap();
    assert_eq!(
        journal.source.source.original_prompt,
        source(&root).source.original_prompt
    );
    assert_eq!(journal.events.last().unwrap().kind, "failure");
    assert_eq!(decider.0.load(Ordering::SeqCst), 0);
    let again = run(&cfg, &raw, &decider).await;
    assert_eq!(again["data"]["reused"], true);
    assert_eq!(again["data"]["head"], result["data"]["head"]);
    let mut changed = source(&root);
    changed.input_revision = "changed".into();
    let conflict = run(&cfg, &bytes(&changed), &decider).await;
    assert_eq!(conflict["error"]["code"], "job_id_conflict");
}

#[test]
fn journal_rejects_corruption_and_projects_identically_without_work() {
    let root = root();
    let mut journal = completed_intake(&root);
    let first = journal.inspect(3).unwrap();
    assert_eq!(
        first["projection_sha256"],
        journal.inspect(3).unwrap()["projection_sha256"]
    );
    assert!(journal.project(4).is_err());
    journal.events[1].output["receipt"]["original_bytes_preserved"] = json!(false);
    assert!(
        journal
            .project(1)
            .unwrap_err()
            .contains("journal_integrity")
    );
}

#[test]
fn context_receipt_is_mandatory_even_with_a_forged_passing_check() {
    let root = root();
    let mut journal = completed_intake(&root);
    let clock = "fixture";
    let start = Instant::now();
    journal
        .append(
            Stage::Admit,
            "stage_enter",
            "pending",
            json!({}),
            clock,
            start,
        )
        .unwrap();
    let receipt = json!({"scope":"fixture"});
    journal
        .append(
            Stage::Admit,
            "invariant",
            "pass",
            json!({"receipt_sha256":store::hash(&receipt).unwrap(),"receipt":receipt}),
            clock,
            start,
        )
        .unwrap();
    journal
        .append(
            Stage::Admit,
            "stage_exit",
            "completed",
            json!({"receipt_sha256":store::hash(&receipt).unwrap()}),
            clock,
            start,
        )
        .unwrap();
    journal
        .append(
            Stage::Context,
            "stage_enter",
            "pending",
            json!({}),
            clock,
            start,
        )
        .unwrap();
    assert!(
        journal
            .append(
                Stage::Context,
                "invariant",
                "pass",
                json!({"receipt_sha256":store::hash(&receipt).unwrap(),"receipt":receipt}),
                clock,
                start
            )
            .unwrap_err()
            .contains("context_missing")
    );
}

#[test]
fn dependency_change_reports_only_changed_pins_and_preserves_unaffected_bindings() {
    let root = root();
    let a = root.join("a.md");
    let b = root.join("b.md");
    std::fs::write(&a, "one").unwrap();
    std::fs::write(&b, "two").unwrap();
    let receipt = context::Receipt {
        snapshot: "fixture".into(),
        task_focus: "fixture".into(),
        active_compartments: vec!["selected".into()],
        dependency_pins: vec![
            context::Pin {
                path: a.clone(),
                sha256: context::digest(b"one"),
            },
            context::Pin {
                path: b.clone(),
                sha256: context::digest(b"two"),
            },
        ],
        contracts: vec![],
        known_failures: vec![],
        unknowns: vec![],
        packet: json!({}),
        sha256: String::new(),
        freshness: "test".into(),
        dependency_coupling: "whole-corpus".into(),
    };
    assert!(receipt.changed_dependencies().is_empty());
    std::fs::write(&a, "changed").unwrap();
    let changed = receipt.changed_dependencies();
    assert_eq!(changed.len(), 1);
    assert!(changed[0].contains("a.md"));
    assert_eq!(receipt.dependency_pins[1].sha256, context::digest(b"two"));
}

#[tokio::test]
async fn inspect_missing_job_is_read_only_and_static_validation_does_not_admit() {
    let root = root();
    let cfg = cfg(&root);
    let decider = NoModels::new();
    let result = run(
        &cfg,
        &serde_json::to_vec(
            &json!({"api_version":intake::VERSION,"action":"inspect","job_id":"absent"}),
        )
        .unwrap(),
        &decider,
    )
    .await;
    assert_eq!(result["error"]["code"], "not_found");
    assert!(!cfg.runs_dir.exists());
    assert_eq!(validate(&bytes(&source(&root)))["data"]["admitted"], false);
}

#[tokio::test]
async fn rejected_serde_field_and_capability_text_is_never_retained_or_echoed() {
    let root = root();
    let cfg = cfg(&root);
    let decider = NoModels::new();
    let sentinel = "fixture-private-sentinel-7f91";
    for capability in [false, true] {
        let mut value: Value = serde_json::from_slice(&bytes(&source(&root))).unwrap();
        if capability {
            value["interpretation"]["requested_capabilities"] = json!([sentinel]);
        } else {
            value["source"][sentinel] = json!("untrusted field");
        }
        let raw = serde_json::to_vec(&value).unwrap();
        assert!(!validate(&raw).to_string().contains(sentinel));
        let result = submit(&cfg, &raw, &decider).await;
        assert!(!result.to_string().contains(sentinel));
        let path = result["error"]["retained_rejection"].as_str().unwrap();
        let retained = std::fs::read_to_string(path).unwrap();
        assert!(!retained.contains(sentinel));
        assert!(!retained.contains("Preserve relevant context"));
        let receipt: Value = serde_json::from_str(&retained).unwrap();
        assert_eq!(receipt["source_sha256"], context::digest(&raw));
        assert_eq!(receipt["diagnostic"]["category"], "data");
        assert!(receipt.get("message").is_none());
    }
    assert_eq!(decider.0.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn sanitized_rejection_does_not_reuse_or_overwrite_legacy_source_echo() {
    let root = root();
    let cfg = cfg(&root);
    let decider = NoModels::new();
    let mut value: Value = serde_json::from_slice(&bytes(&source(&root))).unwrap();
    value["source"]["fixture-private-legacy-sentinel"] = json!("field");
    let raw = serde_json::to_vec(&value).unwrap();
    let directory = journal::directory(&cfg, "pipeline-rejections").unwrap();
    std::fs::create_dir_all(&directory).unwrap();
    let legacy = directory.join(format!("{}.json", context::digest(&raw)));
    let old=json!({"schema_version":"kritic.pipeline.rejection.v1","message":"fixture-private-legacy-sentinel"}).to_string();
    std::fs::write(&legacy, &old).unwrap();
    let result = submit(&cfg, &raw, &decider).await;
    let path = result["error"]["retained_rejection"].as_str().unwrap();
    assert_ne!(Path::new(path), legacy);
    let retained = std::fs::read_to_string(path).unwrap();
    assert!(!retained.contains("fixture-private-legacy-sentinel"));
    assert_eq!(
        serde_json::from_str::<Value>(&retained).unwrap()["schema_version"],
        "kritic.pipeline.rejection.v2"
    );
    assert_eq!(std::fs::read_to_string(legacy).unwrap(), old);
}

#[tokio::test]
async fn legacy_pipeline_observations_are_readonly_and_conflicts_fail_closed() {
    let root = root();
    let cfg = cfg(&root);
    let journal = completed_intake(&root);
    let legacy = cfg.runs_dir.join("jobs/fixture-v1/pipeline");
    std::fs::create_dir_all(&legacy).unwrap();
    let path = legacy.join("journal.json");
    journal.save(&path).unwrap();
    let original = std::fs::read(&path).unwrap();
    let decider = NoModels::new();
    for action in ["inspect", "project"] {
        let mut request =
            json!({"api_version":intake::VERSION,"action":action,"job_id":"fixture-v1"});
        if action == "project" {
            request["through"] = json!(1);
        }
        let result = run(&cfg, &serde_json::to_vec(&request).unwrap(), &decider).await;
        assert_eq!(result["ok"], true, "{result}");
    }
    let reused = submit(&cfg, &bytes(&journal.source), &decider).await;
    assert_eq!(reused["data"]["reused"], true, "{reused}");
    assert!(!cfg.runs_dir.join("pipelines").exists());
    assert!(!legacy.join("store.lock").exists());
    assert_eq!(std::fs::read(&path).unwrap(), original);
    let mut changed = journal.source.clone();
    changed.source.original_prompt.push_str(" changed");
    assert_eq!(
        submit(&cfg, &bytes(&changed), &decider).await["error"]["code"],
        "job_id_conflict"
    );
    let current = journal::directory(&cfg, "fixture-v1").unwrap();
    std::fs::create_dir_all(&current).unwrap();
    journal.save(&current.join("journal.json")).unwrap();
    assert!(
        journal::existing(&cfg, "fixture-v1")
            .unwrap_err()
            .contains("job_id_conflict")
    );
    assert_eq!(decider.0.load(Ordering::SeqCst), 0);
}

#[test]
fn legacy_inventory_verifies_evidence_and_rejects_mixed_or_corrupt_parents() {
    let root = root();
    let cfg = cfg(&root);
    let journal = completed_intake(&root);
    let parent = cfg.runs_dir.join("jobs/fixture-v1");
    let legacy = parent.join("pipeline");
    std::fs::create_dir_all(&legacy).unwrap();
    journal.save(&legacy.join("journal.json")).unwrap();
    assert!(journal::legacy_only(&parent).unwrap());
    std::fs::write(parent.join("admission.json"), "corrupt backend").unwrap();
    assert!(!journal::legacy_only(&parent).unwrap());
    let corrupt = cfg.runs_dir.join("jobs/corrupt/pipeline");
    std::fs::create_dir_all(&corrupt).unwrap();
    std::fs::write(corrupt.join("journal.json"), "{}").unwrap();
    assert!(journal::legacy_only(corrupt.parent().unwrap()).is_err());
    let mismatch = cfg.runs_dir.join("jobs/mismatch/pipeline");
    std::fs::create_dir_all(&mismatch).unwrap();
    journal.save(&mismatch.join("journal.json")).unwrap();
    assert!(
        journal::legacy_only(mismatch.parent().unwrap())
            .unwrap_err()
            .contains("directory ID mismatch")
    );
}

#[test]
fn legacy_rejection_inventory_preserves_receipts_and_rejects_wrong_identity() {
    let root = root();
    let directory = root.join("pipeline-rejections/pipeline");
    std::fs::create_dir_all(&directory).unwrap();
    let hash = context::digest(b"fixture rejected source");
    let path = directory.join(format!("{hash}.v2.json"));
    let receipt = json!({"schema_version":"kritic.pipeline.rejection.v2","source_sha256":hash,"execution_started":false});
    std::fs::write(&path, receipt.to_string()).unwrap();
    assert!(journal::legacy_only(directory.parent().unwrap()).unwrap());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), receipt.to_string());
    std::fs::write(
        &path,
        json!({"schema_version":"kritic.pipeline.rejection.v2","source_sha256":"wrong"})
            .to_string(),
    )
    .unwrap();
    assert!(journal::legacy_only(directory.parent().unwrap()).is_err());
}
