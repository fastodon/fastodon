use chrono::Utc;
use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::error::AppResult;
use crate::models::status::StatusRow;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StatusBatch {
    pub status_ids: Vec<i64>,
    pub action: Option<String>,
    pub current_account_id: Option<i64>,
}

impl StatusBatch {
    pub async fn save(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
        authorize_status: impl Fn(&StatusRow) -> AppResult<()>,
        authorize_account: impl Fn(i64) -> AppResult<()>,
    ) -> AppResult<()> {
        let statuses = self.statuses(pool).await?;
        match self.action.as_deref() {
            Some("approve") | Some("reject") => {
                for status in &statuses {
                    authorize_status(status)?;
                }
                let trendable = self.action.as_deref() == Some("approve");
                sqlx::query("UPDATE statuses SET trendable=$2 WHERE id=ANY($1)")
                    .bind(&self.status_ids)
                    .bind(trendable)
                    .execute(pool)
                    .await?;
            }
            Some("approve_accounts") | Some("reject_accounts") => {
                let mut account_ids = Vec::new();
                for status in &statuses {
                    if !account_ids.contains(&status.account_id) {
                        authorize_account(status.account_id)?;
                        account_ids.push(status.account_id);
                    }
                }
                let trendable = self.action.as_deref() == Some("approve_accounts");
                sqlx::query("UPDATE accounts SET trendable=$2,reviewed_at=$3,updated_at=$3 WHERE id=ANY($1)")
                    .bind(&account_ids)
                    .bind(trendable)
                    .bind(Utc::now().naive_utc())
                    .execute(pool)
                    .await?;
                // `account.update`: each account's `after_update_commit` hooks.
                let accounts: Vec<(i64, bool)> =
                    sqlx::query_as("SELECT id, domain IS NULL FROM accounts WHERE id = ANY($1)")
                        .bind(&account_ids)
                        .fetch_all(pool)
                        .await?;
                for (id, local) in accounts {
                    crate::models::account::updated(redis, id, local).await?;
                }
                sqlx::query("UPDATE statuses SET trendable=NULL WHERE id=ANY($1)")
                    .bind(&self.status_ids)
                    .execute(pool)
                    .await?;
            }
            _ => {}
        }
        Ok(())
    }

    async fn statuses(&self, pool: &PgPool) -> AppResult<Vec<StatusRow>> {
        Ok(sqlx::query_as::<_, StatusRow>(sqlx::AssertSqlSafe(format!(
            "SELECT {} FROM statuses WHERE deleted_at IS NULL AND id=ANY($1) ORDER BY id DESC",
            crate::models::status::COLUMNS
        )))
        .bind(&self.status_ids)
        .fetch_all(pool)
        .await?)
    }
}
