use schemars::JsonSchema;
use serde::Deserialize;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExecutionParams {
    /// Deferred typed contract: {action:"schema"}, then submit/wait/cancel or mailbox operations.
    pub request: serde_json::Value,
}
