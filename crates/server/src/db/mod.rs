use sqlx::migrate::{MigrateError, Migrator};
use sqlx::PgPool;

pub mod historical_migrations;
pub mod seeds;
pub mod views;

pub static MIGRATOR: Migrator = sqlx::migrate!("src/db/migrations");

pub async fn migrate(pool: &PgPool) -> Result<(), MigrateError> {
    let environment = crate::config::env::process();
    migrate_with_env(pool, environment).await
}

pub async fn migrate_with_env(
    pool: &PgPool,
    environment: &crate::config::Env,
) -> Result<(), MigrateError> {
    let skip_post_deployment = environment.contains_key("SKIP_POST_DEPLOYMENT_MIGRATIONS");
    let version: String = sqlx::query_scalar("SHOW server_version_num")
        .fetch_one(pool)
        .await
        .map_err(MigrateError::Execute)?;
    if version.parse::<i32>().unwrap_or_default() < 140_000 {
        return Err(MigrateError::Execute(sqlx::Error::Protocol(
            "This version of Mastodon requires PostgreSQL 14.0 or newer. Please update PostgreSQL before updating Mastodon.".to_owned(),
        )));
    }
    if skip_post_deployment
        && rails_schema_version(pool)
            .await
            .map_err(MigrateError::Execute)?
            < 20_241_007_071_624
    {
        return Err(MigrateError::Execute(sqlx::Error::Protocol(
            "Zero-downtime migrations from Mastodon versions earlier than 4.3.0 are not supported.\nPlease update to Mastodon 4.3.x first or upgrade by stopping all services and running migrations without `SKIP_POST_DEPLOYMENT_MIGRATIONS`.".to_owned(),
        )));
    }
    if rails_migrations_current_with_env(pool, environment)
        .await
        .map_err(MigrateError::Execute)?
    {
        return Ok(());
    }
    let rails_table_exists: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM pg_catalog.pg_class WHERE relname = 'schema_migrations' AND relnamespace = current_schema()::regnamespace)",
    )
    .fetch_one(pool)
    .await
    .map_err(MigrateError::Execute)?;
    if rails_table_exists {
        let recorded: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM schema_migrations")
            .fetch_one(pool)
            .await
            .map_err(MigrateError::Execute)?;
        if recorded > 0 {
            let mut connection = pool.acquire().await.map_err(MigrateError::Execute)?;
            historical_migrations::run_with_env(
                &mut connection,
                crate::config::env::get(environment, "RAILS_ENV").unwrap_or("default_env"),
                !skip_post_deployment,
                environment,
            )
            .await
            .map_err(MigrateError::Execute)?;
            drop(connection);
            if rails_migrations_current_with_env(pool, environment)
                .await
                .map_err(MigrateError::Execute)?
            {
                return Ok(());
            }
            return Err(MigrateError::Execute(sqlx::Error::Protocol("This database has an incomplete Rails migration history containing versions that are not yet ported. Run the matching Mastodon Rails migrations before starting the Rust services.".to_owned())));
        }
    }
    let timestamp_id_defined = crate::support::mastodon::snowflake::timestamp_id_defined(pool)
        .await
        .map_err(MigrateError::Execute)?;
    MIGRATOR.run(pool).await?;
    if !timestamp_id_defined {
        crate::support::mastodon::snowflake::reinstall_timestamp_id(pool)
            .await
            .map_err(MigrateError::Execute)?;
    }
    sqlx::query(
        "INSERT INTO schema_migrations (version) SELECT version::text FROM unnest($1::bigint[]) AS version ON CONFLICT DO NOTHING",
    )
    .bind(historical_migrations::versions().filter(|&v| v < 20260820142255).collect::<Vec<_>>())
    .execute(pool)
    .await
    .map_err(MigrateError::Execute)?;
    let mut connection = pool.acquire().await.map_err(MigrateError::Execute)?;
    historical_migrations::run_with_env(
        &mut connection,
        crate::config::env::get(environment, "RAILS_ENV").unwrap_or("default_env"),
        !skip_post_deployment,
        environment,
    )
    .await
    .map_err(MigrateError::Execute)?;
    Ok(())
}

pub async fn has_migrated(pool: &PgPool) -> Result<bool, sqlx::Error> {
    let environment = crate::config::env::process();
    has_migrated_with_env(pool, environment).await
}

pub async fn has_migrated_with_env(
    pool: &PgPool,
    environment: &crate::config::Env,
) -> Result<bool, sqlx::Error> {
    if rails_migrations_current_with_env(pool, environment).await? {
        return Ok(true);
    }
    let exists: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM pg_catalog.pg_class WHERE relname = '_sqlx_migrations' AND relnamespace = current_schema()::regnamespace)",
    )
    .fetch_one(pool)
    .await?;
    if !exists {
        return Ok(false);
    }
    sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM _sqlx_migrations WHERE success)")
        .fetch_one(pool)
        .await
}

pub async fn rails_migrations_current(pool: &PgPool) -> Result<bool, sqlx::Error> {
    let environment = crate::config::env::process();
    rails_migrations_current_with_env(pool, environment).await
}

pub async fn rails_migrations_current_with_env(
    pool: &PgPool,
    environment: &crate::config::Env,
) -> Result<bool, sqlx::Error> {
    let expected_versions: Vec<i64> = if environment.contains_key("SKIP_POST_DEPLOYMENT_MIGRATIONS")
    {
        historical_migrations::MIGRATIONS
            .iter()
            .map(|migration| migration.version)
            .collect()
    } else {
        historical_migrations::versions().collect()
    };
    let installed = sqlx::query_scalar::<_, i64>(
        "SELECT COUNT(*) FROM schema_migrations WHERE version::bigint = ANY($1)",
    )
    .bind(expected_versions.as_slice())
    .fetch_one(pool)
    .await;
    match installed {
        Ok(installed) => Ok(installed == expected_versions.len() as i64),
        Err(sqlx::Error::Database(error)) if error.code().as_deref() == Some("42P01") => Ok(false),
        Err(error) => Err(error),
    }
}

pub async fn rails_schema_version(pool: &PgPool) -> Result<i64, sqlx::Error> {
    let version = sqlx::query_scalar::<_, i64>(
        "SELECT COALESCE(MAX(version::bigint), 0) FROM schema_migrations",
    )
    .fetch_one(pool)
    .await;
    match version {
        Ok(version) => Ok(version),
        Err(sqlx::Error::Database(error)) if error.code().as_deref() == Some("42P01") => Ok(0),
        Err(error) => Err(error),
    }
}

pub async fn seed(pool: &PgPool) -> crate::error::AppResult<()> {
    seeds::run(pool).await
}
