use clap::Parser;

#[derive(Parser)]
#[command(name = "mastodon-prometheus-exporter")]
struct Cli {
    #[arg(short = 'p', long, default_value_t = 9394)]
    port: u16,
    #[arg(short = 'b', long, default_value = "localhost")]
    bind: String,
    #[arg(long, default_value = "mastodon_")]
    prefix: String,
}

#[tokio::main(flavor = "current_thread")]
pub async fn start(args: Vec<std::ffi::OsString>) -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse_from(args);
    mastodon::support::mastodon::prometheus_exporter::local_server::serve(
        &cli.bind,
        cli.port,
        &cli.prefix,
    )
    .await?;
    Ok(())
}
