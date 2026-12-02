//! Opt-in focus check and incremental observation protocol.
use clap::{Args, Subcommand};
use std::{io::Read, path::PathBuf, sync::Arc};

#[derive(Debug, Args)]
pub struct FocusArgs {
    #[command(subcommand)]
    operation: Operation,
}

#[derive(Debug, Subcommand)]
enum Operation {
    /// Print the request, stream and response schemas.
    Schema,
    /// Read one JSON request and print a report with a resumable checkpoint.
    Check {
        /// JSON file, or read stdin when omitted.
        #[arg(long)]
        request: Option<PathBuf>,
    },
    /// Keep an enrolled observation stream and its advisory queue current.
    Observe {
        #[arg(long)]
        request: PathBuf,
        #[arg(long)]
        state: String,
        #[arg(long)]
        notice: String,
        #[arg(long, default_value_t = 500)]
        interval_ms: u64,
        #[arg(long)]
        once: bool,
    },
}

impl FocusArgs {
    pub fn is_schema(&self) -> bool {
        matches!(self.operation, Operation::Schema)
    }
}

pub async fn run(args: FocusArgs) -> Result<(), String> {
    if matches!(args.operation, Operation::Schema) {
        println!(
            "{}",
            serde_json::to_string_pretty(&crate::focus::schema()).map_err(|e| e.to_string())?
        );
        return Ok(());
    }
    let config = crate::config::Config::load();
    if !config.tool_enabled("focus_critic") {
        return Err(
            "focus capability is disabled; set capabilities.focus=true or KRITIC_CAP_FOCUS=true"
                .into(),
        );
    }
    let request = match args.operation {
        Operation::Check { request } => request,
        Operation::Observe {
            request,
            state,
            notice,
            interval_ms,
            once,
        } => {
            let kev = crate::kev::KevClient::new(Arc::new(config));
            return crate::focus::observer::watch(
                &request,
                &state,
                &notice,
                interval_ms,
                once,
                &kev,
            )
            .await;
        }
        Operation::Schema => return Ok(()),
    };
    let reader: Box<dyn Read> = match request {
        Some(path) => Box::new(std::fs::File::open(path).map_err(|e| e.to_string())?),
        None => Box::new(std::io::stdin().lock()),
    };
    let mut buf = Vec::new();
    reader
        .take(131_073)
        .read_to_end(&mut buf)
        .map_err(|e| e.to_string())?;
    if buf.len() > 131_072 {
        return Err("Focus request exceeds 128 KiB".into());
    }
    let input = serde_json::from_slice(&buf).map_err(|e| e.to_string())?;
    let Some(request) = crate::focus::parse_request(input)? else {
        println!(
            "{}",
            serde_json::to_string_pretty(&crate::focus::schema()).map_err(|e| e.to_string())?
        );
        return Ok(());
    };
    let kev = request
        .use_model
        .then(|| crate::kev::KevClient::new(Arc::new(config)));
    let report = crate::focus::execute(request, kev.as_ref()).await?;
    println!(
        "{}",
        serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?
    );
    Ok(())
}
