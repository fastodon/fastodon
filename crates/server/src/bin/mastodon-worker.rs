#[tokio::main]
pub async fn start() -> Result<(), Box<dyn std::error::Error>> {
    let mut env = mastodon::config::env::process().clone();
    let rails_env = mastodon::config::env::require_rails_env(&env)?;
    let _telemetry = mastodon::config::logging::init(&env, rails_env, "worker")?;
    if let Some(warning) = mastodon::config::deprecations::validate(&env)? {
        tracing::warn!("{warning}");
    }
    mastodon::vendor::active_record_encryption::prepare_env(&mut env, rails_env)?;
    mastodon::config::vapid::prepare_env(&mut env, rails_env)?;
    mastodon::config::vips::configure()?;
    mastodon::app::workers::native_worker::run(&env).await?;
    Ok(())
}
