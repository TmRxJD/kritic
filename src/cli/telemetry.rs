//! Explicit bounded feature accounting; no model or transcript ingestion.
#[derive(Debug, clap::Args)]
pub struct TelemetryArgs {}

pub fn run(_: TelemetryArgs) -> Result<(), String> {
    let cfg = crate::config::Config::load();
    println!(
        "{}",
        serde_json::to_string_pretty(&crate::telemetry::report(&cfg)).map_err(|e| e.to_string())?
    );
    Ok(())
}
