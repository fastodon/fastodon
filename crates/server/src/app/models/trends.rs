use chrono::{DateTime, Utc};
use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::error::AppResult;
use crate::models::preview_card::PreviewCard;
use crate::models::status::StatusRow;
use crate::models::tag::TagRow;

pub mod base;
pub mod history;
pub mod links;
pub mod preview_card_batch;
pub mod preview_card_filter;
pub mod preview_card_provider_batch;
pub mod preview_card_provider_filter;
pub mod query;
pub mod status_batch;
pub mod status_filter;
pub mod statuses;
pub mod tag_batch;
pub mod tag_filter;
pub mod tags;

#[derive(Debug, Clone)]
pub struct ReviewBatch {
    pub links: Vec<PreviewCard>,
    pub tags: Vec<TagRow>,
    pub statuses: Vec<StatusRow>,
}

impl ReviewBatch {
    pub fn is_empty(&self) -> bool {
        self.links.is_empty() && self.tags.is_empty() && self.statuses.is_empty()
    }
}

pub async fn register(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    status: &StatusRow,
    at_time: DateTime<Utc>,
) -> AppResult<()> {
    links::register(pool, redis, status, at_time).await?;
    let author = statuses::author_facts(pool, status.account_id).await?;
    tags::register(pool, redis, status, &author, at_time).await?;
    statuses::register(pool, redis, status, at_time).await?;
    Ok(())
}

pub async fn refresh(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    at_time: DateTime<Utc>,
    trendable_by_default: bool,
) -> AppResult<()> {
    links::refresh(pool, redis, at_time, links::DEFAULT_OPTIONS).await?;
    tags::refresh(
        pool,
        redis,
        at_time,
        trendable_by_default,
        tags::DEFAULT_OPTIONS,
    )
    .await?;
    statuses::refresh(
        pool,
        redis,
        at_time,
        trendable_by_default,
        statuses::DEFAULT_OPTIONS,
    )
    .await
}

pub async fn request_review(
    pool: &PgPool,
    at_time: DateTime<Utc>,
    enabled: bool,
    skip_review: bool,
    trendable_by_default: bool,
) -> AppResult<ReviewBatch> {
    if !enabled || skip_review {
        return Ok(ReviewBatch {
            links: Vec::new(),
            tags: Vec::new(),
            statuses: Vec::new(),
        });
    }
    Ok(ReviewBatch {
        links: links::request_review(pool, at_time, links::DEFAULT_OPTIONS).await?,
        tags: tags::request_review(pool, at_time, trendable_by_default, tags::DEFAULT_OPTIONS)
            .await?,
        statuses: statuses::request_review(
            pool,
            at_time,
            trendable_by_default,
            statuses::DEFAULT_OPTIONS,
        )
        .await?,
    })
}

pub async fn notify_reviewers(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    batch: &ReviewBatch,
) -> AppResult<usize> {
    if batch.is_empty() {
        return Ok(0);
    }
    let user_ids = crate::models::user::PersistedUser::those_who_can(
        pool,
        &[crate::models::user_role::Privilege::ManageTaxonomies],
    )
    .await?;
    let mut delivered = 0;
    for user_id in user_ids {
        let account_id: i64 = sqlx::query_scalar("SELECT account_id FROM users WHERE id = $1")
            .bind(user_id)
            .fetch_one(pool)
            .await?;

        let settings = crate::models::concerns::user::has_settings::HasSettings::load(
            pool,
            user_id,
            &crate::models::user::mailer_locale(),
        )
        .await
        .map_err(|error| crate::error::AppError::Internal(error.to_string()))?;

        if !settings.allows_trends_review_emails() {
            continue;
        }
        crate::app::workers::admin_mail_delivery::enqueue(
            redis,
            account_id,
            crate::app::workers::admin_mail_delivery::Action::NewTrends {
                link_ids: batch.links.iter().map(|row| row.id).collect(),
                tag_ids: batch.tags.iter().map(|row| row.id).collect(),
                status_ids: batch.statuses.iter().map(|row| row.id).collect(),
            },
            &crate::models::user::mailer_locale(),
        )
        .await?;
        delivered += 1;
    }
    Ok(delivered)
}

pub fn available_locales() -> Vec<String> {
    let mut locales = Vec::new();
    for (locale, _) in crate::app::helpers::languages_helper::supported_locales() {
        let base = locale.split(['_', '-']).next().unwrap_or(locale).to_owned();
        if !locales.contains(&base) {
            locales.push(base);
        }
    }
    locales
}
