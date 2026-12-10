use std::collections::HashSet;

use crate::app::services::fetch_link_card_service::{self, Context, Facts};
use crate::error::AppResult;
use crate::models::status::StatusRow;

pub async fn perform(
    context: &mut Context<'_>,
    status_id: i64,
    original_url: Option<&str>,
) -> AppResult<()> {
    let Some(row) = StatusRow::find_by_id(context.pool, status_id).await? else {
        return Ok(());
    };

    let facts = status_facts(context, &row).await?;
    fetch_link_card_service::call(context, row.id, &facts, original_url).await
}

async fn status_facts(context: &Context<'_>, row: &StatusRow) -> AppResult<Facts> {
    let with_preview_card: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM preview_cards_statuses WHERE status_id = $1)",
    )
    .bind(row.id)
    .fetch_one(context.pool)
    .await?;

    let with_media: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM media_attachments WHERE status_id = $1)")
            .bind(row.id)
            .fetch_one(context.pool)
            .await?;

    let with_quote: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM quotes WHERE status_id = $1)")
            .bind(row.id)
            .fetch_one(context.pool)
            .await?;

    Ok(Facts {
        local: row.decision().is_local(),
        text: row.text.clone(),
        mention_hrefs: mention_hrefs(context, row).await?,
        with_preview_card,
        with_media,
        with_quote,
    })
}

async fn mention_hrefs(context: &Context<'_>, row: &StatusRow) -> AppResult<HashSet<String>> {
    let account_ids: Vec<i64> =
        sqlx::query_scalar("SELECT account_id FROM mentions WHERE status_id = $1 ORDER BY id ASC")
            .bind(row.id)
            .fetch_all(context.pool)
            .await?;

    let mut hrefs = HashSet::new();
    for account in crate::models::account::find_by_ids(context.pool, &account_ids).await? {
        if let Some(url) =
            context
                .uris
                .url_for(&crate::app::lib::activitypub_tag_manager::Target::Account(
                    crate::app::lib::inline_renderer::account_ref(&account),
                ))
        {
            hrefs.insert(url);
        }
    }
    Ok(hrefs)
}
