use sqlx::PgPool;

use crate::error::AppResult;

const BATCH_SIZE: i64 = 1_000;

pub async fn perform(pool: &PgPool) -> AppResult<()> {
    loop {
        let deleted = sqlx::query(
            "DELETE FROM email_subscriptions WHERE id IN \
             (SELECT id FROM email_subscriptions ORDER BY id ASC LIMIT $1)",
        )
        .bind(BATCH_SIZE)
        .execute(pool)
        .await?
        .rows_affected();

        if deleted == 0 {
            return Ok(());
        }
    }
}
