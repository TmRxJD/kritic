//! CLI over the same bounded builder request used by MCP.
use clap::{Args, Subcommand};
use std::{io::Read, path::PathBuf};

#[derive(Debug, Args)]
pub struct BuilderArgs {
    #[command(subcommand)]
    action: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    Schema,
    Review {
        /// Absolute JSON file path, or "-" for stdin.
        #[arg(long)]
        request: PathBuf,
    },
}

pub async fn run(args: BuilderArgs) -> Result<(), String> {
    let value = match args.action {
        Command::Schema => crate::builder::schema(),
        Command::Review { request } => {
            let mut raw = Vec::new();
            if request.as_os_str() == "-" {
                std::io::stdin()
                    .take(crate::builder::MAX_REQUEST_BYTES as u64 + 1)
                    .read_to_end(&mut raw)
                    .map_err(|e| e.to_string())?;
            } else {
                raw = crate::pipeline::context::read(&request, crate::builder::MAX_REQUEST_BYTES)?;
            }
            if raw.len() > crate::builder::MAX_REQUEST_BYTES {
                return Err("builder request exceeds 32 KiB".into());
            }
            let cfg = crate::config::Config::load();
            if !cfg.tool_enabled("builder_critic") {
                return Err("builder critic is disabled by repository capability policy".into());
            }
            let request =
                serde_json::from_slice(&raw).map_err(|e| format!("builder request: {e}"))?;
            crate::builder::execute(&cfg, request).await?
        }
    };
    println!(
        "{}",
        serde_json::to_string(&value).map_err(|e| e.to_string())?
    );
    Ok(())
}
