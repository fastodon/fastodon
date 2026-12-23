use serde_json::{json, Value};
use sqlx::PgPool;

use crate::error::AppResult;
use crate::models::media_attachment::MediaAttachmentRow;
use crate::models::status::StatusRow;

pub async fn compose(pool: &PgPool, status: &StatusRow, private: bool) -> AppResult<Value> {
    let searchable_by = if private {
        Some(crate::models::concerns::status::search_concern::searchable_by(pool, status.id).await?)
    } else {
        None
    };
    compose_loaded(pool, status, searchable_by).await
}

pub async fn compose_with_searchable_by(
    pool: &PgPool,
    status: &StatusRow,
    searchable_by: Vec<i64>,
) -> AppResult<Value> {
    compose_loaded(pool, status, Some(searchable_by)).await
}

async fn compose_loaded(
    pool: &PgPool,
    status: &StatusRow,
    searchable_by: Option<Vec<i64>>,
) -> AppResult<Value> {
    let attachments = MediaAttachmentRow::for_status(pool, status.id).await?;
    let attachment_ids = attachments
        .iter()
        .map(|attachment| attachment.id)
        .collect::<Vec<_>>();
    let ordered_ids = crate::models::status::ordered_media_attachments(
        &attachment_ids,
        status.ordered_media_attachment_ids.as_deref(),
    );
    let ordered = ordered_ids
        .iter()
        .filter_map(|id| attachments.iter().find(|attachment| attachment.id == *id))
        .collect::<Vec<_>>();
    let poll_options: Option<Vec<String>> =
        sqlx::query_scalar("SELECT options FROM polls WHERE status_id=$1")
            .bind(status.id)
            .fetch_optional(pool)
            .await?;
    let tags: Vec<String> = sqlx::query_scalar(
        "SELECT COALESCE(tags.display_name,tags.name) FROM tags \
         JOIN statuses_tags ON statuses_tags.tag_id=tags.id \
         WHERE statuses_tags.status_id=$1 AND LENGTH(tags.name)<=512 ORDER BY tags.id",
    )
    .bind(status.id)
    .fetch_all(pool)
    .await?;
    let preview_type: Option<i32> = sqlx::query_scalar(
        "SELECT preview_cards.type FROM preview_cards \
         JOIN preview_cards_statuses ON preview_cards_statuses.preview_card_id=preview_cards.id \
         WHERE preview_cards_statuses.status_id=$1 ORDER BY preview_cards.id LIMIT 1",
    )
    .bind(status.id)
    .fetch_optional(pool)
    .await?;
    let with_quote: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM quotes WHERE status_id=$1)")
            .bind(status.id)
            .fetch_one(pool)
            .await?;
    let media_types = ordered
        .iter()
        .map(|attachment| {
            usize::try_from(attachment.kind)
                .ok()
                .and_then(|kind| crate::models::media_attachment::TYPES.get(kind))
                .copied()
                .unwrap_or("unknown")
        })
        .collect::<Vec<_>>();
    let local = status.local.unwrap_or(false) || status.uri.is_none();
    let text = crate::models::concerns::status::search_concern::searchable_text(
        &status.spoiler_text,
        &status.text,
        local,
        poll_options.as_deref(),
        &ordered
            .iter()
            .map(|attachment| attachment.description.clone())
            .collect::<Vec<_>>(),
    );
    let properties = crate::models::concerns::status::search_concern::searchable_properties(
        &media_types,
        poll_options.is_some(),
        preview_type.is_some(),
        preview_type == Some(crate::models::preview_card::Type::Video.as_i32()),
        status.sensitive,
        status.reply,
        with_quote,
    );
    let mut document = json!({
        "id": status.id,
        "account_id": status.account_id,
        "text": text,
        "tags": tags,
        "language": status.language,
        "properties": properties,
        "created_at": super::concerns::datetime_clamping_concern::json_time(status.created_at),
    });
    if let Some(searchable_by) = searchable_by {
        document["searchable_by"] = json!(searchable_by);
    }
    Ok(document)
}
