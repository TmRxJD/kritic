use kritic::{
    builder::{self, Contract, Request, Review},
    config::Config,
    proc::hidden_command,
};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
};

struct Repo(tempfile::TempDir);

impl Repo {
    fn new(source: &str) -> Self {
        let root = std::env::var_os("KRITIC_TEST_ROOT")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let fixture = Self(tempfile::tempdir_in(root).unwrap());
        fixture.git(&["init", "-q"]);
        fs::create_dir(fixture.path().join("src")).unwrap();
        fixture.source(source);
        fixture.stage();
        fixture.git(&[
            "-c",
            "user.name=Builder Fixture",
            "-c",
            "user.email=builder@example.invalid",
            "-c",
            "core.hooksPath=.git/fixture-no-hooks",
            "commit",
            "-qm",
            "fixture",
        ]);
        fixture
    }

    fn path(&self) -> &Path {
        self.0.path()
    }

    fn git(&self, args: &[&str]) {
        let result = hidden_command("git")
            .current_dir(self.path())
            .args(args)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
    }

    fn source(&self, code: &str) {
        fs::write(self.path().join("src/lib.rs"), code).unwrap();
    }
    fn stage(&self) {
        self.git(&["add", "src"]);
    }

    async fn review(&self, review: Review) -> Value {
        self.review_corpus(review, vec!["src".into()]).await
    }

    async fn review_corpus(&self, review: Review, corpus: Vec<String>) -> Value {
        builder::execute(
            &Config::load(),
            Request {
                base_dir: self.path().into(),
                corpus,
                goal: "Review function reuse within the declared contract".into(),
                review,
                use_local_model: false,
            },
        )
        .await
        .unwrap()
    }
}

#[tokio::test]
async fn unchanged_reference_and_staged_changed_function_use_same_git_snapshot() {
    let baseline = "\u{feff}#!/rust/run\npub fn checked_rows(rows: u32) -> u32 { rows + 1 }\n";
    let repo = Repo::new(baseline);
    let additions =
        "// Unicode span after café.\npub fn checked_lines(rows: u32) -> u32 { rows + 1 }\n";
    let staged = format!("{baseline}{additions}");
    repo.source(&staged);
    repo.stage();
    repo.source("pub fn worktree_only() {}\n");
    let report = repo.review(Review::StagedDiff).await;
    assert_eq!(report["source_snapshot"], "git_index");
    assert_eq!(report["coverage"]["target_count"], 1);
    assert_eq!(report["equivalence"], "unverified");
    let f = &report["findings"][0];
    assert_eq!(f["disposition"], "reuse_candidate");
    assert!(
        f["target"]["symbol"]
            .as_str()
            .unwrap()
            .ends_with("::checked_lines")
    );
    let target = &f["target"];
    let first = target["start_byte"].as_u64().unwrap() as usize;
    let last = target["end_byte"].as_u64().unwrap() as usize;
    assert_eq!(
        &staged[first..last],
        "pub fn checked_lines(rows: u32) -> u32 { rows + 1 }"
    );
    let sha = Sha256::digest(staged.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    assert_eq!(target["sha256"], sha);
    let candidate = &f["candidates"][0];
    assert!(
        candidate["source"]["symbol"]
            .as_str()
            .unwrap()
            .ends_with("::checked_rows")
    );
    assert!(
        candidate["signals"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s == "same_body_tokens")
    );
}

#[tokio::test]
async fn similar_signatures_with_different_failure_effects_stay_candidates() {
    let baseline = "pub fn read_rows(source: u32) -> Option<u32> { source.checked_add(1) }\n";
    let repo = Repo::new(baseline);
    repo.source(&format!("{baseline}pub fn read_lines(source: u32) -> Option<u32> {{ Some(source.checked_add(1).expect(\"overflow\")) }}\n"));
    repo.stage();
    let report = repo.review(Review::StagedDiff).await;
    let candidate = &report["findings"][0]["candidates"][0];
    let signals = candidate["signals"].as_array().unwrap();
    let counterevidence = candidate["counterevidence"].as_array().unwrap();
    assert!(signals.iter().any(|v| v == "same_signature_types"));
    assert!(
        counterevidence
            .iter()
            .any(|v| v == "observed_effect_or_failure_syntax_differs")
    );
    assert_eq!(report["equivalence"], "unverified");
}

fn niche() -> Review {
    Review::BeforeEdit {
        contract: Box::new(Contract {
            purpose: "Calculate triangular indexing".into(),
            signature: "fn triangle(depth: RowDepth) -> RowOffset".into(),
            inputs: "Depth within the triangular table".into(),
            defaults: "None".into(),
            output: "Row offset".into(),
            errors: "None within the allowed range".into(),
            effects_and_ownership: "Pure; no shared mutable state".into(),
            call_example: "triangle(4)".into(),
            variants: vec![],
        }),
    }
}

#[tokio::test]
async fn shortlist_absence_and_mixed_missing_selectors_do_not_establish_niche() {
    let repo = Repo::new("pub fn square(x: u32) -> u32 { x * x }\n");
    let result = repo.review(niche()).await;
    assert_eq!(
        result["findings"][0]["disposition"],
        "insufficient_evidence"
    );
    assert_eq!(result["coverage"]["inventory_complete"], true);
    let result = repo
        .review_corpus(niche(), vec!["src".into(), "unused".into()])
        .await;
    assert_eq!(
        result["findings"][0]["disposition"],
        "insufficient_evidence"
    );
    assert_eq!(result["coverage"]["inventory_complete"], false);
    assert!(has_gap(
        &result,
        "unused: declared corpus selector has no tracked post-image"
    ));
}

#[tokio::test]
async fn repository_format_and_multiple_proposed_variants_are_exposed() {
    let repo = Repo::new("pub fn square(x: u32) -> u32 { x * x }\n");
    fs::create_dir(repo.path().join(".kritic")).unwrap();
    fs::write(
        repo.path().join(".kritic/repository.toml"),
        r#"
version=1
[builder]
owner="src/"
format="Use named input fields and explicitly documented defaults"
examples=["src/lib.rs"]
"#,
    )
    .unwrap();
    let Review::BeforeEdit { mut contract } = niche() else {
        unreachable!()
    };
    contract.variants = vec!["Grid row offset".into(), "Compact triangular buffer".into()];
    let result = repo.review(Review::BeforeEdit { contract }).await;
    assert_eq!(result["findings"][0]["disposition"], "builder_candidate");
    assert_eq!(result["repository_convention"]["owner"], "src/");
}

fn has_gap(report: &Value, expected: &str) -> bool {
    report["coverage"]["gap_sample"]
        .as_array()
        .unwrap()
        .iter()
        .any(|entry| entry.as_str().unwrap().contains(expected))
}

#[tokio::test]
async fn staged_binary_diff_reports_missing_function_hunks() {
    let repo = Repo::new("pub fn old() {}\n");
    fs::write(repo.path().join(".gitattributes"), "src/lib.rs -diff\n").unwrap();
    repo.git(&["add", ".gitattributes"]);
    repo.source("pub fn new() {}\n");
    repo.stage();
    let report = repo.review(Review::StagedDiff).await;
    assert_eq!(report["coverage"]["target_count"], 0);
    assert_eq!(report["coverage"]["inventory_complete"], false);
    assert!(has_gap(
        &report,
        "staged binary diff has no Rust function hunks"
    ));
}

#[tokio::test]
async fn deleted_function_does_not_become_the_next_surviving_function() {
    let repo = Repo::new("pub fn deleted() {}\npub fn next() {}\n");
    repo.source("pub fn next() {}\n");
    repo.stage();
    let report = repo.review(Review::StagedDiff).await;
    assert_eq!(report["coverage"]["target_count"], 0);
    assert!(report["findings"].as_array().unwrap().is_empty());
    assert!(has_gap(
        &report,
        "staged hunk has no supported current function"
    ));
}

#[tokio::test]
async fn deletion_inside_a_surviving_function_keeps_its_identity() {
    let repo = Repo::new(
        "pub fn remain() -> u32 {\n    let subtotal = 2;\n    let _ = 3;\n    subtotal + 4\n}\n",
    );
    repo.source("pub fn remain() -> u32 {\n    let subtotal = 2;\n    subtotal + 4\n}\n");
    repo.stage();
    let report = repo.review(Review::StagedDiff).await;
    assert_eq!(report["coverage"]["target_count"], 1);
    assert!(
        report["findings"][0]["target"]["symbol"]
            .as_str()
            .unwrap()
            .ends_with("::remain")
    );
}

#[tokio::test]
async fn inherent_enum_method_is_a_staged_function_target() {
    let baseline = "pub enum Phase { Start }\n";
    let repo = Repo::new(baseline);
    repo.source(&format!(
        "{baseline}impl Phase {{ pub fn label(&self) -> u32 {{ 1 }} }}\n"
    ));
    repo.stage();
    let report = repo.review(Review::StagedDiff).await;
    assert_eq!(report["coverage"]["target_count"], 1);
    assert!(
        report["findings"][0]["target"]["symbol"]
            .as_str()
            .unwrap()
            .ends_with("::Phase::label")
    );
}

#[tokio::test]
async fn matching_types_survive_disjoint_vocabulary() {
    let repo = Repo::new("pub fn alpha(vest: u32) -> u32 { vest }\n");
    let Review::BeforeEdit { mut contract } = niche() else {
        unreachable!()
    };
    contract.signature = "fn omega(north: u32) -> u32".into();
    let report = repo.review(Review::BeforeEdit { contract }).await;
    assert_eq!(report["findings"][0]["disposition"], "reuse_candidate");
    assert_eq!(
        report["findings"][0]["candidates"][0]["signals"],
        serde_json::json!(["same_signature_types"])
    );
}

#[tokio::test]
async fn niche_candidate_requires_specific_call_and_effect_differences() {
    let baseline = "pub fn persist_grid(value: u32) -> u32 { value + 1 }\n";
    let repo = Repo::new(baseline);
    repo.source(&format!(
        "{baseline}pub fn persist_grid_state(data: Option<u64>) -> Option<u64> {{ data?; data }}\n"
    ));
    repo.stage();
    let report = repo.review(Review::StagedDiff).await;
    assert_eq!(report["findings"][0]["disposition"], "niche_candidate");
    let counterevidence = report["findings"][0]["candidates"][0]["counterevidence"]
        .as_array()
        .unwrap();
    assert!(
        counterevidence
            .iter()
            .any(|v| v == "signature_types_or_call_shape_differ")
    );
    assert!(
        counterevidence
            .iter()
            .any(|v| v == "observed_effect_or_failure_syntax_differs")
    );
    assert_eq!(report["equivalence"], "unverified");
}
