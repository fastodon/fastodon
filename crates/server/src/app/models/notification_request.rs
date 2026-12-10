use std::collections::HashMap;

use chrono::NaiveDateTime;
use sqlx::PgPool;

use crate::error::{AppError, AppResult};

pub const MAX_MEANINGFUL_COUNT: i64 = 100;
pub const COLUMNS: &str = "id, account_id, created_at, from_account_id, last_status_id, \
                           notifications_count, updated_at";

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct NotificationRequest {
    pub id: i64,
    pub account_id: i64,
    pub created_at: NaiveDateTime,
    pub from_account_id: i64,
    pub last_status_id: Option<i64>,
    pub notifications_count: i64,
    pub updated_at: NaiveDateTime,
}

impl NotificationRequest {
    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM notification_requests WHERE id=$1"
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    pub async fn find_by_accounts(
        pool: &PgPool,
        account_id: i64,
        from_account_id: i64,
    ) -> AppResult<Option<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM notification_requests \
             WHERE account_id=$1 AND from_account_id=$2"
        )))
        .bind(account_id)
        .bind(from_account_id)
        .fetch_optional(pool)
        .await?)
    }

    pub async fn without_suspended(pool: &PgPool, account_id: i64) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe("SELECT notification_requests.id,notification_requests.account_id,\
             notification_requests.created_at,notification_requests.from_account_id,\
             notification_requests.last_status_id,notification_requests.notifications_count,\
             notification_requests.updated_at FROM notification_requests \
             JOIN accounts ON accounts.id=notification_requests.from_account_id \
             WHERE notification_requests.account_id=$1 AND accounts.suspended_at IS NULL AND accounts.requested_deletion_at IS NULL \
             ORDER BY notification_requests.id DESC".to_string()))
        .bind(account_id)
        .fetch_all(pool)
        .await?)
    }

    pub async fn count_notifications(
        pool: &PgPool,
        account_id: i64,
        from_account_id: i64,
    ) -> AppResult<i64> {
        Ok(sqlx::query_scalar(
            "SELECT count(*) FROM (SELECT 1 FROM notifications \
             WHERE account_id=$1 AND from_account_id=$2 \
             AND type=ANY(ARRAY['mention','quote']) AND filtered=TRUE LIMIT $3) rows",
        )
        .bind(account_id)
        .bind(from_account_id)
        .bind(MAX_MEANINGFUL_COUNT)
        .fetch_one(pool)
        .await?)
    }

    pub async fn upsert(
        pool: &PgPool,
        account_id: i64,
        from_account_id: i64,
        last_status_id: i64,
    ) -> AppResult<Self> {
        let count = Self::count_notifications(pool, account_id, from_account_id).await?;
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO notification_requests \
             (account_id,from_account_id,last_status_id,notifications_count,created_at,updated_at) \
             VALUES ($1,$2,$3,$4,(now() AT TIME ZONE 'UTC'),(now() AT TIME ZONE 'UTC')) \
             ON CONFLICT (account_id,from_account_id) DO UPDATE SET \
             last_status_id=EXCLUDED.last_status_id,notifications_count=EXCLUDED.notifications_count,\
             updated_at=(now() AT TIME ZONE 'UTC') RETURNING {COLUMNS}"
        )))
        .bind(account_id)
        .bind(from_account_id)
        .bind(last_status_id)
        .bind(count)
        .fetch_one(pool)
        .await?)
    }

    pub async fn reconsider_existence(&self, pool: &PgPool) -> AppResult<Option<Self>> {
        let count = Self::count_notifications(pool, self.account_id, self.from_account_id).await?;
        if count > 0 {
            return Ok(Some(
                sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
                    "UPDATE notification_requests SET notifications_count=$2,\
                     updated_at=(now() AT TIME ZONE 'UTC') WHERE id=$1 RETURNING {COLUMNS}"
                )))
                .bind(self.id)
                .bind(count)
                .fetch_one(pool)
                .await?,
            ));
        }
        self.destroy(pool).await?;
        Ok(None)
    }

    pub async fn account(&self, pool: &PgPool) -> AppResult<super::account::AccountRow> {
        super::account::find(pool, self.account_id).await
    }

    pub async fn from_account(&self, pool: &PgPool) -> AppResult<super::account::AccountRow> {
        super::account::find(pool, self.from_account_id).await
    }

    pub async fn last_status(&self, pool: &PgPool) -> AppResult<Option<super::status::StatusRow>> {
        match self.last_status_id {
            Some(id) => super::status::StatusRow::find(pool, id).await.map(Some),
            None => Ok(None),
        }
    }

    pub async fn preload_cache_collection(
        pool: &PgPool,
        requests: &[Self],
    ) -> AppResult<HashMap<i64, super::status::StatusRow>> {
        let ids: Vec<i64> = requests
            .iter()
            .filter_map(|row| row.last_status_id)
            .collect();
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        Ok(
            sqlx::query_as::<_, super::status::StatusRow>(sqlx::AssertSqlSafe(format!(
                "SELECT {} FROM statuses WHERE deleted_at IS NULL AND id=ANY($1) ORDER BY id DESC",
                super::status::COLUMNS
            )))
            .bind(ids)
            .fetch_all(pool)
            .await?
            .into_iter()
            .map(|status| (status.id, status))
            .collect(),
        )
    }

    pub async fn destroy(&self, pool: &PgPool) -> AppResult<()> {
        sqlx::query("DELETE FROM notification_requests WHERE id=$1")
            .bind(self.id)
            .execute(pool)
            .await?;
        Ok(())
    }
}
