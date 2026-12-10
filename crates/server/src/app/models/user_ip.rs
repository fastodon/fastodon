use chrono::NaiveDateTime;
use sqlx::PgPool;

use crate::error::{AppError, AppResult};

pub const COLUMNS: &str = "user_id, host(ip) AS ip, used_at";

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct UserIp {
    pub user_id: i64,
    pub ip: Option<String>,
    pub used_at: Option<NaiveDateTime>,
}

impl UserIp {
    pub async fn find(pool: &PgPool, user_id: i64) -> AppResult<Self> {
        sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM user_ips WHERE user_id=$1 LIMIT 1"
        )))
        .bind(user_id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    pub async fn for_user(pool: &PgPool, user_id: i64) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM user_ips WHERE user_id=$1"
        )))
        .bind(user_id)
        .fetch_all(pool)
        .await?)
    }

    pub async fn for_user_by_latest(pool: &PgPool, user_id: i64) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM user_ips WHERE user_id=$1 ORDER BY used_at DESC NULLS LAST"
        )))
        .bind(user_id)
        .fetch_all(pool)
        .await?)
    }

    pub async fn for_account(pool: &PgPool, account_id: i64) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM user_ips JOIN users ON users.id=user_ips.user_id \
             WHERE users.account_id=$1"
        )))
        .bind(account_id)
        .fetch_all(pool)
        .await?)
    }

    pub async fn containing(pool: &PgPool, value: &str) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM user_ips WHERE ip >>= $1::inet"
        )))
        .bind(value)
        .fetch_all(pool)
        .await?)
    }

    pub async fn contained_by(pool: &PgPool, value: &str) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM user_ips WHERE ip <<= $1::inet"
        )))
        .bind(value)
        .fetch_all(pool)
        .await?)
    }

    pub async fn user_contained_by(
        pool: &PgPool,
        user_id: i64,
        value: &str,
    ) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM user_ips WHERE user_id=$1 AND ip <<= $2::inet"
        )))
        .bind(user_id)
        .bind(value)
        .fetch_all(pool)
        .await?)
    }

    pub async fn user(&self, pool: &PgPool) -> AppResult<super::user::PersistedUser> {
        super::user::PersistedUser::find(pool, self.user_id).await
    }

    pub fn readonly(&self) -> bool {
        super::concerns::database_view_record::readonly()
    }
}
