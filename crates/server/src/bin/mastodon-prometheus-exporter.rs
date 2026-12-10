use clap::Args;

#[derive(Args)]
pub(crate) struct Options {
    #[arg(short = 'p', long, default_value_t = 9394)]
    port: u16,
    #[arg(short = 'b', long, default_value = "localhost")]
    bind: String,
    #[arg(long, default_value = "mastodon_")]
    prefix: String,
}

#[tokio::main(flavor = "current_thread")]
pub async fn start(options: Options) -> Result<(), Box<dyn std::error::Error>> {
    mastodon::support::mastodon::prometheus_exporter::local_server::serve(
        &options.bind,
        options.port,
        &options.prefix,
    )
    .await?;
    Ok(())
}
