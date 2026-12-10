use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(name = "mastodon-db", arg_required_else_help = true)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    Migrate,
    Seed,
    Setup,
}

#[tokio::main]
pub async fn start(args: Vec<std::ffi::OsString>) -> Result<(), Box<dyn std::error::Error>> {
    let command = Cli::parse_from(args).command;
    let env = mastodon::config::env::process();
    let rails_env = mastodon::config::env::require_rails_env(env)?;
    let _telemetry = mastodon::config::logging::init(env, rails_env, "mastodon-db")?;
    let config = mastodon::config::database::DbConfig::resolve(
        env,
        rails_env,
        mastodon::config::database::Role::Primary,
        false,
    );
    let pool = match mastodon::config::database::connect(&config).await {
        Ok(pool) => pool,
        Err(sqlx::Error::Database(error))
            if matches!(command, Command::Setup) && error.code().as_deref() == Some("3D000") =>
        {
            mastodon::config::database::create(&config).await?;
            mastodon::config::database::connect(&config).await?
        }
        Err(error) => return Err(error.into()),
    };
    match command {
        Command::Migrate => mastodon::db::migrate_with_env(&pool, env).await?,
        Command::Seed => mastodon::db::seed(&pool).await?,
        Command::Setup => {
            let needs_seed = !mastodon::db::has_migrated_with_env(&pool, env).await?;
            mastodon::db::migrate_with_env(&pool, env).await?;
            if needs_seed {
                mastodon::db::seed(&pool).await?;
            }
        }
    }
    Ok(())
}
