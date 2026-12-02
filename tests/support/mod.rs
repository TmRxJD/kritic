//! Truthful protocol fixtures: real standalone validator, synthetic authority, no model calls.
// Each harness uses a different subset of these shared test-only builders.
#![allow(dead_code)]
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}
fn pin(path: &Path) -> Value {
    let text = path.to_string_lossy();
    let local = text.strip_prefix("\\\\?\\").unwrap_or(&text);
    json!({"path":local,"sha256":digest(&std::fs::read(path).unwrap())})
}
fn write(path: &Path, value: &Value) {
    std::fs::write(path, serde_json::to_vec_pretty(value).unwrap()).unwrap();
}
pub fn python() -> PathBuf {
    let candidate = std::env::var_os("KRITIC_TEST_PYTHON").unwrap_or_else(|| {
        if cfg!(windows) {
            "python".into()
        } else {
            "python3".into()
        }
    });
    let mut command = Command::new(candidate);
    command.args(["-I", "-c", "import sys;print(sys.executable)"]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    let output = command
        .output()
        .expect("tests require usable Python (KRITIC_TEST_PYTHON)");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    PathBuf::from(String::from_utf8(output.stdout).unwrap().trim())
}
pub fn companion_home(home: &Path) {
    std::fs::create_dir_all(home).unwrap();
    let project = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    for name in ["companion.py", "validator.py", "plan.schema.json"] {
        std::fs::copy(
            project.join("integrations/wsnh").join(name),
            home.join(name),
        )
        .unwrap();
    }
    std::fs::write(
        home.join("wsnh.md"),
        "Fixture WSNH protocol authority; not real research claims",
    )
    .unwrap();
    std::fs::write(
        home.join("researcher.md"),
        "Fixture Researcher protocol authority for exact local source evidence",
    )
    .unwrap();
    write(
        &home.join("companions.json"),
        &json!({"version":1,"wsnh_contract":1,"researcher_contract":1,"python":python(),"wsnh":{"skill":pin(&home.join("wsnh.md")),"companion":pin(&home.join("companion.py")),"validator":pin(&home.join("validator.py")),"schema":pin(&home.join("plan.schema.json"))},"researcher":{"skill":pin(&home.join("researcher.md"))}}),
    );
}
pub fn research_plan(
    repo: &Path,
    home: &Path,
    inventory: BTreeMap<String, String>,
    plan_path: &str,
) {
    let root = repo.canonicalize().unwrap();
    let config = std::fs::read(root.join(".kritic/ungrep.toml")).unwrap();
    let corpus = root.join(".kritic/corpus.json");
    write(
        &corpus,
        &json!({"root":root,"config_sha256":digest(&config),"source_inventory":inventory}),
    );
    let pins = json!({"user_request":pin(&root.join(".kritic/ungrep.toml")),"wsnh_skill":pin(&home.join("wsnh.md")),"researcher":pin(&home.join("researcher.md")),"corpus":pin(&corpus)});
    write(
        &root.join(plan_path),
        &json!({"version":1,"outcome":"Discover fixture inventory source ownership from the exact declared corpus","constraints":["Bounded source protocol fixture without model calls"],"uncertainties":[],"blocked":false,"pins":pins,"authority":{"user_request":"user_request","wsnh_skill":"wsnh_skill","researcher":"researcher"},"external_dependencies":["wsnh_skill","researcher"],"research":{"disposition":"applied","reason":"Inspect exact current local fixture sources before producing observations","evidence":["corpus"],"question":"Which fixture source writes the declared inventory state?","corpus":["corpus"],"source_route":"Deterministic exact local source inventory","decisive_evidence":["corpus"],"reuse":"Use current fixture source and existing AST extraction","freshness":"Exact canonical root, config and complete current source inventory are pinned","uncertainty_questions":[]},"reuse":[{"tier":"internal","decision":"selected","reason":"Existing fixture sources meet the declared bounded discovery requirement","evidence":["corpus"]}],"providers":[{"provider":"deterministic","capability":"Discover source ownership within exact fixture corpus","disposition":"used","reason":"Source bytes establish protocol fixture evidence without models","evidence":["corpus"]}],"impact":[{"path":".kritic/ungrep/model.json","behavior":"Generate source-bound fixture observations","checks":["source"]}],"checks":[{"id":"source","command":"cargo test --test pipeline","evidence":["corpus"]}],"commit_plan":["Retain the exact fixture with its protocol regression"],"framings":[],"graph":[]}),
    );
}
