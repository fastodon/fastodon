use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::workers;
use crate::error::AppResult;

pub const DELIVERY_BULK_LIMIT: usize = 1_000;

pub async fn distribute(
    redis: &mut ConnectionManager,
    json: &str,
    source_account_id: i64,
    inboxes: Vec<String>,
    exclude_inboxes: &[String],
    options: serde_json::Value,
) -> AppResult<()> {
    let targets: Vec<String> = inboxes
        .into_iter()
        .filter(|inbox| !exclude_inboxes.contains(inbox))
        .collect();

    if targets.is_empty() {
        return Ok(());
    }

    for chunk in targets.chunks(DELIVERY_BULK_LIMIT) {
        let args: Vec<Vec<serde_json::Value>> = chunk
            .iter()
            .map(|inbox_url| {
                vec![
                    serde_json::Value::String(json.to_owned()),
                    serde_json::Value::from(source_account_id),
                    serde_json::Value::String(inbox_url.clone()),
                    options.clone(),
                ]
            })
            .collect();
        workers::perform_bulk_unlimited(redis, workers::activitypub_delivery(), args).await?;
    }

    Ok(())
}

pub async fn perform(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    json: &str,
    source_account_id: i64,
    exclude_inboxes: &[String],
) -> AppResult<()> {
    if crate::models::account::find_by_id(pool, source_account_id)
        .await?
        .is_none()
    {
        return Ok(());
    }

    let inboxes = crate::models::account::follower_inboxes(pool, source_account_id).await?;
    distribute(
        redis,
        json,
        source_account_id,
        inboxes,
        exclude_inboxes,
        serde_json::json!({}),
    )
    .await
}
