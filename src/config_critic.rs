//! Audit project-owned configuration policy and evidence from real configuration consumers.
mod evidence;
mod source;
mod types;

use types::Finding;
pub use types::{Convention, EvidenceStatus, Report, Request};

pub const MAX_REQUEST_BYTES: usize = 32 * 1024;

/// Return the request, project policy and producer evidence schemas without opening any files.
pub fn schema() -> serde_json::Value {
    serde_json::json!({
        "config_critic_version": 1,
        "request": schemars::schema_for!(Request),
        "configuration_policy": schemars::schema_for!(Convention),
        "producer_evidence": schemars::schema_for!(evidence::RunEvidence)
    })
}

/// Audit the declared source corpus and, when supplied, both pinned run artifacts.
/// A complete report applies only to the named sources, keys and consumer boundaries.
pub fn execute(request: &Request) -> Result<Report, String> {
    let root = crate::pipeline::context::local(&request.base_dir)?;
    let policy = load_policy(&root)?;
    let snapshot = source::analyze(&root, &policy)?;
    let mut report = Report::new(snapshot);
    if let Some(comparison) = &request.comparison {
        evidence::compare(&policy, comparison, &mut report);
    } else {
        report.findings.push(Finding::new(
            "missing_pair",
            "No producer evidence pair was requested",
            EvidenceStatus::Unknown,
        ));
    }
    report.finalize();
    if report.parity == EvidenceStatus::Match
        && source::snapshot_hash(&root, &load_policy(&root)?)? != report.source_snapshot_sha256
    {
        report.source_status = EvidenceStatus::Unknown;
        report.findings.push(Finding::new(
            "source_changed",
            "Sources or policy changed during the audit",
            EvidenceStatus::Unknown,
        ));
        report.finalize();
    }
    Ok(report)
}

fn load_policy(root: &std::path::Path) -> Result<Convention, String> {
    crate::pipeline::context::local(&root.join(".kritic/repository.toml"))?;
    crate::repository::load(root, false)
        .map_err(|_| {
            "cannot load repository policy; verify .kritic/repository.toml syntax and schema"
                .to_string()
        })?
        .configuration
        .ok_or("config critic requires [configuration] in .kritic/repository.toml".into())
}
