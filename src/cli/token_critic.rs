use clap::Args;
use serde_json::json;
use std::path::PathBuf;

#[derive(Args, Debug)]
pub struct TokenCriticArgs {
    #[arg(long, default_value = ".")]
    pub base_dir: PathBuf,
    #[arg(long, default_value_t = 50)]
    pub window_minutes: u64,
    #[arg(long)]
    pub session: Vec<String>,
    /// Optional exact transcript corpus; otherwise discover supported local session logs.
    #[arg(long)]
    pub transcript: Vec<PathBuf>,
    #[arg(long, default_value_t = 536_870_912)]
    pub max_bytes: u64,
    #[arg(long, default_value_t = 256)]
    pub max_files: usize,
    #[arg(long)]
    pub schema: bool,
    #[arg(long)]
    pub json: bool,
}

pub fn run(args: TokenCriticArgs) -> Result<(), String> {
    if args.schema {
        println!(
            "{}",
            serde_json::to_string_pretty(&crate::token_critic::schema())
                .map_err(|e| e.to_string())?
        );
        return Ok(());
    }
    let request=serde_json::from_value(json!({"base_dir":args.base_dir,"window_minutes":args.window_minutes,
        "session_ids":args.session,"transcripts":args.transcript,"max_bytes":args.max_bytes,"max_files":args.max_files})).map_err(|e|e.to_string())?;
    let report = crate::token_critic::run(&crate::config::Config::load(), request)?;
    println!(
        "{}",
        if args.json {
            serde_json::to_string(&report)
        } else {
            serde_json::to_string_pretty(&report)
        }
        .map_err(|e| e.to_string())?
    );
    Ok(())
}
