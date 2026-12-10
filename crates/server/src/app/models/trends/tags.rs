use std::collections::HashSet;

use chrono::{DateTime, Duration, Utc};
use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::error::AppResult;
use crate::models::status::{StatusRow, Visibility};
use crate::models::trends::history::History;
use crate::models::trends::statuses::AuthorFacts;
use crate::models::trends::{base, base::Options, query::Query};

pub const PREFIX: &str = "trending_tags";
pub const DEFAULT_OPTIONS: Options = Options {
    threshold: 5.0,
    review_threshold: 3,
    max_score_cooldown_seconds: 172_800,
    max_score_halflife_seconds: 14_400.0,
    score_halflife_seconds: 0.0,
    decay_threshold: 1.0,
};

pub fn used_key(at_time: DateTime<Utc>) -> String {
    crate::models::trends::statuses::used_key_for(PREFIX, at_time)
}

pub fn query() -> Query {
    Query::default()
}

pub async fn refresh(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    at_time: DateTime<Utc>,
    trendable_by_default: bool,
    options: Options,
) -> AppResult<()> {
    let mut ids: HashSet<i64> = sqlx::query_scalar("SELECT tag_id FROM tag_trends")
        .fetch_all(pool)
        .await?
        .into_iter()
        .collect();
    ids.extend(base::recently_used_ids(PREFIX, redis, at_time).await?);
    let mut ids: Vec<i64> = ids.into_iter().collect();
    ids.sort_unstable();
    for batch in ids.chunks(1_000) {
        for tag in crate::models::tag::TagRow::find_by_ids(pool, batch).await? {
            calculate_score(pool, redis, &tag, at_time, trendable_by_default, options).await?;
        }
    }
    crate::models::tag_trend::TagTrend::recalculate_ordered_rank(pool).await?;
    Ok(())
}

async fn calculate_score(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    tag: &crate::models::tag::TagRow,
    at_time: DateTime<Utc>,
    trendable_by_default: bool,
    options: Options,
) -> AppResult<()> {
    let history = History::new("tags", tag.id);
    let mut expected = history
        .get(at_time - Duration::days(1))
        .accounts(redis)
        .await? as f64;
    if expected == 0.0 {
        expected = 1.0;
    }
    let observed = history.get(at_time).accounts(redis).await? as f64;
    let mut max_time = tag.max_score_at.map(|value| value.and_utc());
    let mut max_score = tag.max_score.unwrap_or(0.0);
    if max_time
        .is_none_or(|value| value < at_time - Duration::seconds(options.max_score_cooldown_seconds))
    {
        max_score = 0.0;
    }
    let score = base::score(expected, observed, options.threshold);
    if score > max_score {
        max_score = score;
        max_time = Some(at_time);
        sqlx::query("UPDATE tags SET max_score=$2,max_score_at=$3 WHERE id=$1")
            .bind(tag.id)
            .bind(max_score)
            .bind(at_time.naive_utc())
            .execute(pool)
            .await?;
    }
    let decaying = match max_time {
        Some(max_time) if max_score != 0.0 => base::decayed(
            max_score,
            (at_time - max_time).num_milliseconds() as f64 / 1000.0,
            options.max_score_halflife_seconds,
        ),
        _ => 0.0,
    };
    if decaying >= options.decay_threshold {
        sqlx::query(
            "INSERT INTO tag_trends (tag_id,score,language,allowed) VALUES ($1,$2,'',$3) \
             ON CONFLICT (tag_id,language) DO UPDATE SET score=EXCLUDED.score,allowed=EXCLUDED.allowed",
        )
        .bind(tag.id)
        .bind(decaying)
        .bind(tag.is_trendable(trendable_by_default))
        .execute(pool)
        .await?;
    } else {
        sqlx::query("DELETE FROM tag_trends WHERE tag_id=$1")
            .bind(tag.id)
            .execute(pool)
            .await?;
    }
    Ok(())
}

pub async fn request_review(
    pool: &PgPool,
    at_time: DateTime<Utc>,
    trendable_by_default: bool,
    options: Options,
) -> AppResult<Vec<crate::models::tag::TagRow>> {
    let threshold: Option<f64> = sqlx::query_scalar(
        "SELECT score FROM tag_trends WHERE allowed=TRUE AND rank <= $1 \
         ORDER BY rank DESC LIMIT 1",
    )
    .bind(options.review_threshold)
    .fetch_optional(pool)
    .await?;
    let candidates = sqlx::query_as::<_, crate::models::tag::TagRow>(sqlx::AssertSqlSafe(format!(
        "SELECT {} FROM tags JOIN tag_trends ON tag_trends.tag_id=tags.id \
         WHERE tag_trends.allowed=FALSE AND tag_trends.score>$1",
        crate::models::tag::QUALIFIED_COLUMNS
    )))
    .bind(threshold.unwrap_or(0.0))
    .fetch_all(pool)
    .await?;
    let mut tags = Vec::new();
    for tag in candidates {
        if tag.is_trendable(trendable_by_default)
            || tag.reviewed_at.is_some()
            || tag.requested_review_at.is_some()
        {
            continue;
        }
        sqlx::query("UPDATE tags SET requested_review_at=$2,updated_at=$2 WHERE id=$1")
            .bind(tag.id)
            .bind(at_time.naive_utc())
            .execute(pool)
            .await?;
        tags.push(tag);
    }
    Ok(tags)
}

pub fn registers(status: &StatusRow, author: &AuthorFacts) -> bool {
    status.reblog_of_id.is_none()
        && Visibility::from_i32(status.visibility) == Some(Visibility::Public)
        && !author.silenced
}

pub async fn add(
    redis: &mut ConnectionManager,
    tag_id: i64,
    account_id: i64,
    at_time: DateTime<Utc>,
) -> AppResult<()> {
    History::new("tags", tag_id)
        .add(redis, account_id, at_time)
        .await?;
    crate::models::trends::statuses::record_used_id_for(PREFIX, redis, tag_id, at_time).await
}

pub async fn register(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    status: &StatusRow,
    author: &AuthorFacts,
    now: DateTime<Utc>,
) -> AppResult<usize> {
    if !registers(status, author) {
        return Ok(0);
    }

    let usable: Vec<i64> = sqlx::query_scalar(
        "SELECT tags.id FROM statuses_tags \
         JOIN tags ON tags.id = statuses_tags.tag_id \
         WHERE statuses_tags.status_id = $1",
    )
    .bind(status.id)
    .fetch_all(pool)
    .await?;

    let mut added = 0;
    for tag in crate::models::tag::TagRow::find_many(pool, &usable).await? {
        if !tag.is_usable() {
            continue;
        }
        add(redis, tag.id, status.account_id, now).await?;
        added += 1;
    }

    Ok(added)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn author(silenced: bool) -> AuthorFacts {
        AuthorFacts {
            discoverable: true,
            silenced,
            sensitized: false,
        }
    }

    fn status(visibility: Visibility, reblog: bool) -> StatusRow {
        let mut row = crate::models::trends::statuses::tests_status();
        row.visibility = visibility.as_i32();
        row.reblog_of_id = reblog.then_some(99);
        row
    }

    #[test]
    fn only_an_original_public_status_from_an_unsilenced_author_registers() {
        assert!(registers(
            &status(Visibility::Public, false),
            &author(false)
        ));
        assert!(!registers(
            &status(Visibility::Public, true),
            &author(false)
        ));
        assert!(!registers(
            &status(Visibility::Unlisted, false),
            &author(false)
        ));
        assert!(!registers(
            &status(Visibility::Public, false),
            &author(true)
        ));
    }

    #[test]
    fn the_used_key_is_namespaced_to_tags() {
        let now = DateTime::from_timestamp(1_700_000_000, 0).expect("timestamp");
        assert!(used_key(now).starts_with("trending_tags:used:"));
    }
}
