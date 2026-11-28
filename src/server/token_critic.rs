use schemars::JsonSchema;
use serde::Deserialize;

#[derive(Debug, Deserialize, JsonSchema)]
pub struct TokenCriticParams {
    /// Deferred contract: {"schema":true}, or a project base_dir and optional session/window bounds.
    pub request: serde_json::Value,
}
