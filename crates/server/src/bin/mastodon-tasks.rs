use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(name = "mastodon-tasks", arg_required_else_help = true)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    AssetsGenerateStaticPages,
    DbEncryptionInit,
    DevPopulateSampleData,
    MastodonWebpushGenerateVapidKey,
    MastodonSetup,
    SidekiqUniqueJobsDeleteAllLocks,
}

#[tokio::main]
pub async fn start(args: Vec<std::ffi::OsString>) -> Result<(), Box<dyn std::error::Error>> {
    let env = mastodon::config::env::process();
    match Cli::parse_from(args).command {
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
        Command::MastodonWebpushGenerateVapidKey => {
            let (private, public) = mastodon::vendor::webpush::generate_vapid_key_pair()?;
            println!("VAPID_PRIVATE_KEY={private}");
            println!("VAPID_PUBLIC_KEY={public}");
        }
        Command::MastodonSetup => mastodon::support::mastodon::setup::run(env).await?,
        Command::SidekiqUniqueJobsDeleteAllLocks => {
            let mut redis = mastodon::config::redis::connect().await?;
            let deleted = mastodon::app::jobs::delete_all_unique_locks(&mut redis).await?;
            println!("{deleted}");
        }
    }
    Ok(())
}
