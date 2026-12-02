use super::*;

// Retained disposable fixtures: no broad cleanup and no repository/source mutation.
fn fixture(source: &str) -> PathBuf {
    let scratch = crate::test_support::fixture_root("kritic-continuity-test-20261130");
    fs::create_dir_all(&scratch).unwrap();
    let path = tempfile::Builder::new()
        .prefix("case-")
        .tempdir_in(&scratch)
        .unwrap()
        .keep();
    fs::write(path.join(".scratch.json"), serde_json::to_vec(&serde_json::json!({
        "owner": "kritic-continuity-tests", "purpose": "Disposable bounded continuity regression fixture",
        "created": chrono::Utc::now().to_rfc3339(), "disposable": true,
    })).unwrap()).unwrap();
    fs::write(path.join("guide.md"), source).unwrap();
    path
}

fn request(root: &Path) -> Request {
    Request {
        base_dir: root.to_string_lossy().into_owned(),
        path: "guide.md".into(),
        anchor: Some("INSERT".into()),
        line: None,
        expected_sha256: None,
        before: 80,
        after: 80,
        max_bytes: 16_000,
        proposal: None,
    }
}

#[test]
fn stale_hash_rejects_before_persisting() {
    let root = fixture("## First section\nINSERT\n");
    let mut query = request(&root);
    query.expected_sha256 = Some(super::super::hash(b"old source"));
    assert_eq!(
        execute(&query).unwrap_err(),
        "Continuity source hash is stale; refresh the insertion anchor"
    );
    assert!(!root.join(".kritic").exists());
}

#[test]
fn literal_anchor_must_be_unique_even_when_matches_overlap() {
    let root = fixture("aaa\n");
    let mut query = request(&root);
    query.anchor = Some("aa".into());
    assert_eq!(
        execute(&query).unwrap_err(),
        "Continuity anchor is ambiguous"
    );
    query.anchor = Some("missing".into());
    assert_eq!(
        execute(&query).unwrap_err(),
        "Continuity anchor was not found"
    );
    query.anchor = Some(String::new());
    assert_eq!(
        execute(&query).unwrap_err(),
        "Continuity anchor must not be empty"
    );
}

#[test]
fn exact_one_anchor_and_valid_one_based_line_are_required() {
    let root = fixture("one\ntwo\n");
    let mut query = request(&root);
    query.line = Some(1);
    assert!(execute(&query).unwrap_err().contains("exactly one"));
    query.anchor = None;
    query.line = Some(0);
    assert!(execute(&query).unwrap_err().contains("one-based"));
    query.line = Some(3);
    assert!(execute(&query).unwrap_err().contains("outside the source"));
    query.line = Some(2);
    let report = execute(&query).unwrap();
    assert_eq!(report.anchor_start_line, 2);
}

#[test]
fn paths_cannot_escape_or_use_alternate_stream_syntax() {
    let root = fixture("INSERT\n");
    let mut query = request(&root);
    for bad in [
        "../guide.md",
        "sub/../../guide.md",
        "C:/guide.md",
        "guide.md:stream",
        "/guide.md",
        "./guide.md",
        "sub//guide.md",
    ] {
        query.path = bad.into();
        assert!(execute(&query).is_err(), "accepted invalid path {bad}");
    }
    assert!(!root.join(".kritic").exists());
}

#[cfg(unix)]
#[test]
fn symlink_directory_cannot_escape_the_repository() {
    let root = fixture("INSERT\n");
    let outside = fixture("INSERT\n");
    std::os::unix::fs::symlink(&outside, root.join("escape")).unwrap();
    let mut query = request(&root);
    query.path = "escape/guide.md".into();
    assert!(execute(&query).is_err());
}

#[test]
fn context_respects_utf8_byte_limit_and_retains_whole_anchor_lines() {
    let root = fixture("préface\nINSERT\nnext line\nlast line\n");
    let mut query = request(&root);
    query.max_bytes = 16;
    let report = execute(&query).unwrap();
    assert_eq!(report.profile.context, "préface\nINSERT\n");
    assert!(report.profile.context.len() <= 16);
    assert!(report.context_truncated);
    assert_eq!((report.profile.start_line, report.profile.end_line), (1, 2));
    query.max_bytes = 6;
    assert!(
        execute(&query)
            .unwrap_err()
            .contains("anchor lines exceed max_bytes")
    );
}

#[test]
fn multiline_anchor_is_retained_even_without_surrounding_lines() {
    let root = fixture("before\nalpha\nbeta\nafter\n");
    let mut query = request(&root);
    query.anchor = Some("alpha\nbeta".into());
    query.before = 0;
    query.after = 0;
    let report = execute(&query).unwrap();
    assert_eq!(report.profile.context, "alpha\nbeta\n");
    assert_eq!((report.anchor_start_line, report.anchor_end_line), (2, 3));
    assert!(!report.context_truncated);
}

#[test]
fn proposal_findings_require_repeated_local_heading_and_fence_evidence() {
    let root = fixture(
        "## First section\n```rust\nlet x = 1;\n```\n## Second section\n```rust\nlet y = 2;\n```\nINSERT\n",
    );
    let mut query = request(&root);
    query.proposal = Some("# Different Title\n```python\nprint(1)\n```\n".into());
    let report = execute(&query).unwrap();
    assert!(report.advisory);
    assert_eq!(report.approval_effect, "none");
    for kind in [
        "local_heading_depth_mismatch",
        "local_heading_case_mismatch",
        "local_fence_language_mismatch",
    ] {
        let finding = report
            .findings
            .iter()
            .find(|finding| finding.kind == kind)
            .unwrap();
        assert_eq!(finding.supporting_source_lines.len(), 2);
    }
    query.proposal = Some("## Third section\n```rust\nlet z = 3;\n```\n".into());
    let conforming = execute(&query).unwrap();
    assert!(conforming.findings.is_empty());
    assert!(conforming.reused_profile);
    assert_eq!(report.profile_id, conforming.profile_id);
}

#[test]
fn one_observation_or_mixed_local_style_cannot_impose_a_norm() {
    let root = fixture("## First section\nINSERT\n");
    let mut query = request(&root);
    query.proposal = Some("# Different Title\n".into());
    let report = execute(&query).unwrap();
    assert!(report.profile.beliefs.is_empty());
    assert!(report.findings.is_empty());
    fs::write(
        root.join("guide.md"),
        "## First section\n# Another Section\n## Third section\n# Fourth Section\nINSERT\n",
    )
    .unwrap();
    let mixed = execute(&query).unwrap();
    assert!(mixed.profile.beliefs.is_empty());
    assert!(mixed.findings.is_empty());
}

#[test]
fn fenced_headings_are_not_evidence_even_when_the_context_starts_inside_code() {
    let root = fixture("```rust\n# Fake Heading\n# Other Heading\nINSERT\n```\n");
    let mut query = request(&root);
    query.before = 2;
    query.after = 0;
    query.proposal = Some("## Another Heading\n".into());
    let report = execute(&query).unwrap();
    assert_eq!(report.profile.start_line, 2);
    assert!(report.profile.observations.is_empty());
    assert!(report.findings.is_empty());
}

#[test]
fn proposal_inside_an_existing_fence_does_not_become_a_heading() {
    let root = fixture("## First section\n## Second section\n```text\nINSERT\n```\n");
    let mut query = request(&root);
    query.proposal = Some("# Different Title\n".into());
    let report = execute(&query).unwrap();
    assert!(!report.profile.beliefs.is_empty());
    assert!(report.findings.is_empty());
}

#[test]
fn fence_closer_requires_whitespace_only_and_matching_marker() {
    let source = "```rust\n```not a closer\n# Hidden Heading\n~~~\n# Still Hidden\n```\n## Real heading\n## Other heading\n";
    let lines: Vec<_> = source.split_inclusive('\n').collect();
    let observations = markdown_observations(&lines, 0, lines.len() - 1);
    let heading_lines: Vec<_> = observations
        .iter()
        .filter(|observation| observation.dimension == "heading_depth")
        .map(|observation| observation.line)
        .collect();
    assert_eq!(heading_lines, vec![7, 8]);
}

#[test]
fn unchanged_profiles_reuse_and_source_changes_preserve_old_evidence() {
    let root = fixture("## First section\n## Second section\nINSERT\n");
    let query = request(&root);
    let first = execute(&query).unwrap();
    let first_bytes = fs::read(&first.profile_path).unwrap();
    let again = execute(&query).unwrap();
    assert!(again.reused_profile);
    assert_eq!(first.profile_id, again.profile_id);
    fs::write(
        root.join("guide.md"),
        "# First Section\n# Second Section\nINSERT\n",
    )
    .unwrap();
    let changed = execute(&query).unwrap();
    assert_ne!(changed.profile_id, first.profile_id);
    assert_eq!(changed.profile.file_id, first.profile.file_id);
    assert_eq!(changed.profile.compartment_id, first.profile.compartment_id);
    assert_eq!(fs::read(&first.profile_path).unwrap(), first_bytes);
    assert_ne!(changed.profile.source_sha256, first.profile.source_sha256);
}

#[test]
fn unrelated_file_edits_do_not_change_local_profile_or_confidence() {
    let root = fixture("## First section\n## Second section\nINSERT\n");
    let query = request(&root);
    let before = execute(&query).unwrap();
    fs::write(
        root.join("elsewhere.md"),
        "# DIFFERENT STYLE\n# UNRELATED FILE\n",
    )
    .unwrap();
    let after = execute(&query).unwrap();
    assert_eq!(before.profile_id, after.profile_id);
    assert!(after.reused_profile);
}

#[test]
fn distant_source_style_is_not_a_local_belief() {
    let root = fixture("## First section\n## Second section\nparagraph\nINSERT\n");
    let mut query = request(&root);
    query.before = 1;
    query.after = 0;
    query.proposal = Some("# Different Title\n".into());
    let report = execute(&query).unwrap();
    assert!(report.profile.beliefs.is_empty());
    assert!(report.findings.is_empty());
}

#[test]
fn immutable_profile_tampering_is_detected_without_overwriting() {
    let root = fixture("INSERT\n");
    let query = request(&root);
    let report = execute(&query).unwrap();
    fs::write(&report.profile_path, b"tampered").unwrap();
    assert_eq!(
        execute(&query).unwrap_err(),
        "Continuity immutable profile collision; existing evidence preserved"
    );
    assert_eq!(fs::read(&report.profile_path).unwrap(), b"tampered");
}

#[test]
fn context_budgets_and_proposal_size_are_validated() {
    let root = fixture("INSERT\n");
    let mut query = request(&root);
    query.before = 501;
    assert!(execute(&query).unwrap_err().contains("before/after"));
    query.before = 80;
    query.max_bytes = 64_001;
    assert!(execute(&query).unwrap_err().contains("max_bytes"));
    query.max_bytes = 16_000;
    query.proposal = Some("x".repeat(64_001));
    assert!(execute(&query).unwrap_err().contains("proposal/anchor"));
}
