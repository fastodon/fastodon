use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::serializers::ap_serializer::{self as ap, Ctx};
use crate::app::workers;
use crate::config::MastodonConfig;
use crate::error::{AppError, AppResult};
use crate::models::account::AccountRow;
use crate::models::follow::{Follow, FollowAttributes};
use crate::models::follow_request::FollowRequest;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Options {
    pub reblogs: Option<bool>,
    pub notify: Option<bool>,
    pub languages: Option<Vec<String>>,
    pub bypass_locked: bool,
    pub bypass_limit: bool,
    pub with_rate_limit: bool,
    pub root_url: Option<String>,
    /// `:ref`, the client feature the follow came from.
    pub reference: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Follow(Box<Follow>),
    FollowRequest(Box<FollowRequest>),
    Nothing,
}

/// `FollowMigrationService`: follow the new target, then unfollow the old one.
pub struct Migration<'a> {
    pub old_target: &'a AccountRow,
    pub original_follow_id: Option<i64>,
}

pub async fn call(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    config: &MastodonConfig,
    source: &AccountRow,
    target: Option<&AccountRow>,
    options: &Options,
    ctx: &Ctx,
) -> AppResult<Outcome> {
    call_with(pool, redis, config, source, target, options, None, ctx).await
}

pub async fn call_with(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    config: &MastodonConfig,
    source: &AccountRow,
    target: Option<&AccountRow>,
    options: &Options,
    migration: Option<&Migration<'_>>,
    ctx: &Ctx,
) -> AppResult<Outcome> {
    let root_url = options.root_url.as_deref();
    let Some(target) =
        target.filter(|target| target.id != source.id && !target.decision(false).is_unavailable())
    else {
        return Err(AppError::NotFound);
    };

    if following_not_allowed(pool, config, source, target).await? {
        return Err(AppError::NotPermitted);
    }

    let attributes = follow_options(options, false, false);

    if source.is_following(pool, None, target.id).await? {
        migrate_list_accounts(pool, migration, target.id).await?;
        return Ok(Outcome::Follow(Box::new(
            source
                .follow(pool, redis, target.id, &attributes, root_url)
                .await?,
        )));
    }

    if crate::models::follow_request::FollowRequest::exists_for_pair(pool, source.id, target.id)
        .await?
    {
        migrate_list_accounts(pool, migration, target.id).await?;
        return Ok(Outcome::FollowRequest(Box::new(
            source
                .request_follow(pool, redis, target.id, &attributes, root_url)
                .await?,
        )));
    }

    crate::app::lib::activity_tracker::increment(redis, "activity:interactions").await?;
    crate::app::lib::feature_usage_tracker::increment(
        redis,
        crate::app::lib::feature_usage_tracker::Feature::Follow,
        options.reference.as_deref(),
        chrono::Utc::now(),
    )
    .await?;

    if !source.is_following_anyone(pool).await? {
        crate::models::feed::regeneration_in_progress(redis, source.id).await?;
    }

    let attributes = follow_options(options, options.with_rate_limit, options.bypass_limit);

    if (target.locked && !options.bypass_locked)
        || source.silenced_at.is_some()
        || target.is_activitypub()
    {
        return request_follow(
            pool,
            redis,
            source,
            target,
            &attributes,
            root_url,
            migration,
            ctx,
        )
        .await;
    }

    if target.is_local() {
        return direct_follow(
            pool,
            redis,
            source,
            target,
            &attributes,
            root_url,
            migration,
            ctx,
        )
        .await;
    }

    Ok(Outcome::Nothing)
}

async fn migrate_list_accounts(
    pool: &PgPool,
    migration: Option<&Migration<'_>>,
    target_account_id: i64,
) -> AppResult<()> {
    let Some(original_follow_id) = migration.and_then(|migration| migration.original_follow_id)
    else {
        return Ok(());
    };

    let list_ids: Vec<i64> = sqlx::query_scalar(
        "SELECT list_id FROM list_accounts WHERE follow_id = $1 ORDER BY id ASC",
    )
    .bind(original_follow_id)
    .fetch_all(pool)
    .await?;

    for list_id in list_ids {
        let mut transaction = pool.begin().await?;
        match crate::models::list_account::ListAccount::create_in(
            &mut transaction,
            list_id,
            target_account_id,
        )
        .await
        {
            Ok(_) => transaction.commit().await?,
            Err(AppError::Validation(_)) => {}
            Err(error) => return Err(error),
        }
    }

    Ok(())
}

async fn unfollow_old_target(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    source: &AccountRow,
    migration: &Migration<'_>,
    ctx: &Ctx,
) -> AppResult<()> {
    crate::app::services::unfollow_service::call(
        pool,
        redis,
        source,
        migration.old_target,
        true,
        ctx,
    )
    .await?;
    Ok(())
}

async fn following_not_allowed(
    pool: &PgPool,
    config: &MastodonConfig,
    source: &AccountRow,
    target: &AccountRow,
) -> AppResult<bool> {
    if crate::app::helpers::domain_control_helper::domain_not_allowed_db(
        pool,
        config,
        target.domain.as_deref().unwrap_or_default(),
    )
    .await?
    {
        return Ok(true);
    }

    Ok(target.is_blocking(pool, None, source.id).await?
        || source.is_blocking(pool, None, target.id).await?
        || target.is_moved()
        || (!target.is_local() && target.is_ostatus())
        || match target.domain.as_deref() {
            None => false,
            Some(domain) => source.is_domain_blocking(pool, None, domain).await?,
        })
}

fn follow_options(
    options: &Options,
    rate_limit: bool,
    bypass_follow_limit: bool,
) -> FollowAttributes {
    FollowAttributes {
        show_reblogs: options.reblogs,
        notify: options.notify,
        languages: options.languages.clone(),
        uri: None,
        rate_limit,
        bypass_follow_limit,
    }
}

async fn request_follow(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    source: &AccountRow,
    target: &AccountRow,
    attributes: &FollowAttributes,
    root_url: Option<&str>,
    migration: Option<&Migration<'_>>,
    ctx: &Ctx,
) -> AppResult<Outcome> {
    let request = source
        .request_follow(pool, redis, target.id, attributes, root_url)
        .await?;

    migrate_list_accounts(pool, migration, target.id).await?;

    if target.is_local() {
        workers::perform_async(
            redis,
            workers::local_notification(),
            vec![
                serde_json::json!(target.id),
                serde_json::json!(request.id),
                serde_json::json!("FollowRequest"),
                serde_json::json!("follow_request"),
            ],
        )
        .await?;

        if let Some(migration) = migration {
            unfollow_old_target(pool, redis, source, migration, ctx).await?;
        }
    } else if target.is_activitypub() {
        // `build_json(follow_request)`.
        let payload = crate::app::serializers::ap_hydrate::relation_payload(
            ctx,
            source,
            target,
            request.id,
            request.uri.clone(),
            ap::follow,
        );
        let (worker, last) = match migration {
            Some(migration) => (
                workers::activitypub_migrated_follow_delivery(),
                serde_json::json!(migration.old_target.id),
            ),
            None => (
                workers::activitypub_delivery(),
                serde_json::json!({ "bypass_availability": true }),
            ),
        };
        workers::perform_async(
            redis,
            worker,
            vec![
                serde_json::json!(payload),
                serde_json::json!(source.id),
                serde_json::json!(target.inbox_url),
                last,
            ],
        )
        .await?;
    }

    Ok(Outcome::FollowRequest(Box::new(request)))
}

async fn direct_follow(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    source: &AccountRow,
    target: &AccountRow,
    attributes: &FollowAttributes,
    root_url: Option<&str>,
    migration: Option<&Migration<'_>>,
    ctx: &Ctx,
) -> AppResult<Outcome> {
    let follow = source
        .follow(pool, redis, target.id, attributes, root_url)
        .await?;

    workers::perform_async(
        redis,
        workers::local_notification(),
        vec![
            serde_json::json!(target.id),
            serde_json::json!(follow.id),
            serde_json::json!("Follow"),
            serde_json::json!("follow"),
        ],
    )
    .await?;

    workers::perform_async(
        redis,
        workers::merge(),
        vec![
            serde_json::json!(target.id),
            serde_json::json!(source.id),
            serde_json::json!("home"),
        ],
    )
    .await?;

    let list_ids = crate::models::list::owned_with_list_account(pool, source.id, target.id).await?;
    let args = list_ids
        .into_iter()
        .map(|list_id| {
            vec![
                serde_json::json!(target.id),
                serde_json::json!(list_id),
                serde_json::json!("list"),
            ]
        })
        .collect();
    workers::perform_bulk(redis, workers::merge(), args).await?;

    migrate_list_accounts(pool, migration, target.id).await?;

    if let Some(migration) = migration {
        unfollow_old_target(pool, redis, source, migration, ctx).await?;
    }

    Ok(Outcome::Follow(Box::new(follow)))
}
