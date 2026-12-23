use redis::aio::ConnectionManager;
use redis::AsyncCommands;
use sqlx::PgPool;

use crate::app::services::revoke_quote_service::Revocation;
use crate::app::workers;
use crate::error::AppResult;
use crate::models::concerns::attachmentable::Storage;
use crate::models::status::StatusRow;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Options {
    pub redraft: bool,
    pub immediate: bool,
    pub preserve: bool,
    pub original_removed: bool,
    pub skip_streaming: bool,
}

pub struct Context<'a> {
    pub pool: &'a PgPool,
    pub redis: &'a mut ConnectionManager,
    pub s3_permissions: &'a str,
    pub cache_buster_enabled: bool,
    pub now: chrono::DateTime<chrono::Utc>,
}

fn signed_in_since(now: chrono::DateTime<chrono::Utc>) -> chrono::NaiveDateTime {
    (now - chrono::Duration::days(crate::models::user::active_duration_days())).naive_utc()
}

pub fn payload(status_id: i64) -> String {
    crate::vendor::active_support_json::encode(&serde_json::json!({
        "event": "delete",
        "payload": status_id.to_string(),
    }))
}

pub fn permanently(options: &Options, reported: bool) -> bool {
    options.immediate || !(options.preserve || reported)
}

pub async fn call(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    status: &mut StatusRow,
    options: &Options,
    remote_payload: impl Fn(&StatusRow) -> Option<String>,
    revocation: Option<Revocation>,
) -> AppResult<()> {
    let mut worker_redis = context.redis.clone();
    let mut worker = Context {
        pool: context.pool,
        redis: &mut worker_redis,
        s3_permissions: context.s3_permissions,
        cache_buster_enabled: context.cache_buster_enabled,
        now: context.now,
    };
    let lock = crate::models::concerns::lockable::with_redis_lock(
        context.redis,
        &format!("distribute:{}", status.id),
        crate::models::concerns::lockable::DEFAULT_AUTORELEASE,
        true,
        crate::vendor::secure_random::uuid(),
        || {
            remove(
                &mut worker,
                storage,
                status,
                options,
                remote_payload,
                revocation,
            )
        },
    )
    .await
    .map_err(|error| match error {
        crate::models::concerns::lockable::Error::Redis(error) => {
            crate::error::AppError::Redis(error)
        }
        other => crate::error::AppError::Internal(other.to_string()),
    })?;

    lock.transpose().map(|_| ())
}

async fn remove(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    status: &mut StatusRow,
    options: &Options,
    remote_payload: impl Fn(&StatusRow) -> Option<String>,
    revocation: Option<Revocation>,
) -> AppResult<()> {
    let pool = context.pool;
    let now = context.now;
    let body = payload(status.id);
    let author = crate::models::account::find(pool, status.account_id).await?;

    status.discard_with_reblogs(pool).await?;
    crate::models::concerns::status::search_concern::queue_indexes(
        context.redis,
        status.proper_id(),
    )
    .await?;

    if let Some(pin) = pin_for(pool, status.id).await? {
        pin.destroy(pool, context.redis).await?;
    }

    if author.is_local() {
        unpush_home(context.redis, author.id, status).await?;
    }
    for follower_id in author
        .followers_for_local_distribution(pool, signed_in_since(now))
        .await?
    {
        unpush_home(context.redis, follower_id, status).await?;
    }
    for list_id in author
        .lists_for_local_distribution(pool, signed_in_since(now))
        .await?
    {
        crate::app::lib::feed_manager::unpush_from_feed(
            context.redis,
            "list",
            list_id,
            status.id,
            status.reblog_of_id,
            None,
            false,
        )
        .await?;
    }

    if author.is_local() && !options.original_removed {
        if let Some(activity) = remote_payload(status) {
            let inboxes =
                crate::app::lib::status_reach_finder::find_inboxes(pool, status.id, true).await?;
            let args: Vec<Vec<serde_json::Value>> = inboxes
                .into_iter()
                .map(|inbox_url| {
                    vec![
                        serde_json::json!(activity),
                        serde_json::json!(author.id),
                        serde_json::json!(inbox_url),
                    ]
                })
                .collect();
            for chunk in args.chunks(1_000) {
                workers::perform_bulk_unlimited(
                    context.redis,
                    workers::activitypub_delivery(),
                    chunk,
                )
                .await?;
            }
        }
    }

    if status.reblog_of_id.is_none() {
        if !options.skip_streaming {
            for account_id in active_mention_account_ids(pool, status.id).await? {
                let _: usize = context
                    .redis
                    .publish(format!("timeline:{account_id}"), &body)
                    .await?;
            }
        }

        remove_reblogs(context, storage, status, options).await?;
        remove_from_hashtags(pool, context.redis, status, &author, &body, options).await?;

        if status.is_distributable() && !options.skip_streaming {
            let _: usize = context.redis.publish("timeline:public", &body).await?;
            let scope = if status.is_local() {
                "timeline:public:local"
            } else {
                "timeline:public:remote"
            };
            let _: usize = context.redis.publish(scope, &body).await?;
        }

        let attachments =
            crate::models::media_attachment::MediaAttachmentRow::for_status(pool, status.id)
                .await?;

        if !attachments.is_empty() && status.is_distributable() && !options.skip_streaming {
            let _: usize = context
                .redis
                .publish("timeline:public:media", &body)
                .await?;
            let scope = if status.is_local() {
                "timeline:public:local:media"
            } else {
                "timeline:public:remote:media"
            };
            let _: usize = context.redis.publish(scope, &body).await?;
        }

        if !options.redraft {
            if permanently(options, reported(pool, status.id).await?) {
                for attachment in &attachments {
                    attachment
                        .destroy(pool, context.redis, storage, context.cache_buster_enabled)
                        .await?;
                }
            } else {
                crate::app::services::update_media_attachments_permissions_service::call(
                    context.redis,
                    storage,
                    &attachments,
                    crate::app::services::update_media_attachments_permissions_service::Direction::Private,
                    context.s3_permissions,
                    context.cache_buster_enabled,
                )
                .await?;
            }
        }
    }

    if let Some(revocation) = revocation {
        revocation.apply(pool, context.redis).await?;
    }

    if permanently(options, reported(pool, status.id).await?) {
        status.destroy(pool, context.redis).await?;
    }

    Ok(())
}

async fn unpush_home(
    redis: &mut ConnectionManager,
    account_id: i64,
    status: &StatusRow,
) -> AppResult<()> {
    crate::app::lib::feed_manager::unpush_from_feed(
        redis,
        "home",
        account_id,
        status.id,
        status.reblog_of_id,
        None,
        false,
    )
    .await?;
    Ok(())
}

async fn pin_for(
    pool: &PgPool,
    status_id: i64,
) -> AppResult<Option<crate::models::status_pin::StatusPin>> {
    Ok(
        sqlx::query_as::<_, crate::models::status_pin::StatusPin>(sqlx::AssertSqlSafe(format!(
            "SELECT {} FROM status_pins WHERE status_id = $1 LIMIT 1",
            crate::models::status_pin::COLUMNS
        )))
        .bind(status_id)
        .fetch_optional(pool)
        .await?,
    )
}

async fn active_mention_account_ids(pool: &PgPool, status_id: i64) -> AppResult<Vec<i64>> {
    Ok(sqlx::query_scalar::<_, i64>(
        "SELECT account_id FROM mentions WHERE status_id = $1 AND silent = FALSE ORDER BY id",
    )
    .bind(status_id)
    .fetch_all(pool)
    .await?)
}

async fn reported(pool: &PgPool, status_id: i64) -> AppResult<bool> {
    Ok(sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT 1 FROM reports WHERE $1 = ANY(status_ids) AND action_taken_at IS NULL)",
    )
    .bind(status_id)
    .fetch_one(pool)
    .await?)
}

async fn remove_reblogs(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    status: &StatusRow,
    options: &Options,
) -> AppResult<()> {
    let reblogs = sqlx::query_as::<_, StatusRow>(sqlx::AssertSqlSafe(format!(
        "SELECT {} FROM statuses \
         WHERE reblog_of_id = $1 AND (deleted_at IS NULL OR deleted_at = $2) ORDER BY id",
        crate::models::status::COLUMNS
    )))
    .bind(status.id)
    .bind(status.deleted_at)
    .fetch_all(context.pool)
    .await?;

    for mut reblog in reblogs {
        Box::pin(call(
            context,
            storage,
            &mut reblog,
            &Options {
                original_removed: true,
                skip_streaming: options.skip_streaming,
                ..Options::default()
            },
            |_| None,
            None,
        ))
        .await?;
    }

    Ok(())
}

async fn remove_from_hashtags(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    status: &StatusRow,
    author: &crate::models::account::AccountRow,
    body: &str,
    options: &Options,
) -> AppResult<()> {
    let tags = sqlx::query_as::<_, (i64, String)>(
        "SELECT tags.id, tags.name FROM tags \
         INNER JOIN statuses_tags ON statuses_tags.tag_id = tags.id \
         WHERE statuses_tags.status_id = $1 ORDER BY tags.id",
    )
    .bind(status.id)
    .fetch_all(pool)
    .await?;

    for (tag_id, _) in &tags {
        if let Some(featured) =
            crate::models::featured_tag::FeaturedTag::find_by_pair(pool, author.id, *tag_id).await?
        {
            featured
                .decrement(pool, status.id, status.created_at)
                .await?;
        }
    }

    if !status.is_distributable() || options.skip_streaming {
        return Ok(());
    }

    for (_, name) in &tags {
        let downcased = crate::vendor::ruby_string::downcase(name);
        let _: usize = redis
            .publish(format!("timeline:hashtag:{downcased}"), body)
            .await?;
        if status.is_local() {
            let _: usize = redis
                .publish(format!("timeline:hashtag:{downcased}:local"), body)
                .await?;
        }
    }

    Ok(())
}
