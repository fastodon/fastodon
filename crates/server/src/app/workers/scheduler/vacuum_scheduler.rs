use chrono::{DateTime, Utc};
use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::lib::vacuum::{
    access_tokens_vacuum, backups_vacuum, feeds_vacuum, imports_vacuum, media_attachments_vacuum,
    preview_cards_vacuum, statuses_vacuum,
};
use crate::config::Env;
use crate::error::AppResult;
use crate::models::content_retention_policy;
use crate::support::paperclip::attachment::Options;
use crate::support::paperclip::storage::Backend;

pub struct Context<'a> {
    pub pool: &'a PgPool,
    pub redis: &'a mut ConnectionManager,
    pub options: &'a Options,
    pub env: &'a Env,
    pub backend: &'a Backend,
    pub settings: &'a crate::app::services::activitypub_context::Settings,
    pub now: DateTime<Utc>,
}

pub async fn perform(context: &mut Context<'_>) -> AppResult<()> {
    let content_cache = content_retention_policy::content_cache_retention_period(
        context.pool,
        context.redis,
        context.settings,
    )
    .await?;
    let media_cache = content_retention_policy::media_cache_retention_period(
        context.pool,
        context.redis,
        context.settings,
    )
    .await?;
    let backups = content_retention_policy::backups_retention_period(
        context.pool,
        context.redis,
        context.settings,
    )
    .await?;

    if let Err(error) =
        statuses_vacuum::perform(context.pool, context.redis, content_cache, context.now).await
    {
        tracing::error!("Error while running Vacuum::StatusesVacuum: {error}");
    }

    if let Err(error) = media_attachments_vacuum::perform(
        context.pool,
        context.options,
        context.env,
        context.backend,
        media_cache,
        context.now,
    )
    .await
    {
        tracing::error!("Error while running Vacuum::MediaAttachmentsVacuum: {error}");
    }

    if let Err(error) = preview_cards_vacuum::perform(
        context.pool,
        context.options,
        context.env,
        context.backend,
        media_cache,
        context.now,
    )
    .await
    {
        tracing::error!("Error while running Vacuum::PreviewCardsVacuum: {error}");
    }

    if let Err(error) = backups_vacuum::perform(
        context.pool,
        context.options,
        context.backend,
        backups,
        context.now,
    )
    .await
    {
        tracing::error!("Error while running Vacuum::BackupsVacuum: {error}");
    }

    if let Err(error) = access_tokens_vacuum::perform(context.pool, context.now.naive_utc()).await {
        tracing::error!("Error while running Vacuum::AccessTokensVacuum: {error}");
    }

    if let Err(error) = feeds_vacuum::perform(context.pool, context.redis).await {
        tracing::error!("Error while running Vacuum::FeedsVacuum: {error}");
    }

    if let Err(error) = imports_vacuum::perform(context.pool, context.now).await {
        tracing::error!("Error while running Vacuum::ImportsVacuum: {error}");
    }

    Ok(())
}
