//! Thin local CLI over the same versioned in-process request API.
use clap::{Args, Subcommand};
use serde_json::{Value, json};
use std::{io::Read, path::PathBuf};

#[derive(Debug, Args)]
pub struct PipelineArgs {
    #[command(subcommand)]
    pub action: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    Schema,
    Validate {
        #[arg(long)]
        request: PathBuf,
    },
    Submit {
        #[arg(long)]
        request: PathBuf,
    },
    Advance {
        job_id: String,
        #[arg(long, default_value_t = 30000)]
        wait_ms: u64,
    },
    Cancel {
        job_id: String,
    },
    Status {
        job_id: String,
    },
    Result {
        job_id: String,
    },
    Inspect {
        job_id: String,
    },
    Project {
        job_id: String,
        #[arg(long)]
        through: u64,
    },
}

fn input(path: &std::path::Path) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    if path == std::path::Path::new("-") {
        std::io::stdin()
            .take(crate::pipeline::intake::MAX_INPUT as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
    } else {
        bytes = crate::pipeline::context::read(path, crate::pipeline::intake::MAX_INPUT)?;
    }
    Ok(bytes)
}

pub async fn run(args: PipelineArgs) -> Result<i32, String> {
    let cfg = crate::config::Config::load();
    let decider = crate::kev::KevClient::new(std::sync::Arc::new(cfg.clone()));
    let value = match args.action {
        Command::Schema => crate::pipeline::intake::schema(),
        Command::Validate { request } => match input(&request) {
            Ok(raw) => crate::pipeline::validate(&raw),
            Err(e) => error(e),
        },
        Command::Submit { request } => match input(&request) {
            Ok(raw) => crate::pipeline::submit(&cfg, &raw, &decider).await,
            Err(e) => error(e),
        },
        command => {
            let (action, id, through) = match command {
                Command::Advance { job_id, wait_ms } => ("advance", job_id, Some(wait_ms)),
                Command::Cancel { job_id } => ("cancel", job_id, None),
                Command::Status { job_id } => ("status", job_id, None),
                Command::Result { job_id } => ("result", job_id, None),
                Command::Inspect { job_id } => ("inspect", job_id, None),
                Command::Project { job_id, through } => ("project", job_id, Some(through)),
                _ => return Err("unhandled pipeline command".into()),
            };
            let mut request =
                json!({"api_version":crate::pipeline::intake::VERSION,"action":action,"job_id":id});
            if let Some(through) = through {
                request[if action == "advance" {
                    "wait_ms"
                } else {
                    "through"
                }] = json!(through);
            }
            crate::pipeline::run(
                &cfg,
                &serde_json::to_vec(&request).map_err(|e| e.to_string())?,
                &decider,
            )
            .await
        }
    };
    let code = exit_code(&value);
    println!(
        "{}",
        serde_json::to_string(&value).map_err(|e| e.to_string())?
    );
    Ok(code)
}

fn error(message: String) -> Value {
    json!({"api_version":crate::pipeline::intake::VERSION,"ok":false,"error":{"code":"invalid_request","message":message,"execution_started":false}})
}

fn exit_code(value: &Value) -> i32 {
    if value["ok"] == false {
        if value["error"]["code"] == "not_found" {
            4
        } else {
            2
        }
    } else if value["action"] == "submit"
        || value["action"] == "result"
        || value["action"] == "advance"
        || value["action"] == "cancel"
    {
        if value.pointer("/data/projection/terminal") == Some(&json!(true))
            && value.pointer("/data/projection/state") != Some(&json!("succeeded"))
        {
            5
        } else {
            0
        }
    } else {
        0
    }
}
