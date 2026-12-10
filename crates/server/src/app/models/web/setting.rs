use chrono::NaiveDateTime;
use serde_json::Value;
use sqlx::PgPool;

use crate::error::{AppError, AppResult};

pub const COLUMNS: &str = "id, data, created_at, updated_at, user_id";

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct Setting {
    pub id: i64,
    pub data: Option<Value>,
    pub created_at: NaiveDateTime,
    pub updated_at: NaiveDateTime,
    pub user_id: i64,
}

pub const MODEL_NAME: &str = "web/setting";

impl Setting {
    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Self> {
        sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM web_settings WHERE id=$1"
        )))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)
    }

    pub async fn find_by_user(pool: &PgPool, user_id: i64) -> AppResult<Option<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM web_settings WHERE user_id=$1"
        )))
        .bind(user_id)
        .fetch_optional(pool)
        .await?)
    }

    pub async fn save_for_user(pool: &PgPool, user_id: i64, data: &Value) -> AppResult<Self> {
        let user_exists: bool =
            sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM users WHERE id=$1)")
                .bind(user_id)
                .fetch_one(pool)
                .await?;
        if !user_exists {
            return Err(crate::app::lib::validation_error_formatter::validation(&[
                crate::app::lib::validation_error_formatter::Entry::new(
                    MODEL_NAME, "user", "required",
                ),
            ]));
        }
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO web_settings (user_id,data,created_at,updated_at) \
             VALUES ($1,$2,(now() AT TIME ZONE 'UTC'),(now() AT TIME ZONE 'UTC')) \
             ON CONFLICT (user_id) DO UPDATE SET data=EXCLUDED.data,\
             updated_at=(now() AT TIME ZONE 'UTC') RETURNING {COLUMNS}"
        )))
        .bind(user_id)
        .bind(data)
        .fetch_one(pool)
        .await?)
    }

    pub async fn user(&self, pool: &PgPool) -> AppResult<super::super::user::PersistedUser> {
        super::super::user::PersistedUser::find(pool, self.user_id).await
    }

    pub async fn destroy(&self, pool: &PgPool) -> AppResult<()> {
        sqlx::query("DELETE FROM web_settings WHERE id=$1")
            .bind(self.id)
            .execute(pool)
            .await?;
        Ok(())
    }
}
