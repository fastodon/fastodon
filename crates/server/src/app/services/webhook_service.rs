use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::presenters::webhooks_presenter::event_presenter::EventPresenter;
use crate::app::workers;
use crate::error::AppResult;

pub async fn call(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    event: &EventPresenter,
) -> AppResult<Vec<Option<String>>> {
    let webhook_ids = sqlx::query_scalar::<_, i64>(
        "SELECT id FROM webhooks WHERE enabled = true AND $1 = ANY(events) ORDER BY id",
    )
    .bind(&event.kind)
    .fetch_all(pool)
    .await?;
    let body = event.body();
    let mut jobs = Vec::with_capacity(webhook_ids.len());

    for webhook_id in webhook_ids {
        jobs.push(
            workers::perform_async(
                redis,
                workers::webhooks_delivery(),
                vec![serde_json::json!(webhook_id), serde_json::json!(&body)],
            )
            .await?,
        );
    }

    Ok(jobs)
}
