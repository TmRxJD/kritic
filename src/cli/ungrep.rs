use clap::{Args, Subcommand};
use std::{io::Read, path::PathBuf};
#[derive(Debug, Args)]
pub struct UngrepArgs {
    #[arg(long, default_value = ".", global = true)]
    base_dir: String,
    #[arg(long)]
    config: Option<String>,
    #[arg(long)]
    rebaseline_reason: Option<String>,
    #[arg(long, global = true)]
    use_kev: bool,
    #[arg(long)]
    full: bool,
    #[command(subcommand)]
    action: Option<Action>,
}
#[derive(Debug, Subcommand)]
enum Action {
    /// Activate existing compartment knowledge, not conversation history.
    Activate {
        #[arg(long = "compartment")]
        compartments: Vec<String>,
        #[arg(long)]
        question: Option<String>,
        #[arg(long, default_value_t = 6000)]
        max_bytes: usize,
    },
    /// Inspect the neighborhood before inserting proposed content.
    Continuity {
        #[arg(long)]
        path: String,
        #[arg(long, conflicts_with = "line")]
        anchor: Option<String>,
        #[arg(long)]
        line: Option<usize>,
        #[arg(long)]
        expected_sha256: Option<String>,
        #[arg(long, default_value_t = 80)]
        before: usize,
        #[arg(long, default_value_t = 80)]
        after: usize,
        #[arg(long, default_value_t = 16000)]
        max_bytes: usize,
        #[arg(long, conflicts_with = "proposal_file")]
        proposal: Option<String>,
        #[arg(long)]
        proposal_file: Option<PathBuf>,
    },
    /// Query evidence-backed compartment relationships using a bounded JSON request.
    Relationships {
        #[arg(long)]
        request: PathBuf,
    },
    /// Explicit authorized typed project-memory import (never executes remembered actions).
    MemoryImport {
        #[arg(long)]
        request: PathBuf,
    },
    /// Reconstruct typed memory from exact authorized compartments.
    MemoryActivate {
        #[arg(long)]
        request: PathBuf,
    },
    /// Run a bounded evidence trace using a JSON request (see docs/ungrep.md).
    Trace {
        #[arg(long)]
        request: PathBuf,
    },
}
fn input(path: &std::path::Path) -> Result<String, String> {
    let mut text = String::new();
    std::fs::File::open(path)
        .map_err(|e| e.to_string())?
        .take(64001)
        .read_to_string(&mut text)
        .map_err(|e| e.to_string())?;
    if text.len() > 64000 {
        return Err("Ungrep input file exceeds 64000 bytes".into());
    }
    Ok(text)
}
pub async fn run(a: UngrepArgs) -> Result<(), String> {
    let compact_output = matches!(
        &a.action,
        Some(
            Action::Activate { .. } | Action::Relationships { .. } | Action::MemoryActivate { .. }
        )
    );
    let kev = crate::kev::KevClient::new(std::sync::Arc::new(crate::config::Config::load()));
    if a.action.is_some() && (a.config.is_some() || a.rebaseline_reason.is_some() || a.full) {
        return Err("--config, --rebaseline-reason and --full apply only to analysis, not activation/continuity/trace".into());
    }
    let value = match a.action {
        None => {
            let report = crate::ungrep::execute(
                crate::ungrep::Request {
                    base_dir: a.base_dir,
                    config_path: a.config,
                    rebaseline_reason: a.rebaseline_reason,
                    use_kev: a.use_kev,
                },
                &kev,
            )
            .await?;
            serde_json::to_value(if a.full {
                report
            } else {
                crate::ungrep::compact(report)
            })
            .map_err(|e| e.to_string())?
        }
        Some(Action::Activate {
            compartments,
            question,
            max_bytes,
        }) => serde_json::to_value(
            crate::ungrep::context::execute(
                crate::ungrep::context::Request {
                    base_dir: a.base_dir,
                    compartments,
                    question,
                    use_kev: a.use_kev,
                    max_bytes,
                },
                &kev,
            )
            .await?,
        )
        .map_err(|e| e.to_string())?,
        Some(Action::Continuity {
            path,
            anchor,
            line,
            expected_sha256,
            before,
            after,
            max_bytes,
            proposal,
            proposal_file,
        }) => {
            let proposal = match proposal_file {
                Some(path) => Some(input(&path)?),
                None => proposal,
            };
            let req = crate::ungrep::continuity::Request {
                base_dir: a.base_dir,
                path,
                anchor,
                line,
                expected_sha256,
                before,
                after,
                max_bytes,
                proposal,
            };
            serde_json::to_value(
                crate::telemetry::spawn_blocking(move || crate::ungrep::continuity::execute(&req))
                    .await
                    .map_err(|e| e.to_string())??,
            )
            .map_err(|e| e.to_string())?
        }
        Some(Action::Relationships { request }) => {
            let mut value: serde_json::Value =
                serde_json::from_str(&input(&request)?).map_err(|e| e.to_string())?;
            let object = value
                .as_object_mut()
                .ok_or("Relationship request must be a JSON object")?;
            if let Some(base) = object.get("base_dir") {
                if base.as_str() != Some(&a.base_dir) {
                    return Err("Relationship request base_dir must match --base-dir".into());
                }
            } else {
                object.insert("base_dir".into(), serde_json::Value::String(a.base_dir));
            }
            let request: crate::ungrep::relationships::Request =
                serde_json::from_value(value).map_err(|e| e.to_string())?;
            serde_json::to_value(
                crate::telemetry::spawn_blocking(move || {
                    crate::ungrep::relationships::execute(&request)
                })
                .await
                .map_err(|e| e.to_string())??,
            )
            .map_err(|e| e.to_string())?
        }
        Some(action @ (Action::MemoryImport { .. } | Action::MemoryActivate { .. })) => {
            let (path, importing) = match action {
                Action::MemoryImport { request } => (request, true),
                Action::MemoryActivate { request } => (request, false),
                _ => unreachable!("matched memory action"),
            };
            let mut value: serde_json::Value =
                serde_json::from_str(&input(&path)?).map_err(|e| e.to_string())?;
            let object = value
                .as_object_mut()
                .ok_or("Memory request must be a JSON object")?;
            if let Some(base) = object.get("base_dir") {
                if base.as_str() != Some(&a.base_dir) {
                    return Err("Memory request base_dir must match --base-dir".into());
                }
            } else {
                object.insert("base_dir".into(), serde_json::Value::String(a.base_dir));
            }
            crate::telemetry::spawn_blocking(move || {
                if importing {
                    let request = serde_json::from_value(value).map_err(|e| e.to_string())?;
                    serde_json::to_value(crate::ungrep::memory::import(&request)?)
                        .map_err(|e| e.to_string())
                } else {
                    let request = serde_json::from_value(value).map_err(|e| e.to_string())?;
                    serde_json::to_value(crate::ungrep::memory_context::execute(&request)?)
                        .map_err(|e| e.to_string())
                }
            })
            .await
            .map_err(|e| e.to_string())??
        }
        Some(Action::Trace { request }) => {
            let mut value: serde_json::Value =
                serde_json::from_str(&input(&request)?).map_err(|e| e.to_string())?;
            let object = value
                .as_object_mut()
                .ok_or("Trace request must be a JSON object")?;
            if let Some(base) = object.get("base_dir") {
                if base.as_str() != Some(&a.base_dir) {
                    return Err("Trace request base_dir must match --base-dir".into());
                }
            } else {
                object.insert("base_dir".into(), serde_json::Value::String(a.base_dir));
            }
            let request: crate::ungrep::trace::Request =
                serde_json::from_value(value).map_err(|e| e.to_string())?;
            serde_json::to_value(
                crate::telemetry::spawn_blocking(move || crate::ungrep::trace::execute(&request))
                    .await
                    .map_err(|e| e.to_string())??,
            )
            .map_err(|e| e.to_string())?
        }
    };
    println!(
        "{}",
        if compact_output {
            serde_json::to_string(&value)
        } else {
            serde_json::to_string_pretty(&value)
        }
        .map_err(|e| e.to_string())?
    );
    Ok(())
}
