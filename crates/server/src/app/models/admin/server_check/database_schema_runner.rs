//! `Admin::ServerCheck::DatabaseSchemaRunner`: `migration_context.needs_migration?`, over the
//! Rails migrations and the port's own.

use sqlx::PgPool;

use super::result::CheckResult;
use super::runner::Context;

pub async fn run(context: &Context<'_>) -> Result<CheckResult, String> {
    Ok(
        if needs_migration(context.pool)
            .await
            .map_err(|error| error.to_string())?
        {
            CheckResult::pending()
        } else {
            CheckResult::ok()
        },
    )
}

/// Whether migrations are pending: the Rails migrations are not all recorded, and the port's
/// own migrations, which apply them, did not all run.
pub async fn needs_migration(pool: &PgPool) -> crate::error::AppResult<bool> {
    if crate::db::rails_migrations_current(pool).await? {
        return Ok(false);
    }
    let installed = sqlx::query_scalar::<_, i64>(
        "SELECT COUNT(*) FROM _sqlx_migrations WHERE success = TRUE AND version = ANY($1)",
    )
    .bind(
        crate::db::MIGRATOR
            .iter()
            .map(|migration| migration.version)
            .collect::<Vec<_>>(),
    )
    .fetch_one(pool)
    .await;
    match installed {
        Ok(installed) => Ok(installed != crate::db::MIGRATOR.iter().count() as i64),
        // No `_sqlx_migrations` table: none of the port's migrations ran.
        Err(sqlx::Error::Database(error)) if error.code().as_deref() == Some("42P01") => Ok(true),
        Err(error) => Err(error.into()),
    }
}
