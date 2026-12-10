use chrono::NaiveDateTime;
use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::error::AppResult;
use crate::models::status::{Counter, StatusRow};
use crate::models::status_stat;

pub const COLUMNS: &str = "id, account_id, status_id, created_at, updated_at";

#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::FromRow)]
pub struct Favourite {
    pub id: i64,
    pub account_id: i64,
    pub status_id: i64,
    pub created_at: NaiveDateTime,
    pub updated_at: NaiveDateTime,
}

pub fn favourited_status_id(status: &StatusRow) -> i64 {
    status.reblog_of_id.unwrap_or(status.id)
}

pub const MODEL_NAME: &str = "favourite";

impl Favourite {
    pub async fn find_by_pair(
        pool: &PgPool,
        account_id: i64,
        status_id: i64,
    ) -> AppResult<Option<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM favourites WHERE account_id = $1 AND status_id = $2"
        )))
        .bind(account_id)
        .bind(status_id)
        .fetch_optional(pool)
        .await?)
    }

    pub async fn create(
        pool: &PgPool,
        redis: &mut ConnectionManager,
        account_id: i64,
        status_id: i64,
    ) -> AppResult<Self> {
        let Some(requested) = StatusRow::find_by_id(pool, status_id).await? else {
            return Err(crate::app::lib::validation_error_formatter::validation(&[
                crate::app::lib::validation_error_formatter::Entry::new(
                    MODEL_NAME, "status", "required",
                ),
            ]));
        };
        let target_id = favourited_status_id(&requested);
        let target = if target_id == requested.id {
            requested
        } else {
            match StatusRow::find_by_id(pool, target_id).await? {
                Some(target) => target,
                None => {
                    return Err(crate::app::lib::validation_error_formatter::validation(&[
                        crate::app::lib::validation_error_formatter::Entry::new(
                            MODEL_NAME, "status", "required",
                        ),
                    ]));
                }
            }
        };

        if Self::find_by_pair(pool, account_id, target.id)
            .await?
            .is_some()
        {
            return Err(crate::app::lib::validation_error_formatter::validation(&[
                crate::app::lib::validation_error_formatter::Entry::new(
                    MODEL_NAME,
                    "status_id",
                    "taken",
                ),
            ]));
        }

        let record = sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO favourites (account_id, status_id, created_at, updated_at) \
             VALUES ($1, $2, (now() AT TIME ZONE 'UTC'), (now() AT TIME ZONE 'UTC')) \
             RETURNING {COLUMNS}"
        )))
        .bind(account_id)
        .bind(target.id)
        .fetch_one(pool)
        .await?;

        status_stat::increment_count(
            pool,
            target.id,
            target.decision().is_local(),
            Counter::Favourites,
        )
        .await?;

        announce_trends_to_subscribed_fasp(redis, record.status_id).await?;
        super::concerns::status::search_concern::queue_index(
            redis,
            crate::app::chewy::Index::Statuses,
            record.status_id,
        )
        .await?;

        Ok(record)
    }

    pub async fn destroy(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
        status_marked_for_destruction: bool,
    ) -> AppResult<()> {
        if let Some(notification) = crate::models::notification::NotificationRow::find_by_activity(
            pool,
            "Favourite",
            self.id,
        )
        .await?
        {
            notification.destroy(pool).await?;
        }

        sqlx::query("DELETE FROM favourites WHERE id = $1")
            .bind(self.id)
            .execute(pool)
            .await?;

        let status = StatusRow::find_by_id(pool, self.status_id).await?;

        if !status_marked_for_destruction {
            if let Some(status) = &status {
                status_stat::decrement_count(
                    pool,
                    status.id,
                    status.decision().is_local(),
                    Counter::Favourites,
                )
                .await?;
            }
        }

        self.invalidate_cleanup_info(pool, redis, status.as_ref())
            .await?;
        super::concerns::status::search_concern::queue_index(
            redis,
            crate::app::chewy::Index::Statuses,
            self.status_id,
        )
        .await
    }

    async fn invalidate_cleanup_info(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
        status: Option<&StatusRow>,
    ) -> AppResult<()> {
        let Some(status) = status else {
            return Ok(());
        };
        if status.account_id != self.account_id {
            return Ok(());
        }
        let account = crate::models::account::find(pool, self.account_id).await?;
        if !account.is_local() {
            return Ok(());
        }
        let Some(policy) =
            crate::models::account_statuses_cleanup_policy::CleanupPolicyRow::for_account(
                pool,
                self.account_id,
            )
            .await?
            .into_iter()
            .next()
        else {
            return Ok(());
        };
        policy
            .invalidate_last_inspected_runtime(
                redis,
                status.id,
                status.account_id,
                crate::models::account_statuses_cleanup_policy::Action::Unfav,
            )
            .await
    }
}

pub async fn announce_trends_to_subscribed_fasp(
    redis: &mut ConnectionManager,
    status_id: i64,
) -> AppResult<Option<String>> {
    if !crate::support::feature::process_feature_enabled("fasp") {
        return Ok(None);
    }
    Ok(crate::app::workers::perform_async(
        redis,
        crate::app::workers::fasp_announce_trend(),
        vec![
            serde_json::Value::from(status_id),
            serde_json::Value::from("favourite"),
        ],
    )
    .await?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reblog_is_redirected_to_the_reblogged_status() {
        let mut status = StatusRow {
            id: 7,
            account_id: 1,
            application_id: None,
            conversation_id: None,
            created_at: NaiveDateTime::default(),
            deleted_at: None,
            edited_at: None,
            in_reply_to_account_id: None,
            in_reply_to_id: None,
            language: None,
            local: None,
            ordered_media_attachment_ids: None,
            poll_id: None,
            quote_approval_policy: 0,
            reblog_of_id: None,
            reply: false,
            sensitive: false,
            spoiler_text: String::new(),
            text: String::new(),
            trendable: None,
            updated_at: NaiveDateTime::default(),
            uri: None,
            url: None,
            visibility: 0,
        };
        assert_eq!(favourited_status_id(&status), 7);

        status.reblog_of_id = Some(3);
        assert_eq!(favourited_status_id(&status), 3);
    }
}
