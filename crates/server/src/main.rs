use std::ffi::{OsStr, OsString};
use std::path::Path;
use std::process::ExitCode;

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

const APPLETS: [&str; 6] = [
    "mastodon-db",
    "mastodon-prometheus-exporter",
    "mastodon-streaming",
    "mastodon-tasks",
    "mastodon-worker",
    "tootctl",
];

fn main() -> ExitCode {
    let (applet, args) = applet(std::env::args_os().collect());
    let success = |()| ExitCode::SUCCESS;
    let result: Result<ExitCode, Box<dyn std::error::Error>> = match applet {
        Some("mastodon-db") => db::start(args).map(success),
        Some("mastodon-prometheus-exporter") => prometheus_exporter::start(args).map(success),
        Some("mastodon-streaming") => streaming::start().map(success),
        Some("mastodon-tasks") => tasks::start(args).map(success),
        Some("mastodon-worker") => worker::start().map(success),
        Some("tootctl") => Ok(tootctl::start(args)),
        _ => web().map(success),
    };
    // A startup error is printed as its message, not as Rust's `Error: {:?}`.
    result.unwrap_or_else(|error| {
        eprintln!("{error}");
        ExitCode::FAILURE
    })
}

fn applet(args: Vec<OsString>) -> (Option<&'static str>, Vec<OsString>) {
    let named = |arg: &OsStr| APPLETS.into_iter().find(|applet| arg == OsStr::new(applet));
    if let Some(applet) = args
        .first()
        .and_then(|program| {
            let program = Path::new(program);
            if program
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("exe"))
            {
                program.file_stem()
            } else {
                program.file_name()
            }
        })
        .and_then(named)
    {
        return (Some(applet), args);
    }
    if let Some(applet) = args.get(1).and_then(|arg| named(arg)) {
        return (Some(applet), args.into_iter().skip(1).collect());
    }
    (None, args)
}

#[tokio::main]
async fn web() -> Result<(), Box<dyn std::error::Error>> {
    mastodon::run().await
}
