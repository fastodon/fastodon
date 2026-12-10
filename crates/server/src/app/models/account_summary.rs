use sqlx::PgPool;

use crate::error::AppResult;

pub const COLUMNS: &str = "account_id, language, sensitive";

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct AccountSummary {
    pub account_id: i64,
    pub language: Option<String>,
    pub sensitive: Option<bool>,
}

impl AccountSummary {
    pub async fn find(pool: &PgPool, account_id: i64) -> AppResult<Option<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM account_summaries WHERE account_id = $1"
        )))
        .bind(account_id)
        .fetch_optional(pool)
        .await?)
    }

    pub async fn safe(pool: &PgPool) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM account_summaries WHERE sensitive = FALSE ORDER BY account_id"
        )))
        .fetch_all(pool)
        .await?)
    }

    pub async fn filtered(pool: &PgPool) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM account_summaries \
             WHERE NOT EXISTS (SELECT 1 FROM follow_recommendation_suppressions \
                 WHERE follow_recommendation_suppressions.account_id = \
                       account_summaries.account_id) \
             ORDER BY account_id"
        )))
        .fetch_all(pool)
        .await?)
    }

    pub async fn refresh(pool: &PgPool) -> AppResult<()> {
        let exists: bool =
            sqlx::query_scalar("SELECT to_regclass('account_summaries') IS NOT NULL")
                .fetch_one(pool)
                .await?;
        if !exists {
            return Ok(());
        }
        let populated: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM account_summaries)")
            .fetch_one(pool)
            .await?;
        let mut transaction = pool.begin().await?;
        sqlx::query(
            "DELETE FROM account_summaries summaries USING accounts \
             WHERE accounts.id = summaries.account_id AND NOT ( \
               accounts.suspended_at IS NULL AND accounts.requested_deletion_at IS NULL \
               AND accounts.silenced_at IS NULL AND accounts.moved_to_account_id IS NULL \
               AND accounts.discoverable = TRUE AND accounts.locked = FALSE)",
        )
        .execute(&mut *transaction)
        .await?;
        sqlx::query(
            "INSERT INTO account_summaries (account_id, language, sensitive) \
             SELECT accounts.id, mode() WITHIN GROUP (ORDER BY recent.language), \
                    mode() WITHIN GROUP (ORDER BY recent.sensitive) \
             FROM accounts \
             JOIN account_stats ON account_stats.account_id = accounts.id \
             CROSS JOIN LATERAL ( \
               SELECT candidates.language, candidates.sensitive FROM ( \
                 SELECT statuses.language, statuses.sensitive, statuses.reblog_of_id \
                 FROM statuses WHERE statuses.account_id = accounts.id \
                   AND statuses.deleted_at IS NULL ORDER BY statuses.id DESC LIMIT 1000 \
               ) candidates WHERE candidates.reblog_of_id IS NULL LIMIT 20 \
             ) recent \
             WHERE accounts.suspended_at IS NULL AND accounts.requested_deletion_at IS NULL \
               AND accounts.silenced_at IS NULL AND accounts.moved_to_account_id IS NULL \
               AND accounts.discoverable = TRUE AND accounts.locked = FALSE \
               AND (NOT $1 OR account_stats.last_status_at >= \
                    ((now() AT TIME ZONE 'UTC') - interval '1 week')) \
             GROUP BY accounts.id \
             ON CONFLICT (account_id) DO UPDATE \
             SET language = EXCLUDED.language, sensitive = EXCLUDED.sensitive",
        )
        .bind(populated)
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await?;
        Ok(())
    }
}
