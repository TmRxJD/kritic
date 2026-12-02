use super::source::Snapshot;
use crate::pipeline::context::Pin;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::PathBuf};

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub base_dir: PathBuf,
    pub comparison: Option<Comparison>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Comparison {
    /// Digest of the shared fixture, mode, phase, time/window and other non-key run inputs.
    pub context_sha256: String,
    pub id: String,
    pub left: RunPin,
    pub right: RunPin,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RunPin {
    pub artifact: Pin,
    /// Independent expected executable digest, recorded by the launcher.
    pub build_sha256: String,
    pub source_revision: String,
    pub run_id: String,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Convention {
    pub version: u32,
    pub canonical_file: String,
    pub source_files: Vec<String>,
    pub keys: BTreeMap<String, Key>,
    /// Reviewed exceptions for runtime state, constants or private configuration.
    #[serde(default)]
    pub exclusions: Vec<Exclusion>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Key {
    pub owner: String,
    pub meaning: String,
    pub unit: String,
    pub value_type: ValueType,
    /// All default and override resolution sites live in the canonical file.
    pub default_anchor: String,
    /// Low-to-high precedence after the implicit default.
    #[serde(default)]
    pub overrides: Vec<Override>,
    pub consumers: BTreeMap<String, Consumer>,
    pub signals: Vec<Signal>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Override {
    pub id: String,
    pub kind: OverrideKind,
    /// Name or selector only. No values, commands or credentials.
    pub selector: String,
    pub anchor: String,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum OverrideKind {
    File,
    Environment,
    Cli,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Consumer {
    pub left: Boundary,
    pub right: Boundary,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Boundary {
    pub site: Site,
    pub transform: Transform,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Transform {
    Identity,
    /// Exact integer unit conversion with overflow detection.
    MultiplyInteger {
        factor: i64,
        unit: String,
    },
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Signal {
    pub kind: SignalKind,
    pub pattern: String,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum SignalKind {
    Definition,
    DirectRead,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Exclusion {
    pub key: String,
    pub site: Site,
    pub class: ExclusionClass,
    pub reason: String,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ExclusionClass {
    RuntimeState,
    DerivedValue,
    FixedConstant,
    TestFixture,
    DifferentMeaning,
    PrivateConfiguration,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Site {
    pub path: String,
    /// A unique source substring on exactly one line. Used for location, never echoed.
    pub anchor: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ValueType {
    Boolean,
    Integer,
    Number,
    String,
}

impl ValueType {
    pub(super) fn matches(self, value: &serde_json::Value) -> bool {
        match self {
            Self::Boolean => value.is_boolean(),
            Self::Integer => value.as_i64().is_some(),
            Self::Number => value.is_number(),
            Self::String => value.as_str().is_some_and(|s| s.len() <= 1024),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Location {
    pub path: String,
    pub line: usize,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceStatus {
    Match,
    Mismatch,
    Unknown,
}

#[derive(Debug, Serialize)]
pub struct Finding {
    pub code: &'static str,
    pub detail: &'static str,
    pub status: EvidenceStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub consumer: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub location: Option<Location>,
}

impl Finding {
    pub(super) fn new(code: &'static str, detail: &'static str, status: EvidenceStatus) -> Self {
        Self {
            code,
            detail,
            status,
            key: None,
            role: None,
            consumer: None,
            location: None,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct Report {
    pub tool: &'static str,
    pub approval: Option<bool>,
    pub coverage: &'static str,
    pub source_status: EvidenceStatus,
    pub parity: EvidenceStatus,
    pub source_snapshot_sha256: String,
    pub files_reviewed: usize,
    pub keys_reviewed: usize,
    pub keys: BTreeMap<String, super::source::KeyReport>,
    pub consumers_checked: usize,
    pub runs: BTreeMap<&'static str, super::evidence::RunSummary>,
    pub findings: Vec<Finding>,
    pub findings_count: usize,
    pub full_result: Option<String>,
    #[serde(skip)]
    pub(super) pair_verified: bool,
}

impl Report {
    pub(super) fn new(snapshot: Snapshot) -> Self {
        Self {
            tool: "config_critic",
            approval: None,
            coverage: "Declared files, source signals and required producer boundaries only; no process attestation, whole-project coverage or semantic approval.",
            source_status: status(&snapshot.findings),
            parity: EvidenceStatus::Unknown,
            source_snapshot_sha256: snapshot.sha256,
            files_reviewed: snapshot.files_reviewed,
            keys_reviewed: snapshot.keys.len(),
            keys: snapshot.keys,
            consumers_checked: 0,
            runs: BTreeMap::new(),
            findings: snapshot.findings,
            findings_count: 0,
            full_result: None,
            pair_verified: false,
        }
    }

    pub(super) fn finalize(&mut self) {
        self.findings_count = self.findings.len();
        self.parity = status(&self.findings);
        if self.parity == EvidenceStatus::Match && !self.pair_verified {
            self.parity = EvidenceStatus::Unknown;
        }
    }
}

fn status(findings: &[Finding]) -> EvidenceStatus {
    if findings
        .iter()
        .any(|item| item.status == EvidenceStatus::Mismatch)
    {
        EvidenceStatus::Mismatch
    } else if findings.is_empty() {
        EvidenceStatus::Match
    } else {
        EvidenceStatus::Unknown
    }
}
