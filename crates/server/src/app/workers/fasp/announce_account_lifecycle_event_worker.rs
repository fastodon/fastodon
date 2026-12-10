use chrono::{DateTime, Utc};
use sqlx::PgPool;

use crate::error::AppResult;
use crate::models::fasp::subscription::Subscription;

pub fn announcement_body(
    subscription_id: i64,
    category: &str,
    event_type: &str,
    uri: &str,
) -> serde_json::Value {
    serde_json::json!({
        "source": { "subscription": { "id": subscription_id.to_string() } },
        "category": category,
        "eventType": event_type,
        "objectUris": [uri],
    })
}

pub async fn perform(
    pool: &PgPool,
    redis: &mut redis::aio::ConnectionManager,
    environment: &crate::app::lib::request::Environment,
    category: &str,
    uri: &str,
    event_type: &str,
    now: DateTime<Utc>,
) -> AppResult<()> {
    for subscription in Subscription::active_category_and_type(pool, category, "lifecycle").await? {
        let provider =
            crate::models::fasp::provider::Provider::find(pool, subscription.fasp_provider_id)
                .await?;
        let body = announcement_body(subscription.id, category, event_type, uri);
        let outcome = super::base_worker::with_provider(pool, &provider, now, || async {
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
            return Err(crate::error::AppError::Internal(error.to_string()));
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_announcement_names_its_subscription_category_and_event() {
        assert_eq!(
            announcement_body(7, "account", "delete", "https://example.com/users/a"),
            serde_json::json!({
                "source": { "subscription": { "id": "7" } },
                "category": "account",
                "eventType": "delete",
                "objectUris": ["https://example.com/users/a"],
            })
        );
    }
}
