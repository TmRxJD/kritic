//! Closed, byte-bounded wire contracts. Interpretation remains subordinate to source.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::path::Path;

pub const VERSION: &str = "kritic.pipeline.v1";
pub const MAX_INPUT: usize = 256 * 1024;

fn json_error(error: serde_json::Error) -> String {
    let category = match error.classify() {
        serde_json::error::Category::Io => "io",
        serde_json::error::Category::Syntax => "syntax",
        serde_json::error::Category::Data => "data",
        serde_json::error::Category::Eof => "eof",
    };
    // Serde's Display can echo untrusted field names and enum values. Preserve
    // diagnostic class/location without retaining any rejected source text.
    format!(
        "invalid_request: json_{category} line={} column={}",
        error.line(),
        error.column()
    )
}

pub(crate) fn diagnostic(message: &str) -> serde_json::Value {
    if let Some(rest) = message.strip_prefix("invalid_request: json_") {
        let mut words = rest.split_ascii_whitespace();
        let category = words.next().unwrap_or("data");
        let line = words
            .next()
            .and_then(|s| s.strip_prefix("line="))
            .and_then(|s| s.parse::<u64>().ok());
        let column = words
            .next()
            .and_then(|s| s.strip_prefix("column="))
            .and_then(|s| s.parse::<u64>().ok());
        serde_json::json!({"code":"invalid_request","category":category,"location":{"line":line,"column":column}})
    } else {
        serde_json::json!({"code":if message.starts_with("unsupported_version") {"unsupported_version"} else {"invalid_request"},"category":"envelope_semantics","location":null})
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Source {
    pub original_prompt: String,
    pub authority_ref: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Scope {
    pub cwd: String,
    pub read: Vec<String>,
    pub write: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Capability {
    Read,
    Write,
    Command,
    Network,
    GitCommit,
    GitPush,
    Publish,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Interpretation {
    pub goal: String,
    pub scope: Scope,
    pub constraints: Vec<String>,
    pub completion_criteria: Vec<String>,
    pub requested_capabilities: Vec<Capability>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Submit {
    pub job_id: String,
    pub source: Source,
    pub interpretation: Interpretation,
    pub input_revision: String,
    pub policy_ref: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    Submit(Box<Submit>),
    Status { job_id: String },
    Result { job_id: String },
    Inspect { job_id: String },
    Project { job_id: String, through: u64 },
    Advance { job_id: String, wait_ms: u64 },
    Cancel { job_id: String },
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Request {
    pub api_version: String,
    #[serde(flatten)]
    pub action: Action,
}

fn text(value: &str, max: usize, name: &str) -> Result<(), String> {
    if value.trim().is_empty() || value.len() > max {
        return Err(format!("{name} requires 1..{max} UTF-8 bytes"));
    }
    Ok(())
}

pub fn decode(bytes: &[u8]) -> Result<Request, String> {
    if bytes.len() > MAX_INPUT {
        return Err("pipeline request exceeds 256 KiB".into());
    }
    // Parse version first so unsupported clients get a stable version error.
    let value: serde_json::Value = serde_json::from_slice(bytes).map_err(json_error)?;
    if value["api_version"] != VERSION {
        return Err("unsupported_version: expected kritic.pipeline.v1".into());
    }
    // Flatten cannot enforce unknown envelope fields reliably; validate the exact keys here.
    let allowed: &[&str] = match value["action"].as_str() {
        Some("submit") => &[
            "api_version",
            "action",
            "job_id",
            "source",
            "interpretation",
            "input_revision",
            "policy_ref",
        ],
        Some("status" | "result" | "inspect" | "cancel") => &["api_version", "action", "job_id"],
        Some("advance") => &["api_version", "action", "job_id", "wait_ms"],
        Some("project") => &["api_version", "action", "job_id", "through"],
        _ => return Err("invalid_request: unknown pipeline action".into()),
    };
    if value
        .as_object()
        .is_none_or(|o| o.keys().any(|key| !allowed.contains(&key.as_str())))
    {
        return Err("invalid_request: unknown envelope field".into());
    }
    let request: Request = serde_json::from_slice(bytes).map_err(json_error)?;
    let id = match &request.action {
        Action::Submit(s) => {
            text(&s.source.original_prompt, 65536, "original_prompt")?;
            text(&s.source.authority_ref, 2000, "authority_ref")?;
            text(&s.input_revision, 256, "input_revision")?;
            text(&s.policy_ref, 2000, "policy_ref")?;
            text(&s.interpretation.goal, 2000, "goal")?;
            if !(1..=8).contains(&s.interpretation.completion_criteria.len()) {
                return Err("completion_criteria requires 1..8 entries".into());
            }
            for criterion in &s.interpretation.completion_criteria {
                text(criterion, 600, "completion criterion")?;
            }
            let scope = &s.interpretation.scope;
            if scope.read.len() > 64
                || scope.write.len() > 64
                || s.interpretation.constraints.len() > 64
            {
                return Err("scope and constraints require at most 64 entries each".into());
            }
            for path in std::iter::once(&scope.cwd)
                .chain(&scope.read)
                .chain(&scope.write)
            {
                text(path, 4096, "scope path")?;
                if !Path::new(path).is_absolute() {
                    return Err("scope paths must be absolute".into());
                }
            }
            &s.job_id
        }
        Action::Status { job_id }
        | Action::Result { job_id }
        | Action::Inspect { job_id }
        | Action::Project { job_id, .. }
        | Action::Cancel { job_id } => job_id,
        Action::Advance { job_id, wait_ms } => {
            if *wait_ms > 60000 {
                return Err("advance wait_ms must be 0..60000".into());
            }
            job_id
        }
    };
    crate::jobs::store::id(id)?;
    Ok(request)
}

pub fn schema() -> serde_json::Value {
    serde_json::json!({"api_version":VERSION,"status":"governed_execution","request":schemars::schema_for!(Request),"supported_actions":["submit","status","result","inspect","project","advance","cancel"],"deferred_actions":["events","fork"],"execution_enabled":"opt-in pinned policy and configured gate adapters"})
}
