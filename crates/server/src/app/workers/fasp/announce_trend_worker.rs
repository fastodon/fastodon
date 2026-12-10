use chrono::{DateTime, Utc};
use sqlx::PgPool;

use crate::error::{AppError, AppResult};
use crate::models::fasp::provider::Provider;
use crate::models::fasp::subscription::Subscription;
use crate::models::status::StatusRow;

pub fn announcement_body(subscription_id: i64, uri: &str) -> serde_json::Value {
    serde_json::json!({
        "source": { "subscription": { "id": subscription_id.to_string() } },
        "category": "content",
        "eventType": "trending",
        "objectUris": [uri],
    })
}

pub fn threshold_for(subscription: &Subscription, trend_source: &str) -> Option<i32> {
    match trend_source {
        "favourite" => subscription.threshold_likes,
        "reblog" => subscription.threshold_shares,
        "reply" => subscription.threshold_replies,
        _ => None,
    }
}

pub async fn perform(
    pool: &PgPool,
    redis: &mut redis::aio::ConnectionManager,
    environment: &crate::app::lib::request::Environment,
    status_id: i64,
    trend_source: &str,
    now: DateTime<Utc>,
) -> AppResult<()> {
    let status = match StatusRow::find(pool, status_id).await {
        Ok(status) => status,
        Err(AppError::NotFound) => return Ok(()),
        Err(error) => return Err(error),
    };
    let Some(uri) = status.uri.clone() else {
        return Ok(());
    };
    // `return unless status.public_visibility? && status.account.indexable?`
    if crate::models::status::Visibility::from_i32(status.visibility)
        != Some(crate::models::status::Visibility::Public)
    {
        return Ok(());
    }
    let author = crate::models::account::find(pool, status.account_id).await?;
    if !author.indexable {
        return Ok(());
    }

    for subscription in Subscription::active_category_and_type(pool, "content", "trends").await? {
        let provider = Provider::find(pool, subscription.fasp_provider_id).await?;
        let body = announcement_body(subscription.id, &uri);
        let trending = is_trending(pool, &status, &subscription, trend_source, now).await?;

        let outcome = super::base_worker::with_provider(pool, &provider, now, || async {
            if !trending {
                return Ok(());
            }
            crate::app::lib::fasp_request::perform(
                pool,
                redis,
                environment,
                &provider,
                "post",
                "/data_sharing/v0/announcements",
                Some(&body),
                now,
            )
            .await
            .map(|_| ())
        })
        .await?;

        if let super::base_worker::Outcome::Ran(Err(error)) = outcome {
            return Err(AppError::Internal(error.to_string()));
        }
    }

    Ok(())
}

async fn is_trending(
    pool: &PgPool,
    status: &StatusRow,
    subscription: &Subscription,
    trend_source: &str,
    now: DateTime<Utc>,
) -> AppResult<bool> {
    let Some(threshold) = threshold_for(subscription, trend_source) else {
        return Ok(false);
    };

    let sql = match trend_source {
        "favourite" => {
            "SELECT COUNT(*) FROM favourites WHERE status_id = $1 AND ($2::timestamp IS NULL OR created_at >= $2)"
        }
        "reblog" => {
            "SELECT COUNT(*) FROM statuses WHERE reblog_of_id = $1 AND deleted_at IS NULL AND ($2::timestamp IS NULL OR created_at >= $2)"
        }
        "reply" => {
            "SELECT COUNT(*) FROM statuses WHERE in_reply_to_id = $1 AND deleted_at IS NULL AND ($2::timestamp IS NULL OR created_at >= $2)"
        }
        _ => return Ok(false),
    };

    let count: i64 = sqlx::query_scalar(sql)
        .bind(status.id)
        .bind(subscription.timeframe_start(now).map(|at| at.naive_utc()))
        .fetch_one(pool)
        .await?;

    Ok(count >= i64::from(threshold))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_trend_source_reads_its_own_threshold() {
        let subscription = Subscription {
            id: 1,
            category: "content".to_owned(),
            created_at: chrono::DateTime::UNIX_EPOCH.naive_utc(),
            fasp_provider_id: 1,
            max_batch_size: 10,
            subscription_type: "trends".to_owned(),
            threshold_likes: Some(3),
            threshold_replies: Some(4),
            threshold_shares: Some(5),
            threshold_timeframe: Some(60),
            updated_at: chrono::DateTime::UNIX_EPOCH.naive_utc(),
        };
        assert_eq!(threshold_for(&subscription, "favourite"), Some(3));
        assert_eq!(threshold_for(&subscription, "reply"), Some(4));
        assert_eq!(threshold_for(&subscription, "reblog"), Some(5));
        assert_eq!(threshold_for(&subscription, "bogus"), None);
    }
}
