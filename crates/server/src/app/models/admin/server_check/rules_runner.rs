//! `Admin::ServerCheck::RulesRunner`.

use sqlx::PgPool;

use super::result::CheckResult;
use super::runner::Context;
use crate::models::admin_server_check::Severity;

pub async fn run(context: &Context<'_>) -> Result<CheckResult, String> {
    check(context.pool).await
}

/// `Rule.kept.exists? ? ok : pending`, as warnings.
pub async fn check(pool: &PgPool) -> Result<CheckResult, String> {
    let exists: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM rules WHERE deleted_at IS NULL)")
            .fetch_one(pool)
            .await
            .map_err(|error| error.to_string())?;
    Ok(if exists {
        CheckResult::ok()
    } else {
        CheckResult::pending()
    }
    .severity(Severity::Warning))
}
