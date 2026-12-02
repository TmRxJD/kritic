use std::io::IsTerminal;

use clap::Parser;
use kritic::cli::{Cli, Cmd};
use kritic::config::Config;
use kritic::server::Kritic;
use rmcp::ServiceExt;

async fn serve() -> anyhow::Result<()> {
    let cfg = Config::load();
    kritic::companions::require(&cfg.home)
        .await
        .map_err(anyhow::Error::msg)?;
    let gov = Kritic::new(cfg.clone());
    tokio::spawn(kritic::events::serve(cfg.ws_port, cfg.log_path.clone()));
    gov.warm();
    let service = gov.clone().serve(rmcp::transport::stdio()).await?;
    service.waiting().await?;
    kritic::events::cleanup(&cfg.log_path);
    gov.flush_telemetry();
    Ok(())
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let telemetry = kritic::telemetry::Telemetry::new(&Config::load());
    let args: Vec<_> = std::env::args_os()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    let mut parse = telemetry.begin("cli.parse", "cli", "unknown", &args, || false);
    let cli = match Cli::try_parse() {
        Ok(cli) => {
            parse.finish("success", None, None);
            cli
        }
        Err(error) => {
            let code = error.exit_code();
            parse.finish(
                if code == 0 { "success" } else { "input_error" },
                None,
                None,
            );
            error.print()?;
            telemetry.flush();
            std::process::exit(code);
        }
    };
    let name = match &cli.cmd {
        Some(Cmd::Pipeline(_)) => "cli.pipeline",
        Some(Cmd::Serve) | None => "cli.serve",
        Some(Cmd::Job(_)) => "cli.job",
        Some(Cmd::Mailbox(_)) => "cli.mailbox",
        Some(Cmd::JobWorker(_)) => "cli.job_worker",
        Some(Cmd::Setup(_)) => "cli.setup",
        Some(Cmd::Doctor(_)) => "cli.doctor",
        Some(Cmd::Register(_)) => "cli.register",
        Some(Cmd::Uninstall(_)) => "cli.uninstall",
        Some(Cmd::Context(_)) => "cli.context",
        Some(Cmd::Key(_)) => "cli.key",
        Some(Cmd::History(_)) => "cli.history",
        Some(Cmd::Debt(_)) => "cli.debt",
        Some(Cmd::Framing(_)) => "cli.framing",
        Some(Cmd::Focus(_)) => "cli.focus",
        Some(Cmd::Ungrep(_)) => "cli.ungrep",
        Some(Cmd::Session(_)) => "cli.session",
        Some(Cmd::Prompt(_)) => "cli.prompt",
        Some(Cmd::Staleness(_)) => "cli.staleness",
        Some(Cmd::Timeline(_)) => "cli.timeline",
        Some(Cmd::TokenCritic(_)) => "cli.token_critic",
        Some(Cmd::Repository(_)) => "cli.repository",
        Some(Cmd::Builder(_)) => "cli.builder",
        Some(Cmd::ConfigCritic(_)) => "cli.config_critic",
        Some(Cmd::Contract(_)) => "cli.contract",
        Some(Cmd::Telemetry(_)) => "cli.telemetry",
    };
    let mut span = telemetry.begin(name, "cli", "unknown", &args, || false);
    let result = span.scope(dispatch(cli)).await;
    let code = match result {
        Ok(code) => code,
        Err(error) => {
            eprintln!("error: {error}");
            1
        }
    };
    span.finish(
        if code == 0 {
            "success"
        } else {
            "command_failed"
        },
        None,
        None,
    );
    telemetry.flush();
    std::process::exit(code);
}

async fn dispatch(cli: Cli) -> Result<i32, String> {
    let recovery = matches!(
        &cli.cmd,
        Some(
            Cmd::Pipeline(_)
                | Cmd::Builder(_)
                | Cmd::Setup(_)
                | Cmd::Doctor(_)
                | Cmd::Register(_)
                | Cmd::Uninstall(_)
                | Cmd::Key(_)
                | Cmd::Telemetry(_)
        )
    ) || matches!(&cli.cmd, Some(Cmd::Focus(args)) if args.is_schema())
        || matches!(&cli.cmd, Some(Cmd::ConfigCritic(args)) if args.is_diagnostic())
        || cli.cmd.is_none() && std::io::stdin().is_terminal();
    if !recovery {
        kritic::companions::require(&Config::load().home).await?;
    }
    let success = |result: Result<(), String>| result.map(|()| 0);
    match cli.cmd {
        Some(Cmd::Pipeline(a)) => kritic::cli::pipeline::run(a).await,
        Some(Cmd::Serve) => serve().await.map(|()| 0).map_err(|e| e.to_string()),
        Some(Cmd::Telemetry(a)) => success(kritic::cli::telemetry::run(a)),
        Some(Cmd::Job(a)) => success(kritic::cli::execution::run(a, false).await),
        Some(Cmd::Mailbox(a)) => success(kritic::cli::execution::run(a, true).await),
        Some(Cmd::JobWorker(a)) => {
            let mut cfg = Config::load();
            cfg.home = a.home;
            cfg.runs_dir = a.runs_dir;
            success(kritic::jobs::worker(&cfg, &a.job_id).await)
        }
        // An MCP client pipes stdin; a person at a terminal gets pointed somewhere useful.
        None if std::io::stdin().is_terminal() => {
            eprintln!(
                "kritic {}: local, advisory end-of-task review for coding agents.\n\n  kritic setup     install deterministic tools, connect your agent (models optional)\n  kritic doctor    check what works and what to fix\n  kritic --help    everything else\n\nWith no command and a piped stdin, kritic runs as an MCP server.",
                env!("CARGO_PKG_VERSION")
            );
            Ok(0)
        }
        None => serve().await.map(|()| 0).map_err(|e| e.to_string()),
        Some(Cmd::Setup(a)) => success(kritic::cli::setup::run(a).await),
        Some(Cmd::Doctor(a)) => match kritic::cli::doctor::run(a).await {
            Ok(true) => Ok(0),
            Ok(false) => Ok(1),
            Err(e) => Err(e),
        },
        Some(Cmd::Register(a)) => success(kritic::cli::register(a)),
        Some(Cmd::Uninstall(a)) => success(kritic::cli::uninstall(a)),
        Some(Cmd::Context(a)) => success(kritic::cli::context::run(a).await),
        Some(Cmd::Key(a)) => success(kritic::cli::key(a)),
        Some(Cmd::History(a)) => success(kritic::cli::history::run(a)),
        Some(Cmd::Debt(a)) => success(kritic::cli::debt::run(a).await),
        Some(Cmd::Framing(a)) => success(kritic::cli::framing::run(a).await),
        Some(Cmd::Focus(a)) => success(kritic::cli::focus::run(a).await),
        Some(Cmd::Ungrep(a)) => success(kritic::cli::ungrep::run(a).await),
        Some(Cmd::Session(a)) => success(kritic::cli::session::run(a)),
        Some(Cmd::Prompt(a)) => success(kritic::cli::prompt::run(a).await),
        Some(Cmd::Staleness(a)) => success(kritic::cli::staleness::run(a)),
        Some(Cmd::Timeline(a)) => success(kritic::cli::timeline::run(a).await),
        Some(Cmd::TokenCritic(a)) => success(kritic::cli::token_critic::run(a)),
        Some(Cmd::Builder(a)) => success(kritic::cli::builder::run(a).await),
        Some(Cmd::ConfigCritic(a)) => success(kritic::cli::config_critic::run(a)),
        Some(Cmd::Repository(a)) => match kritic::cli::repository::run(a) {
            Ok(true) => Ok(0),
            Ok(false) => Ok(1),
            Err(e) => Err(e),
        },
        Some(Cmd::Contract(a)) => {
            let cfg = Config::load();
            if !cfg.capability("contracts") || !cfg.tool_enabled("contract_critic") {
                return Err("contract capability is disabled".into());
            }
            let result = kritic::contract::critique(
                &cfg,
                &a.base_dir,
                a.path.as_deref(),
                &a.task,
                a.run_commands,
            )
            .await;
            println!(
                "{}",
                serde_json::to_string_pretty(&result).map_err(|e| e.to_string())?
            );
            Ok(match result.approval {
                Some(true) => 0,
                Some(false) => 1,
                None => 2,
            })
        }
    }
}
