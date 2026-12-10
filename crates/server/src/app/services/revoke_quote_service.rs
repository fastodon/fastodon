use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::workers;
use crate::error::AppResult;
use crate::models::quote::Quote;

pub async fn call(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    quote: &mut Quote,
    payload: impl FnOnce(&Quote) -> Option<String>,
) -> AppResult<()> {
    let quoted_account_id = quote.quoted_account_id;
    quote.reject(pool).await?;

    workers::perform_async(
        redis,
        workers::distribution(),
        vec![
            serde_json::json!(quote.status_id),
            serde_json::json!({ "update": true }),
        ],
    )
    .await?;

    let Some(quoted_status_id) = quote.quoted_status_id else {
        return Ok(());
    };
    let Some(account_id) = quoted_account_id else {
        return Ok(());
    };
    let Some(body) = payload(quote) else {
        return Ok(());
    };

    let mut inboxes =
        crate::app::lib::status_reach_finder::find_inboxes(pool, quote.status_id, true).await?;
    for inbox in
        crate::app::lib::status_reach_finder::find_inboxes(pool, quoted_status_id, true).await?
    {
        if !inboxes.contains(&inbox) {
            inboxes.push(inbox);
        }
    }

    let args: Vec<Vec<serde_json::Value>> = inboxes
        .into_iter()
        .map(|inbox_url| {
            vec![
                serde_json::json!(body),
                serde_json::json!(account_id),
                serde_json::json!(inbox_url),
            ]
        })
        .collect();
    workers::perform_bulk(redis, workers::activitypub_delivery(), args).await?;

    Ok(())
}
