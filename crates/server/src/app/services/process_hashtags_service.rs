use std::collections::HashSet;

use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::error::AppResult;
use crate::models::featured_tag::FeaturedTag;
use crate::models::status::StatusRow;
use crate::models::tag::TagRow;

pub async fn call(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    status: &StatusRow,
    raw_tags: &[String],
) -> AppResult<()> {
    let names = if status.decision().is_local() {
        crate::app::lib::extractor::extract_hashtags(&status.text)
            .into_iter()
            .map(|tag| tag.hashtag)
            .collect::<Vec<_>>()
    } else {
        raw_tags.to_vec()
    };
    let previous = status_tags(pool, status.id).await?;
    let current = TagRow::find_or_create_by_names_indexed(pool, redis, &names).await?;
    replace_status_tags(pool, status.id, &current).await?;

    if !status.is_distributable() {
        return Ok(());
    }

    let previous_ids = previous.iter().map(|tag| tag.id).collect::<HashSet<_>>();
    let current_ids = current.iter().map(|tag| tag.id).collect::<HashSet<_>>();

    for tag_id in current_ids.difference(&previous_ids) {
        if let Some(featured_tag) =
            FeaturedTag::find_by_pair(pool, status.account_id, *tag_id).await?
        {
            featured_tag.increment(pool, status.created_at).await?;
        }
    }

    for tag_id in previous_ids.difference(&current_ids) {
        if let Some(featured_tag) =
            FeaturedTag::find_by_pair(pool, status.account_id, *tag_id).await?
        {
            featured_tag
                .decrement(pool, status.id, status.created_at)
                .await?;
        }
    }

    Ok(())
}

pub async fn status_tags(pool: &PgPool, status_id: i64) -> AppResult<Vec<TagRow>> {
    Ok(sqlx::query_as::<_, TagRow>(sqlx::AssertSqlSafe(format!(
        "SELECT {} FROM tags JOIN statuses_tags ON statuses_tags.tag_id = tags.id \
         WHERE statuses_tags.status_id = $1 ORDER BY tags.id ASC",
        crate::models::tag::QUALIFIED_COLUMNS
    )))
    .bind(status_id)
    .fetch_all(pool)
    .await?)
}

async fn replace_status_tags(pool: &PgPool, status_id: i64, tags: &[TagRow]) -> AppResult<()> {
    let mut transaction = pool.begin().await?;
    sqlx::query("DELETE FROM statuses_tags WHERE status_id = $1")
        .bind(status_id)
        .execute(&mut *transaction)
        .await?;
    for tag in tags {
        sqlx::query("INSERT INTO statuses_tags (status_id, tag_id) VALUES ($1, $2)")
            .bind(status_id)
            .bind(tag.id)
            .execute(&mut *transaction)
            .await?;
    }
    transaction.commit().await?;
    Ok(())
}
