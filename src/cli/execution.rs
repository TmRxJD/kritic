//! JSON contracts shared by the CLI and deferred MCP endpoints.
use clap::Args;
use std::io::Read;
use std::path::PathBuf;

#[derive(Args, Debug)]
pub struct RuntimeArgs {
    /// Read a request file; omit to read JSON from stdin.
    #[arg(long)]
    pub request: Option<PathBuf>,
    #[arg(long)]
    pub schema: bool,
}

#[derive(Args, Debug)]
pub struct WorkerArgs {
    #[arg(long)]
    pub job_id: String,
    #[arg(long)]
    pub home: PathBuf,
    #[arg(long)]
    pub runs_dir: PathBuf,
}

pub async fn run(args: RuntimeArgs, mailbox: bool) -> Result<(), String> {
    let value = if args.schema {
        if args.request.is_some() {
            return Err("schema cannot execute a request file".into());
        }
        serde_json::json!({"action":"schema"})
    } else {
        let mut bytes = Vec::new();
        let input: Box<dyn Read> = match args.request {
            Some(path) => Box::new(std::fs::File::open(path).map_err(|e| e.to_string())?),
            None => Box::new(std::io::stdin()),
        };
        input
            .take(3 * 1024 * 1024 + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        if bytes.len() > 3 * 1024 * 1024 {
            return Err("execution request exceeds3MiB".into());
        }
        serde_json::from_slice(&bytes).map_err(|e| e.to_string())?
    };
    let cfg = crate::config::Config::load();
    let report = if mailbox {
        crate::mailbox::run(
            &cfg,
            serde_json::from_value(value).map_err(|e| e.to_string())?,
        )
        .await?
    } else {
        crate::jobs::run(
            &cfg,
            serde_json::from_value(value).map_err(|e| e.to_string())?,
        )
        .await?
    };
    println!(
        "{}",
        serde_json::to_string(&report).map_err(|e| e.to_string())?
    );
    Ok(())
}
