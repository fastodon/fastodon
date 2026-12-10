use chrono::{DateTime, Utc};
use sqlx::PgPool;

use crate::app::lib::activitypub::tag_manager::Uris;
use crate::error::{AppError, AppResult};
use crate::models::fasp::backfill_request::BackfillRequest;
use crate::models::fasp::provider::Provider;

pub fn announcement_body(
    backfill_request_id: i64,
    category: &str,
    object_uris: &[Option<String>],
    more_objects_available: bool,
) -> serde_json::Value {
    serde_json::json!({
        "source": { "backfillRequest": { "id": backfill_request_id.to_string() } },
        "category": category,
        "objectUris": object_uris,
        "moreObjectsAvailable": more_objects_available,
    })
}

pub async fn perform(
    pool: &PgPool,
    redis: &mut redis::aio::ConnectionManager,
    environment: &crate::app::lib::request::Environment,
    uris: &Uris,
    backfill_request_id: i64,
    now: DateTime<Utc>,
) -> AppResult<()> {
    let request = match BackfillRequest::find(pool, backfill_request_id).await {
        Ok(request) => request,
        Err(AppError::NotFound) => return Ok(()),
        Err(error) => return Err(error),
    };
    let provider = Provider::find(pool, request.fasp_provider_id).await?;

    let next_ids = request.next_ids(pool).await?;
    let object_uris = request.next_uris(pool, uris).await?;
    let more = request.more_objects_available(pool, &next_ids).await?;
    let body = announcement_body(request.id, &request.category, &object_uris, more);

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

    match outcome {
        super::base_worker::Outcome::Skipped => Ok(()),
        super::base_worker::Outcome::Ran(Err(error)) => Err(AppError::Internal(error.to_string())),
        super::base_worker::Outcome::Ran(Ok(())) => {
            request.advance(pool).await?;
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_announcement_names_its_backfill_request_and_batch() {
        assert_eq!(
            announcement_body(3, "content", &[Some("https://a/1".to_owned()), None], true),
            serde_json::json!({
                "source": { "backfillRequest": { "id": "3" } },
                "category": "content",
                "objectUris": ["https://a/1", null],
                "moreObjectsAvailable": true,
            })
        );
    }
}
