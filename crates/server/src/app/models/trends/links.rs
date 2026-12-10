use crate::vendor::ruby_string::is_blank;
use std::collections::HashSet;

use chrono::{DateTime, Duration, Utc};
use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::error::{AppError, AppResult};
use crate::models::preview_card::PreviewCard;
use crate::models::preview_card_provider::PreviewCardProvider;
use crate::models::status::{StatusRow, Visibility};
use crate::models::trends::base::{self, Options};
use crate::models::trends::history::History;
use crate::models::trends::query::Query;

pub const PREFIX: &str = "trending_links";
pub const DEFAULT_OPTIONS: Options = Options {
    threshold: 5.0,
    review_threshold: 3,
    max_score_cooldown_seconds: 172_800,
    max_score_halflife_seconds: 28_800.0,
    score_halflife_seconds: 0.0,
    decay_threshold: 1.0,
};

pub async fn register(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    status: &StatusRow,
    at_time: DateTime<Utc>,
) -> AppResult<bool> {
    let proper = match status.reblog_of_id {
        Some(id) => StatusRow::find(pool, id).await?,
        None => status.clone(),
    };
    let proper_silenced: bool =
        sqlx::query_scalar("SELECT silenced_at IS NOT NULL FROM accounts WHERE id=$1")
            .bind(proper.account_id)
            .fetch_one(pool)
            .await?;
    let status_silenced: bool =
        sqlx::query_scalar("SELECT silenced_at IS NOT NULL FROM accounts WHERE id=$1")
            .bind(status.account_id)
            .fetch_one(pool)
            .await?;
    if Visibility::from_i32(proper.visibility) != Some(Visibility::Public)
        || Visibility::from_i32(status.visibility) != Some(Visibility::Public)
        || proper_silenced
        || status_silenced
        || !is_blank(&proper.spoiler_text)
        || proper.sensitive
    {
        return Ok(false);
    }
    let card = sqlx::query_as::<_, PreviewCard>(sqlx::AssertSqlSafe(format!(
        "SELECT {} FROM preview_cards JOIN preview_cards_statuses \
         ON preview_cards_statuses.preview_card_id=preview_cards.id \
         WHERE preview_cards_statuses.status_id=$1 ORDER BY preview_cards.id LIMIT 1",
        crate::models::preview_card::QUALIFIED_CARD_COLUMNS
    )))
    .bind(proper.id)
    .fetch_optional(pool)
    .await?;
    let Some(card) = card.filter(PreviewCard::is_appropriate_for_trends) else {
        return Ok(false);
    };
    add(redis, &card, status.account_id, at_time).await?;
    Ok(true)
}

pub async fn add(
    redis: &mut ConnectionManager,
    card: &PreviewCard,
    account_id: i64,
    at_time: DateTime<Utc>,
) -> AppResult<()> {
    History::new("links", card.id)
        .add(redis, account_id, at_time)
        .await?;
    base::record_used_id(PREFIX, redis, card.id, at_time).await
}

pub fn query() -> Query {
    Query::default()
}

pub async fn refresh(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    at_time: DateTime<Utc>,
    options: Options,
) -> AppResult<()> {
    let mut ids: HashSet<i64> =
        sqlx::query_scalar("SELECT preview_card_id FROM preview_card_trends")
            .fetch_all(pool)
            .await?
            .into_iter()
            .collect();
    ids.extend(base::recently_used_ids(PREFIX, redis, at_time).await?);
    for id in ids {
        match PreviewCard::find(pool, id).await {
            Ok(card) => calculate_score(pool, redis, &card, at_time, options).await?,
            Err(AppError::NotFound) => {}
            Err(error) => return Err(error),
        }
    }
    crate::models::preview_card_trend::PreviewCardTrend::recalculate_ordered_rank(pool).await?;
    Ok(())
}

async fn calculate_score(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    card: &PreviewCard,
    at_time: DateTime<Utc>,
    options: Options,
) -> AppResult<()> {
    let history = History::new("links", card.id);
    let mut expected = history
        .get(at_time - Duration::days(1))
        .accounts(redis)
        .await? as f64;
    if expected == 0.0 {
        expected = 1.0;
    }
    let observed = history.get(at_time).accounts(redis).await? as f64;
    let mut max_time = card.max_score_at.map(|value| value.and_utc());
    let mut max_score = card.max_score.unwrap_or(0.0);
    if max_time
        .is_none_or(|value| value < at_time - Duration::seconds(options.max_score_cooldown_seconds))
    {
        max_score = 0.0;
    }
    let score = base::score(expected, observed, options.threshold);
    if score > max_score {
        max_score = score;
        max_time = Some(at_time);
        sqlx::query("UPDATE preview_cards SET max_score=$2,max_score_at=$3 WHERE id=$1")
            .bind(card.id)
            .bind(max_score)
            .bind(at_time.naive_utc())
            .execute(pool)
            .await?;
    }
    let decaying = match max_time {
        Some(max_time)
            if max_score != 0.0
                && crate::app::helpers::languages_helper::valid_locale(
                    card.language.as_deref(),
                ) =>
        {
            base::decayed(
                max_score,
                (at_time - max_time).num_milliseconds() as f64 / 1000.0,
                options.max_score_halflife_seconds,
            )
        }
        _ => 0.0,
    };
    if decaying >= options.decay_threshold {
        let allowed = card.is_trendable(pool).await?.unwrap_or(false);
        sqlx::query(
            "INSERT INTO preview_card_trends (preview_card_id,score,language,allowed) \
             VALUES ($1,$2,$3,$4) ON CONFLICT (preview_card_id) DO UPDATE SET \
             score=EXCLUDED.score,language=EXCLUDED.language,allowed=EXCLUDED.allowed",
        )
        .bind(card.id)
        .bind(decaying)
        .bind(&card.language)
        .bind(allowed)
        .execute(pool)
        .await?;
    } else {
        sqlx::query("DELETE FROM preview_card_trends WHERE preview_card_id=$1")
            .bind(card.id)
            .execute(pool)
            .await?;
    }
    Ok(())
}

pub async fn request_review(
    pool: &PgPool,
    at_time: DateTime<Utc>,
    options: Options,
) -> AppResult<Vec<PreviewCard>> {
    let locales: Vec<Option<String>> =
        sqlx::query_scalar("SELECT DISTINCT language FROM preview_card_trends")
            .fetch_all(pool)
            .await?;
    let mut cards = Vec::new();
    for language in locales {
        let threshold: Option<f64> = sqlx::query_scalar(
            "SELECT score FROM preview_card_trends WHERE language IS NOT DISTINCT FROM $1 \
             AND allowed=TRUE AND rank <= $2 ORDER BY rank DESC LIMIT 1",
        )
        .bind(&language)
        .bind(options.review_threshold)
        .fetch_optional(pool)
        .await?;
        let candidates = sqlx::query_as::<_, PreviewCard>(sqlx::AssertSqlSafe(format!(
            "SELECT {} FROM preview_cards JOIN preview_card_trends \
             ON preview_card_trends.preview_card_id=preview_cards.id \
             WHERE preview_card_trends.language IS NOT DISTINCT FROM $1 \
             AND preview_card_trends.allowed=FALSE AND preview_card_trends.score>$2",
            crate::models::preview_card::QUALIFIED_CARD_COLUMNS
        )))
        .bind(&language)
        .bind(threshold.unwrap_or(0.0))
        .fetch_all(pool)
        .await?;
        for card in candidates {
            if card.is_trendable(pool).await? == Some(true)
                || !card.requires_review_notification(pool).await?
            {
                continue;
            }
            let domain = crate::models::preview_card::domain(&card.url).unwrap_or_default();
            let provider = match PreviewCardProvider::matching_domain(pool, Some(&domain)).await? {
                Some(provider) => provider,
                None => PreviewCardProvider::create(pool, &domain)
                    .await?
                    .map_err(|error| crate::error::AppError::Validation(error.to_string()))?,
            };
            sqlx::query(
                "UPDATE preview_card_providers SET requested_review_at=$2,updated_at=$2 WHERE id=$1",
            )
            .bind(provider.id)
            .bind(at_time.naive_utc())
            .execute(pool)
            .await?;
            cards.push(card);
        }
    }
    Ok(cards)
}
