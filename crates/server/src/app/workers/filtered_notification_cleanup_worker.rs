use sqlx::PgPool;

use crate::error::AppResult;

pub async fn perform(pool: &PgPool, account_id: i64, from_account_ids: &[i64]) -> AppResult<()> {
    sqlx::query(
        "DELETE FROM notifications \
         WHERE account_id = $1 AND from_account_id = ANY($2) AND filtered = TRUE",
    )
    .bind(account_id)
    .bind(from_account_ids)
    .execute(pool)
    .await?;
    Ok(())
}
