use crate::app::lib::plain_text_formatter::to_plain_text;
use crate::error::AppResult;
use redis::aio::ConnectionManager;
use sqlx::PgPool;

pub async fn queue_indexes(redis: &mut ConnectionManager, status_id: i64) -> AppResult<()> {
    for index in [
        crate::app::chewy::Index::Statuses,
        crate::app::chewy::Index::PublicStatuses,
    ] {
        queue_index(redis, index, status_id).await?;
    }
    Ok(())
}

pub async fn queue_index(
    redis: &mut ConnectionManager,
    index: crate::app::chewy::Index,
    status_id: i64,
) -> AppResult<()> {
    crate::support::chewy::strategy::mastodon::update(
        redis,
        crate::config::chewy::enabled_from_process(),
        index,
        &[status_id],
    )
    .await?;
    Ok(())
}

pub fn searchable_text(
    spoiler_text: &str,
    text: &str,
    local: bool,
    poll_options: Option<&[String]>,
    media_descriptions: &[Option<String>],
) -> String {
    let plain = to_plain_text(text, local);

    let media = media_descriptions
        .iter()
        .map(|description| description.as_deref().unwrap_or(""))
        .collect::<Vec<_>>()
        .join("\n\n");

    let mut parts: Vec<&str> = vec![spoiler_text, &plain];
    let poll_joined;
    if let Some(options) = poll_options {
        poll_joined = options.join("\n\n");
        parts.push(&poll_joined);
    }
    parts.push(&media);

    parts.join("\n\n")
}

pub fn searchable_properties(
    media_types: &[&str],
    with_poll: bool,
    with_preview_card: bool,
    preview_card_video: bool,
    sensitive: bool,
    reply: bool,
    with_quote: bool,
) -> Vec<&'static str> {
    let mut properties = Vec::new();

    if media_types.contains(&"image") {
        properties.push("image");
    }
    if media_types.contains(&"video") {
        properties.push("video");
    }
    if media_types.contains(&"audio") {
        properties.push("audio");
    }
    if !media_types.is_empty() {
        properties.push("media");
    }
    if with_poll {
        properties.push("poll");
    }
    if with_preview_card {
        properties.push("link");
    }
    if preview_card_video {
        properties.push("embed");
    }
    if sensitive {
        properties.push("sensitive");
    }
    if reply {
        properties.push("reply");
    }
    if with_quote {
        properties.push("quote");
    }

    properties
}

pub async fn indexable_ids(pool: &PgPool) -> AppResult<Vec<i64>> {
    Ok(sqlx::query_scalar(
        "SELECT statuses.id FROM statuses \
         JOIN accounts ON accounts.id=statuses.account_id \
         WHERE statuses.deleted_at IS NULL AND statuses.reblog_of_id IS NULL \
           AND statuses.visibility=0 AND accounts.indexable=TRUE \
         ORDER BY statuses.id DESC",
    )
    .fetch_all(pool)
    .await?)
}

pub async fn searchable_by(pool: &PgPool, status_id: i64) -> AppResult<Vec<i64>> {
    let (author_id, local, uri, poll_id): (i64, Option<bool>, Option<String>, Option<i64>) =
        sqlx::query_as("SELECT account_id, local, uri, poll_id FROM statuses WHERE id=$1")
            .bind(status_id)
            .fetch_one(pool)
            .await?;
    let mut ids = Vec::new();
    if local.unwrap_or(false) || uri.is_none() {
        ids.push(author_id);
    }

    let queries = [
        "SELECT mentions.account_id FROM mentions \
         JOIN accounts ON accounts.id=mentions.account_id \
         WHERE mentions.status_id=$1 AND mentions.silent=FALSE AND accounts.domain IS NULL",
        "SELECT favourites.account_id FROM favourites \
         JOIN accounts ON accounts.id=favourites.account_id \
         WHERE favourites.status_id=$1 AND accounts.domain IS NULL",
        "SELECT statuses.account_id FROM statuses \
         JOIN accounts ON accounts.id=statuses.account_id \
         WHERE statuses.deleted_at IS NULL AND statuses.reblog_of_id=$1 \
           AND accounts.domain IS NULL \
         ORDER BY statuses.id DESC",
        "SELECT bookmarks.account_id FROM bookmarks \
         JOIN accounts ON accounts.id=bookmarks.account_id \
         WHERE bookmarks.status_id=$1 AND accounts.domain IS NULL",
    ];
    for query in queries {
        ids.extend(
            sqlx::query_scalar::<_, i64>(query)
                .bind(status_id)
                .fetch_all(pool)
                .await?,
        );
    }
    if let Some(poll_id) = poll_id {
        ids.extend(
            sqlx::query_scalar::<_, i64>(
                "SELECT poll_votes.account_id FROM poll_votes \
                 JOIN accounts ON accounts.id=poll_votes.account_id \
                 WHERE poll_votes.poll_id=$1 AND accounts.domain IS NULL \
                 GROUP BY accounts.id, poll_votes.account_id",
            )
            .bind(poll_id)
            .fetch_all(pool)
            .await?,
        );
    }
    let mut unique = Vec::with_capacity(ids.len());
    for id in ids {
        if !unique.contains(&id) {
            unique.push(id);
        }
    }
    Ok(unique)
}
