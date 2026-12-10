use clap::Subcommand;

/// One-off tasks, ported from Mastodon's rake tasks.
#[derive(Subcommand)]
pub(crate) enum Command {
    /// The interactive setup wizard
    Setup,
    /// Print a new VAPID key pair for web push
    WebpushGenerateVapidKey,
    /// Print new Active Record encryption secrets
    DbEncryptionInit,
    /// Render the static error pages into public/
    AssetsGenerateStaticPages,
    /// Clear stuck unique-job locks in Redis
    SidekiqUniqueJobsDeleteAllLocks,
    /// Fill a development database with sample data
    DevPopulateSampleData,
}

#[tokio::main]
pub async fn start(command: Command) -> Result<(), Box<dyn std::error::Error>> {
    let env = mastodon::config::env::process();
    match command {
        Command::AssetsGenerateStaticPages => {
            let destination =
                mastodon::support::mastodon::tasks::generate_static_pages(env).await?;
            println!("{}", destination.display());
        }
        Command::DbEncryptionInit => {
            if let Some(secrets) = mastodon::support::mastodon::tasks::encryption_secrets(env) {
                print!("{secrets}");
            } else {
                print!(
                    "{}",
                    mastodon::support::mastodon::tasks::ALREADY_SET_SECRETS
                );
            }
        }
        Command::DevPopulateSampleData => {
            let rails_env = mastodon::config::env::require_rails_env(env)?;
            let pool = mastodon::config::database::connect(
                &mastodon::config::database::DbConfig::resolve(
                    env,
                    rails_env,
                    mastodon::config::database::Role::Primary,
                    false,
                ),
            )
            .await?;
            let mut redis = mastodon::config::redis::connect().await?;
            let root = mastodon::config::paths::rails_root(env);
            let paperclip =
                mastodon::config::paperclip::resolve(env, rails_env, &root.to_string_lossy());
            let backend = mastodon::support::paperclip::storage::Backend::new(
                &mastodon::config::paperclip::resolve_client(env),
            )?;
            let storage = mastodon::models::concerns::attachmentable::Storage {
                options: &paperclip,
                store: &backend,
            };
            let binaries = mastodon::models::media_attachment::Binaries::resolve(env);
            mastodon::support::mastodon::tasks::populate_sample_data(
                &pool, &mut redis, env, &storage, &binaries,
            )
            .await?;
        }
        Command::WebpushGenerateVapidKey => {
            let (private, public) = mastodon::vendor::webpush::generate_vapid_key_pair()?;
            println!("VAPID_PRIVATE_KEY={private}");
            println!("VAPID_PUBLIC_KEY={public}");
        }
        Command::Setup => mastodon::support::mastodon::setup::run(env).await?,
        Command::SidekiqUniqueJobsDeleteAllLocks => {
            let mut redis = mastodon::config::redis::connect().await?;
            let deleted = mastodon::app::jobs::delete_all_unique_locks(&mut redis).await?;
            println!("{deleted}");
        }
    }
    Ok(())
}
