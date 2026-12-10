use chrono::{DateTime, Utc};

use crate::app::services::activitypub_context::Context;
use crate::app::services::activitypub_fetch_remote_account_service as fetch_remote_account_service;
use crate::app::services::activitypub_fetch_remote_actor_service::Options;
use crate::error::{AppError, AppResult};
use crate::models::async_refresh::AsyncRefresh;
use crate::models::concerns::attachmentable::Storage;
use crate::models::fasp::provider::Provider;

pub fn redis_key(query: &str) -> String {
    let digest = openssl::hash::hash(openssl::hash::MessageDigest::md5(), query.as_bytes())
        .expect("md5 is available");
    format!(
        "fasp:account_search:{}",
        crate::vendor::base64::strict_encode64(&digest)
    )
}

pub fn search_path(query: &str) -> String {
    let encode = crate::app::lib::translation_service::form_component;
    format!("/account_search/v0/search?limit=10&term={}", encode(query))
}

pub async fn perform(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    query: &str,
    fasp_enabled: bool,
    now: DateTime<Utc>,
) -> AppResult<()> {
    if !fasp_enabled {
        return Ok(());
    }

    let mut redis = context.redis.clone();
    let mut refresh = AsyncRefresh::new(&mut redis, &redis_key(query)).await?;

    let providers = Provider::with_capability(context.pool, "account_search").await?;
    if providers.is_empty() {
        refresh.finish(&mut redis).await?;
        return Ok(());
    }

    let path = search_path(query);
    let mut failure: Option<AppError> = None;

    for provider in providers {
        let uris = match fetch_uris(context, &provider, &path, now).await {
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

            if found.is_some() {
                refresh.increment_result_count(&mut redis, 1).await?;
            }
        }
    }

    refresh.finish(&mut redis).await?;

    match failure {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

pub async fn fetch_uris(
    context: &mut Context<'_>,
    provider: &Provider,
    path: &str,
    now: DateTime<Utc>,
) -> AppResult<Option<Vec<String>>> {
    let mut collected: Option<Vec<String>> = None;

    let outcome = super::base_worker::with_provider(context.pool, provider, now, || async {
        let mut redis = context.redis.clone();
        let parsed = crate::app::lib::fasp_request::perform(
            context.pool,
            &mut redis,
            context.environment,
            provider,
            "get",
            path,
            None,
            now,
        )
        .await?;
        collected = Some(
            parsed
                .and_then(|parsed| serde_json::from_value::<Vec<String>>(parsed).ok())
                .unwrap_or_default(),
        );
        Ok(())
    })
    .await?;

    match outcome {
        super::base_worker::Outcome::Skipped => Ok(None),
        super::base_worker::Outcome::Ran(Err(error)) => Err(AppError::Internal(error.to_string())),
        super::base_worker::Outcome::Ran(Ok(())) => Ok(collected),
    }
}
