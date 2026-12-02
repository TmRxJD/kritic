//! Kritic test release: advisory end-of-task review for coding agents.
//! Optional local/cloud reviewers answer typed questions; deterministic checks and real commands
//! supply facts. Deterministic approval is scoped to declared checks; visual craft assessments
//! are provisional and never confer aesthetic approval.

pub mod checks;
pub mod chunk;
pub mod cli;
pub mod clibatch;
pub mod clirun;
pub mod commit_policy;
pub mod companions;
pub mod config;
pub mod config_critic;
pub mod context;
pub use kritic_continuity as continuity;
pub mod builder;
pub mod contract;
pub mod critic;
pub mod debt;
pub mod events;
pub mod files;
pub mod focus;
pub mod framing;
pub mod gpu;
pub mod history;
pub mod history_api;
pub mod hygiene;
pub mod jobs;
pub mod kev;
pub mod kev_native;
pub mod mailbox;
pub mod map;
pub mod metrics;
pub mod model_memory;
pub mod native;
pub mod organization;
pub mod phase3;
pub mod pipeline;
pub mod plugins;
pub mod policy;
pub mod proc;
pub mod prompt;
pub mod provider;
pub mod repository;
pub mod scan;
pub mod scout;
pub mod server;
pub mod setup_guidance;
pub mod spec;
pub mod staleness;
pub mod telemetry;
pub mod token_critic;
pub mod tool_loop;
mod tool_metadata;
pub mod tools;
pub mod ui;
pub mod ungrep;
pub mod unity;
pub mod usage;
pub mod ux;
pub mod vision;
pub mod visual_quality;

#[cfg(test)]
mod test_support;
