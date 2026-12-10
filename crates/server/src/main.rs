use std::process::ExitCode;

use clap::{Parser, Subcommand};

#[path = "bin/mastodon-db.rs"]
mod db;
#[path = "bin/mastodon-prometheus-exporter.rs"]
mod prometheus_exporter;
#[path = "bin/mastodon-streaming.rs"]
mod streaming;
#[path = "bin/mastodon-tasks.rs"]
mod tasks;
#[path = "bin/tootctl.rs"]
mod tootctl;
#[path = "bin/mastodon-worker.rs"]
mod worker;

// musl's memory allocator is slow under multi-threaded load, so the static musl builds use mimalloc.
#[cfg(target_env = "musl")]
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

// One binary for the whole server: `mastodon <command>`.
#[derive(Parser)]
#[command(name = "mastodon", arg_required_else_help = true)]
struct Cli {
    #[arg(short = 'v', long, help = "Show version")]
    version: bool,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// The web server: the web app, the REST API and ActivityPub
    Web,
    /// The streaming API
    Streaming,
    /// Background jobs
    Worker,
    /// A Prometheus metrics endpoint
    PrometheusExporter(prometheus_exporter::Options),
    #[command(flatten)]
    Db(db::Command),
    #[command(flatten)]
    Tasks(tasks::Command),
    #[command(flatten)]
    Admin(tootctl::Command),
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    if cli.version {
        println!(
            "{}",
            mastodon::support::version::to_s_from_env(mastodon::config::env::process())
        );
        return ExitCode::SUCCESS;
    }
    let success = |()| ExitCode::SUCCESS;
    let result: Result<ExitCode, Box<dyn std::error::Error>> = match cli.command {
        Some(Command::Web) => web().map(success),
        Some(Command::Streaming) => streaming::start().map(success),
        Some(Command::Worker) => worker::start().map(success),
        Some(Command::PrometheusExporter(options)) => prometheus_exporter::start(options).map(success),
        Some(Command::Db(command)) => db::start(command).map(success),
        Some(Command::Tasks(command)) => tasks::start(command).map(success),
        Some(Command::Admin(command)) => Ok(tootctl::start(command)),
        // `arg_required_else_help` has already printed the command list for a bare `mastodon`.
        None => Ok(ExitCode::SUCCESS),
    };
    // A startup error is printed as its message, not as Rust's `Error: {:?}`.
    result.unwrap_or_else(|error| {
        eprintln!("{error}");
        ExitCode::FAILURE
    })
}

#[tokio::main]
async fn web() -> Result<(), Box<dyn std::error::Error>> {
    mastodon::run().await
}
