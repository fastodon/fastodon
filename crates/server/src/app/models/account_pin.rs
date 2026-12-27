use chrono::NaiveDateTime;
use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::error::{AppError, AppResult};

pub const COLUMNS: &str = "id, account_id, created_at, target_account_id, updated_at";

/// `account.endorsed_accounts.without_suspended.without_deleted`: `(account_pins.id,
/// target_account_id)` of account `$1`.
pub const ENDORSED_SCOPE: &str =
    "SELECT account_pins.id, account_pins.target_account_id FROM account_pins \
     JOIN accounts ON accounts.id = account_pins.target_account_id \
     WHERE account_pins.account_id = $1 AND accounts.suspended_at IS NULL \
     AND accounts.requested_deletion_at IS NULL";

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct AccountPin {
    pub id: i64,
    pub account_id: i64,
    pub created_at: NaiveDateTime,
    pub target_account_id: i64,
    pub updated_at: NaiveDateTime,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    NotFollowing,
}

impl Error {
    pub fn message(self) -> &'static str {
        "You must be already following the person you want to endorse"
    }
}

pub fn validate(following: bool) -> Vec<Error> {
    if following {
        Vec::new()
    } else {
        vec![Error::NotFollowing]
    }
}

impl AccountPin {
    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        crate::models::application_record::find(pool, "account_pins", COLUMNS, id).await
    }

    pub async fn find_by_pair(
        pool: &PgPool,
        account_id: i64,
        target_account_id: i64,
    ) -> AppResult<Option<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM account_pins \
             WHERE account_id = $1 AND target_account_id = $2 LIMIT 1"
        )))
        .bind(account_id)
        .bind(target_account_id)
        .fetch_optional(pool)
        .await?)
    }

    pub async fn paginate_by_max_id(
        pool: &PgPool,
        account_id: i64,
        limit: i64,
        max_id: Option<i64>,
        since_id: Option<i64>,
    ) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM account_pins \
             WHERE account_id = $1 \
               AND ($2::bigint IS NULL OR id < $2) \
               AND ($3::bigint IS NULL OR id > $3) \
             ORDER BY id DESC LIMIT $4"
        )))
        .bind(account_id)
        .bind(max_id)
        .bind(since_id)
        .bind(limit)
        .fetch_all(pool)
        .await?)
    }

    pub async fn create(
        pool: &PgPool,
        redis: &mut ConnectionManager,
        account_id: i64,
        target_account_id: i64,
    ) -> AppResult<Self> {
        let following = crate::models::account::relationship_exists(
            pool,
            "follows",
            account_id,
            target_account_id,
        )
        .await?;
        if let Some(error) = validate(following).first() {
            return Err(AppError::Validation(error.message().to_owned()));
        }
        let row = sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO account_pins (account_id, target_account_id, created_at, updated_at) \
             VALUES ($1,$2,(now() AT TIME ZONE 'UTC'),(now() AT TIME ZONE 'UTC')) \
             RETURNING {COLUMNS}"
        )))
        .bind(account_id)
        .bind(target_account_id)
        .fetch_one(pool)
        .await?;
        crate::models::concerns::relationship_cacheable::remove_relationship_cache(
            redis,
            account_id,
            target_account_id,
        )
        .await?;
        Ok(row)
    }

    pub async fn destroy(&self, pool: &PgPool, redis: &mut ConnectionManager) -> AppResult<()> {
        sqlx::query("DELETE FROM account_pins WHERE id = $1")
            .bind(self.id)
            .execute(pool)
            .await?;
        crate::models::concerns::relationship_cacheable::remove_relationship_cache(
            redis,
            self.account_id,
            self.target_account_id,
        )
        .await?;
        Ok(())
    }
}
