use chrono::NaiveDateTime;
use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::error::{AppError, AppResult};
use crate::models::concerns::relationship_cacheable;
use crate::models::follow;

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Block {
    pub id: i64,
    pub account_id: i64,
    pub target_account_id: i64,
    pub uri: Option<String>,
    pub created_at: NaiveDateTime,
    pub updated_at: NaiveDateTime,
}

pub const COLUMNS: &str = "id, account_id, target_account_id, uri, created_at, updated_at";

pub fn is_local() -> bool {
    false
}

pub const MODEL_NAME: &str = "block";

impl Block {
    pub async fn find_by_pair(
        pool: &PgPool,
        account_id: i64,
        target_account_id: i64,
    ) -> AppResult<Option<Block>> {
        Ok(sqlx::query_as::<_, Block>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM blocks WHERE account_id = $1 AND target_account_id = $2"
        )))
        .bind(account_id)
        .bind(target_account_id)
        .fetch_optional(pool)
        .await?)
    }

    pub async fn block(
        pool: &PgPool,
        redis: &mut ConnectionManager,
        account_id: i64,
        target_account_id: i64,
        uri: Option<&str>,
        root_url: Option<&str>,
    ) -> AppResult<Block> {
        if let Some(existing) = Block::find_by_pair(pool, account_id, target_account_id).await? {
            return Ok(existing);
        }

        let uri = match uri {
            Some(uri) => Some(uri.to_owned()),
            None => root_url
                .map(|root| follow::generate_uri_for(root, &crate::vendor::secure_random::uuid())),
        };

        let record = sqlx::query_as::<_, Block>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO blocks (account_id, target_account_id, uri, created_at, updated_at) \
             VALUES ($1, $2, $3, (now() AT TIME ZONE 'UTC'), (now() AT TIME ZONE 'UTC')) \
             RETURNING {COLUMNS}"
        )))
        .bind(account_id)
        .bind(target_account_id)
        .bind(uri)
        .fetch_one(pool)
        .await
        .map_err(|error| match &error {
            error if crate::error::is_unique_violation(error) => {
                crate::app::lib::validation_error_formatter::validation(&[
                    crate::app::lib::validation_error_formatter::Entry::new(
                        MODEL_NAME,
                        "account_id",
                        "taken",
                    ),
                ])
            }
            _ => AppError::Db(error),
        })?;

        record.run_commit_callbacks(redis).await?;
        Ok(record)
    }

    pub async fn update_uri(&self, pool: &PgPool, uri: &str) -> AppResult<Block> {
        Ok(sqlx::query_as::<_, Block>(sqlx::AssertSqlSafe(format!(
            "UPDATE blocks SET uri = $2, updated_at = (now() AT TIME ZONE 'UTC') \
             WHERE id = $1 RETURNING {COLUMNS}"
        )))
        .bind(self.id)
        .bind(uri)
        .fetch_one(pool)
        .await?)
    }

    pub async fn destroy(&self, pool: &PgPool, redis: &mut ConnectionManager) -> AppResult<()> {
        sqlx::query("DELETE FROM blocks WHERE id = $1")
            .bind(self.id)
            .execute(pool)
            .await?;
        self.run_commit_callbacks(redis).await
    }

    pub async fn run_commit_callbacks(&self, redis: &mut ConnectionManager) -> AppResult<()> {
        relationship_cacheable::remove_relationship_cache(
            redis,
            self.account_id,
            self.target_account_id,
        )
        .await?;
        relationship_cacheable::invalidate_blocking_cache(
            redis,
            &[self.account_id, self.target_account_id],
        )
        .await?;
        relationship_cacheable::invalidate_follow_recommendations_cache(redis, self.account_id)
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_block_is_never_local() {
        assert!(!is_local());
    }
}
