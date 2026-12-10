use sqlx::PgPool;

use crate::error::AppResult;

pub async fn perform(pool: &PgPool, domain: &str) -> AppResult<()> {
    sqlx::query(
        "UPDATE accounts SET last_webfingered_at = NULL \
         WHERE domain = $1 AND protocol = 0 AND last_webfingered_at IS NOT NULL",
    )
    .bind(domain)
    .execute(pool)
    .await?;
    Ok(())
}
