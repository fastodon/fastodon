use std::process::ExitCode;

use clap::{Parser, Subcommand};
use mastodon::server::{self, Part};

#[path = "bin/mastodon-db.rs"]
mod db;
#[path = "bin/mastodon-prometheus-exporter.rs"]
mod prometheus_exporter;
#[path = "bin/mastodon-tasks.rs"]
mod tasks;
#[path = "bin/tootctl.rs"]
mod tootctl;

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
    /// Web, worker and streaming in one process
    Server(ServerOptions),
    /// Only the web server: the web app, the REST API and ActivityPub
    Web,
    /// Only the streaming API
    Streaming,
    /// Only the background jobs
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

#[derive(clap::Args)]
struct ServerOptions {
    /// Run only these parts
    #[arg(long, value_enum, value_delimiter = ',', value_name = "PARTS")]
    only: Vec<Part>,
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
        Some(Command::Server(options)) => server::start(&options.only).map(success),
        Some(Command::Web) => server::start(&[Part::Web]).map(success),
        Some(Command::Streaming) => server::start(&[Part::Streaming]).map(success),
        Some(Command::Worker) => server::start(&[Part::Worker]).map(success),
        Some(Command::PrometheusExporter(options)) => {
            prometheus_exporter::start(options).map(success)
        }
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
