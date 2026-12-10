use chrono::{DateTime, Utc};
use sqlx::PgPool;

use crate::error::AppResult;

pub async fn perform(pool: &PgPool, now: DateTime<Utc>) -> AppResult<()> {
    sqlx::query(
        "INSERT INTO pghero_space_stats (database, schema, relation, size, captured_at) \
         SELECT current_database(), \
                schemaname, \
                relname, \
                pg_total_relation_size(schemaname || '.' || quote_ident(relname)), \
                $1 \
         FROM pg_stat_user_tables \
         ORDER BY schemaname, relname",
    )
    .bind(now.naive_utc())
    .execute(pool)
    .await?;
    Ok(())
}
