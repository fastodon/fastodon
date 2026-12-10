use chrono::{DateTime, Utc};

use crate::app::lib::activitypub_tag_manager::Target;
use crate::app::services::activitypub_context::Context;
use crate::app::services::activitypub_fetch_remote_account_service as fetch_remote_account_service;
use crate::app::services::activitypub_fetch_remote_actor_service::Options;
use crate::error::{AppError, AppResult};
use crate::models::account;
use crate::models::async_refresh::AsyncRefresh;
use crate::models::concerns::attachmentable::Storage;
use crate::models::fasp::provider::Provider;

pub fn redis_key(account_id: i64) -> String {
    format!("fasp:follow_recommendation:{account_id}")
}

pub fn accounts_path(account_uri: &str) -> String {
    format!(
        "/follow_recommendation/v0/accounts?accountUri={}",
        crate::app::lib::translation_service::form_component(account_uri)
    )
}

pub async fn perform(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    account_id: i64,
    fasp_enabled: bool,
    now: DateTime<Utc>,
) -> AppResult<()> {
    if !fasp_enabled {
        return Ok(());
    }

    let mut redis = context.redis.clone();
    let mut refresh = AsyncRefresh::new(&mut redis, &redis_key(account_id)).await?;

    let account = match account::find(context.pool, account_id).await {
        Ok(account) => account,
        Err(AppError::NotFound) => {
            refresh.finish(&mut redis).await?;
            return Ok(());
        }
        Err(error) => {
            refresh.finish(&mut redis).await?;
            return Err(error);
        }
    };

    let providers = Provider::with_capability(context.pool, "follow_recommendation").await?;
    if providers.is_empty() {
        refresh.finish(&mut redis).await?;
        return Ok(());
    }

    let Some(account_uri) = context.uris.uri_for(&Target::Account(
        crate::app::lib::inline_renderer::account_ref(&account),
    )) else {
        refresh.finish(&mut redis).await?;
        return Ok(());
    };
    let path = accounts_path(&account_uri);

    let mut failure: Option<AppError> = None;

    for provider in providers {
        let uris =
            match super::account_search_worker::fetch_uris(context, &provider, &path, now).await {
                Ok(Some(uris)) => uris,
                Ok(None) => continue,
                Err(error) => {
                    failure = Some(error);
                    continue;
                }
            };

        for uri in uris {
            let known: bool =
                sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM accounts WHERE uri = $1)")
                    .bind(&uri)
                    .fetch_one(context.pool)
                    .await?;
            if known {
                continue;
            }

            let found =
                fetch_remote_account_service::call(context, storage, &uri, &Options::suppressing())
                    .await?
                    .ok()
                    .flatten();

            if let Some(found) = found {
                crate::models::fasp::follow_recommendation::FollowRecommendation::create(
                    context.pool,
                    account.id,
                    found.id,
                )
                .await?;
                refresh.increment_result_count(&mut redis, 1).await?;
            }
        }
    }

    crate::config::cache::delete(
        &mut redis,
        &format!("follow_recommendations/{}", account.id),
    )
    .await?;
    refresh.finish(&mut redis).await?;

    match failure {
        Some(error) => Err(error),
        None => Ok(()),
    }
}
