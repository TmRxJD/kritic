//! Deterministic CLI over the same evidence codec and review path as MCP.
use clap::{Args, Subcommand};
use std::{io::Read, path::PathBuf};

#[derive(Debug, Args)]
pub struct ConfigCriticArgs {
    #[command(subcommand)]
    action: Command,
}

impl ConfigCriticArgs {
    pub fn is_diagnostic(&self) -> bool {
        matches!(self.action, Command::Schema | Command::Native)
    }
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Print the versioned schemas.
    Schema,
    /// Check source ownership and optionally compare both pinned run artifacts.
    Review {
        /// Absolute JSON request file or '-' for stdin.
        #[arg(long)]
        request: PathBuf,
    },
    /// Show the startup resolver's allowlisted typed settings and provenance.
    Native,
}

pub fn run(args: ConfigCriticArgs) -> Result<(), String> {
    use crate::config_critic::{self, EvidenceStatus, MAX_REQUEST_BYTES};
    match args.action {
        Command::Schema => print(&config_critic::schema()),
        Command::Native => {
            let cfg = crate::config::Config::load();
            print(&serde_json::json!({
                "scope": "startup_resolution_only",
                "allowlisted_settings": cfg.config_resolution,
                "startup_errors_count": cfg.config_errors.len()
            }))
        }
        Command::Review { request } => {
            let mut raw = Vec::new();
            if request.as_os_str() == "-" {
                std::io::stdin()
                    .take(MAX_REQUEST_BYTES as u64 + 1)
                    .read_to_end(&mut raw)
                    .map_err(|e| e.to_string())?;
            } else {
                raw = crate::pipeline::context::read(&request, MAX_REQUEST_BYTES)?;
            }
            if raw.len() > MAX_REQUEST_BYTES {
                return Err("config critic request exceeds 32 KiB".into());
            }
            let request: config_critic::Request = serde_json::from_slice(&raw)
                .map_err(|_| "request does not conform to the config critic schema")?;
            let report = config_critic::execute(&request)?;
            print(&report)?;
            if report.source_status != EvidenceStatus::Match
                || (request.comparison.is_some() && report.parity != EvidenceStatus::Match)
            {
                return Err("Configuration audit requires review; see findings above".into());
            }
            Ok(())
        }
    }
}

fn print(value: &impl serde::Serialize) -> Result<(), String> {
    println!(
        "{}",
        serde_json::to_string_pretty(value).map_err(|e| e.to_string())?
    );
    Ok(())
}
