use chrono::NaiveDateTime;
use sqlx::PgPool;

use crate::app::lib::validation_error_formatter::ToEntry;
use crate::error::AppResult;

pub const COLUMNS: &str = "id, account_id, announcement_id, created_at, updated_at";

#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::FromRow)]
pub struct AnnouncementMute {
    pub id: i64,
    pub account_id: i64,
    pub announcement_id: i64,
    pub created_at: NaiveDateTime,
    pub updated_at: NaiveDateTime,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    AccountTaken,
}

pub const MODEL_NAME: &str = "announcement_mute";

impl crate::app::lib::validation_error_formatter::ToEntry for Error {
    fn entry(self) -> crate::app::lib::validation_error_formatter::Entry {
        match self {
            Self::AccountTaken => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME,
                "account_id",
                "taken",
            ),
        }
    }
}

pub fn validate(already_muted: bool) -> Vec<Error> {
    if already_muted {
        vec![Error::AccountTaken]
    } else {
        Vec::new()
    }
}

impl AnnouncementMute {
    pub async fn find_by_pair(
        pool: &PgPool,
        account_id: i64,
        announcement_id: i64,
    ) -> AppResult<Option<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM announcement_mutes \
             WHERE account_id = $1 AND announcement_id = $2"
        )))
        .bind(account_id)
        .bind(announcement_id)
        .fetch_optional(pool)
        .await?)
    }

    pub async fn exists_for(
        pool: &PgPool,
        account_id: i64,
        announcement_id: i64,
    ) -> AppResult<bool> {
        Ok(sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS (SELECT 1 FROM announcement_mutes \
             WHERE account_id = $1 AND announcement_id = $2)",
        )
        .bind(account_id)
        .bind(announcement_id)
        .fetch_one(pool)
        .await?)
    }

    pub async fn create(pool: &PgPool, account_id: i64, announcement_id: i64) -> AppResult<Self> {
        let already_muted = Self::exists_for(pool, account_id, announcement_id).await?;
        if let Some(error) = validate(already_muted).first() {
            return Err(crate::app::lib::validation_error_formatter::validation(&[
                error.entry(),
            ]));
        }

        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO announcement_mutes \
             (account_id, announcement_id, created_at, updated_at) \
             VALUES ($1, $2, (now() AT TIME ZONE 'UTC'), (now() AT TIME ZONE 'UTC')) \
             RETURNING {COLUMNS}"
        )))
        .bind(account_id)
        .bind(announcement_id)
        .fetch_one(pool)
        .await?)
    }

    pub async fn find_or_create(
        pool: &PgPool,
        account_id: i64,
        announcement_id: i64,
    ) -> AppResult<Self> {
        if let Some(mute) = Self::find_by_pair(pool, account_id, announcement_id).await? {
            return Ok(mute);
        }

        match Self::create(pool, account_id, announcement_id).await {
            Ok(mute) => Ok(mute),
            Err(error) => match Self::find_by_pair(pool, account_id, announcement_id).await? {
                Some(mute) => Ok(mute),
                None => Err(error),
            },
        }
    }

    pub async fn destroy(&self, pool: &PgPool) -> AppResult<()> {
        sqlx::query("DELETE FROM announcement_mutes WHERE id = $1")
            .bind(self.id)
            .execute(pool)
            .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pair_is_unique_per_announcement() {
        assert_eq!(validate(false), Vec::new());
        assert_eq!(validate(true), vec![Error::AccountTaken]);
    }
}
