use redis::aio::ConnectionManager;
use redis::AsyncCommands;
use serde_json::{json, Value};
use sqlx::PgPool;

use crate::app::lib::inline_renderer::{self, Renderer};
use crate::app::workers;
use crate::error::{AppError, AppResult};
use crate::models::account::{self, AccountRow};
use crate::models::status::{StatusRow, Visibility};

pub const CACHE_KEY_PREFIX: &str = "fan-out/";

#[derive(Debug, Clone, Default)]
pub struct Options {
    pub update: bool,
    pub silenced_account_ids: Option<Vec<i64>>,
    pub skip_notifications: bool,
}

pub fn cache_key(status_id: i64) -> String {
    format!("{CACHE_KEY_PREFIX}{status_id}")
}

pub fn anonymous_payload(rendered: &Value, update: bool) -> String {
    let node = crate::vendor::ruby_json::node_from_value(&json!({
        "event": if update { "status.update" } else { "update" },
        "payload": rendered,
    }));
    crate::vendor::ruby_json::generate(&node).unwrap_or_default()
}

pub fn hashtag_channels(name: &str, local: bool) -> Vec<String> {
    let downcased = crate::vendor::ruby_string::downcase(name);
    let mut channels = vec![format!("timeline:hashtag:{downcased}")];
    if local {
        channels.push(format!("timeline:hashtag:{downcased}:local"));
    }
    channels
}

pub fn public_channels(local: bool, with_media: bool) -> Vec<String> {
    let mut channels = vec![
        "timeline:public".to_owned(),
        if local {
            "timeline:public:local".to_owned()
        } else {
            "timeline:public:remote".to_owned()
        },
    ];
    if with_media {
        channels.push("timeline:public:media".to_owned());
        channels.push(if local {
            "timeline:public:local:media".to_owned()
        } else {
            "timeline:public:remote:media".to_owned()
        });
    }
    channels
}

pub fn is_broadcastable(status: &StatusRow, account: &AccountRow) -> bool {
    Visibility::from_i32(status.visibility) == Some(Visibility::Public)
        && status.reblog_of_id.is_none()
        && account.silenced_at.is_none()
}

async fn is_subscribed(redis: &mut ConnectionManager, account_id: i64) -> AppResult<bool> {
    let timeline: bool = redis
        .exists(format!("subscribed:timeline:{account_id}"))
        .await?;
    if timeline {
        return Ok(true);
    }
    Ok(redis
        .exists(format!("subscribed:timeline:{account_id}:notifications"))
        .await?)
}

pub async fn call(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    status: &StatusRow,
    options: &Options,
    now: chrono::DateTime<chrono::Utc>,
) -> AppResult<()> {
    let account = account::find(pool, status.account_id).await?;
    let proper_account_id = proper_account_id(pool, status).await?;
    let proper_account = account::find(pool, proper_account_id).await?;
    if proper_account.suspended_at.is_some() {
        return Ok(());
    }

    let Some(visibility) = Visibility::from_i32(status.visibility) else {
        return Err(AppError::Internal(
            "Mastodon::RaceConditionError".to_owned(),
        ));
    };

    let rendered = inline_renderer::render_status_at(pool, redis, renderer, status.id, now).await?;
    crate::config::cache::write(redis, &cache_key(status.id), &rendered).await?;

    fan_out_to_local_recipients(
        pool, redis, renderer, status, &account, visibility, options, now,
    )
    .await?;

    if is_broadcastable(status, &account) {
        let payload = anonymous_payload(&rendered, options.update);
        fan_out_to_public_recipients(pool, redis, status, options).await?;
        fan_out_to_public_streams(pool, redis, status, &account, &payload).await?;
    }

    Ok(())
}

async fn proper_account_id(pool: &PgPool, status: &StatusRow) -> AppResult<i64> {
    match status.reblog_of_id {
        Some(reblog_of_id) => Ok(sqlx::query_scalar::<_, i64>(
            "SELECT account_id FROM statuses WHERE id = $1",
        )
        .bind(reblog_of_id)
        .fetch_optional(pool)
        .await?
        .unwrap_or(status.account_id)),
        None => Ok(status.account_id),
    }
}

/// `FanOutOnWriteService#deliver_to_self!`: `FeedManager#push_to_home` for the author, inline
/// rather than through `FeedInsertWorker`, so it skips the feed filters.
async fn deliver_to_self(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    status: &StatusRow,
    account: &AccountRow,
    options: &Options,
) -> AppResult<()> {
    let Some(feed_status) = crate::app::lib::feed_manager::load_statuses(pool, &[status.id])
        .await?
        .into_iter()
        .next()
    else {
        return Ok(());
    };
    let aggregate = crate::models::user::aggregates_reblogs_for_account(pool, account.id).await?;
    crate::app::lib::feed_manager::push_to_feed(
        pool,
        redis,
        renderer,
        crate::app::lib::feed_manager::Feed {
            owner_account_id: account.id,
            list: None,
        },
        &feed_status,
        aggregate,
        options.update,
    )
    .await?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn fan_out_to_local_recipients(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    status: &StatusRow,
    account: &AccountRow,
    visibility: Visibility,
    options: &Options,
    now: chrono::DateTime<chrono::Utc>,
) -> AppResult<()> {
    if account.is_local() {
        deliver_to_self(pool, redis, renderer, status, account, options).await?;
    }

    if !options.skip_notifications {
        notify_quoted_account(pool, redis, status).await?;
        notify_mentioned_accounts(pool, redis, status, options).await?;
        if options.update {
            notify_about_update(pool, redis, status).await?;
        }
    }

    match visibility {
        Visibility::Public | Visibility::Unlisted | Visibility::Private => {
            deliver_to_all_followers(pool, redis, status, account, options, now).await?;
            deliver_to_lists(pool, redis, status, account, options, now).await?;
        }
        Visibility::Limited => {
            deliver_to_mentioned_followers(pool, redis, status, account, options, now).await?;
        }
        Visibility::Direct => {
            deliver_to_mentioned_followers(pool, redis, status, account, options, now).await?;
            if !options.update {
                crate::models::account_conversation::AccountConversation::add_status(
                    pool, redis, account.id, status.id,
                )
                .await?;
            }
        }
    }

    Ok(())
}

async fn notify_quoted_account(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    status: &StatusRow,
) -> AppResult<()> {
    let Some(quote) = crate::models::quote::Quote::find_by_status(pool, status.id).await? else {
        return Ok(());
    };
    let Some(quoted_account_id) = quote.quoted_account_id else {
        return Ok(());
    };
    if !quote.is_accepted() {
        return Ok(());
    }
    if !account::find(pool, quoted_account_id).await?.is_local() {
        return Ok(());
    }

    workers::perform_async(
        redis,
        workers::local_notification(),
        vec![
            json!(quoted_account_id),
            json!(quote.id),
            json!("Quote"),
            json!("quote"),
        ],
    )
    .await?;
    Ok(())
}

async fn notify_mentioned_accounts(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    status: &StatusRow,
    options: &Options,
) -> AppResult<()> {
    let mentions: Vec<(i64, i64)> = sqlx::query_as(
        "SELECT mentions.id, mentions.account_id FROM mentions \
         JOIN accounts ON accounts.id = mentions.account_id \
         WHERE mentions.status_id = $1 AND NOT mentions.silent AND accounts.domain IS NULL",
    )
    .bind(status.id)
    .fetch_all(pool)
    .await?;

    let silenced = options.silenced_account_ids.as_deref().unwrap_or(&[]);

    for (mention_id, account_id) in &mentions {
        let mut args = vec![
            json!(account_id),
            json!(mention_id),
            json!("Mention"),
            json!("mention"),
        ];
        if options.silenced_account_ids.is_some() && silenced.contains(account_id) {
            args.push(json!({ "silenced": true }));
        }
        workers::perform_async(redis, workers::local_notification(), args).await?;
    }

    if !options.update {
        return Ok(());
    }

    for (_, account_id) in &mentions {
        if !is_subscribed(redis, *account_id).await? {
            continue;
        }
        workers::perform_async(
            redis,
            workers::push_update(),
            vec![
                json!(account_id),
                json!(status.id),
                json!(format!("timeline:{account_id}:notifications")),
                json!({ "update": true }),
            ],
        )
        .await?;
    }

    Ok(())
}

async fn notify_about_update(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    status: &StatusRow,
) -> AppResult<()> {
    let rebloggers: Vec<i64> = sqlx::query_scalar(
        "SELECT accounts.id FROM statuses \
         JOIN accounts ON accounts.id = statuses.account_id \
         WHERE statuses.deleted_at IS NULL AND statuses.reblog_of_id = $1 \
           AND accounts.domain IS NULL",
    )
    .bind(status.id)
    .fetch_all(pool)
    .await?;

    for account_id in rebloggers {
        workers::perform_async(
            redis,
            workers::local_notification(),
            vec![
                json!(account_id),
                json!(status.id),
                json!("Status"),
                json!("update"),
            ],
        )
        .await?;
    }

    let quotes: Vec<(i64, i64)> = sqlx::query_as(
        "SELECT account_id, status_id FROM quotes WHERE quoted_status_id = $1 AND state = 1",
    )
    .bind(status.id)
    .fetch_all(pool)
    .await?;

    for (account_id, status_id) in quotes {
        workers::perform_async(
            redis,
            workers::local_notification(),
            vec![
                json!(account_id),
                json!(status_id),
                json!("Status"),
                json!("quoted_update"),
            ],
        )
        .await?;
    }

    Ok(())
}

async fn deliver_to_all_followers(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    status: &StatusRow,
    account: &AccountRow,
    options: &Options,
    now: chrono::DateTime<chrono::Utc>,
) -> AppResult<()> {
    let followers = account
        .followers_for_local_distribution(pool, signed_in_since(now))
        .await?;
    feed_insert_in_batches(redis, status, &followers, "home", options).await
}

async fn feed_insert_in_batches(
    redis: &mut ConnectionManager,
    status: &StatusRow,
    target_ids: &[i64],
    feed: &str,
    options: &Options,
) -> AppResult<()> {
    for batch in target_ids.chunks(1_000) {
        workers::perform_bulk(
            redis,
            workers::feed_insert(),
            batch
                .iter()
                .map(|target_id| {
                    vec![
                        json!(status.id),
                        json!(target_id),
                        json!(feed),
                        json!({ "update": options.update }),
                    ]
                })
                .collect(),
        )
        .await?;
    }
    Ok(())
}

async fn deliver_to_lists(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    status: &StatusRow,
    account: &AccountRow,
    options: &Options,
    now: chrono::DateTime<chrono::Utc>,
) -> AppResult<()> {
    let lists = account
        .lists_for_local_distribution(pool, signed_in_since(now))
        .await?;
    feed_insert_in_batches(redis, status, &lists, "list", options).await
}

async fn deliver_to_mentioned_followers(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    status: &StatusRow,
    account: &AccountRow,
    options: &Options,
    now: chrono::DateTime<chrono::Utc>,
) -> AppResult<()> {
    let followers = account
        .followers_for_local_distribution(pool, signed_in_since(now))
        .await?;

    let mentioned: Vec<i64> =
        sqlx::query_scalar("SELECT account_id FROM mentions WHERE status_id = $1")
            .bind(status.id)
            .fetch_all(pool)
            .await?;

    for account_id in mentioned {
        if !followers.contains(&account_id) {
            continue;
        }
        workers::perform_async(
            redis,
            workers::feed_insert(),
            vec![
                json!(status.id),
                json!(account_id),
                json!("home"),
                json!({ "update": options.update }),
            ],
        )
        .await?;
    }
    Ok(())
}

async fn fan_out_to_public_recipients(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    status: &StatusRow,
    options: &Options,
) -> AppResult<()> {
    for tag_id in status_tag_ids(pool, status.id).await? {
        let followers = crate::models::tag_follow::for_local_distribution(pool, tag_id).await?;
        feed_insert_in_batches(redis, status, &followers, "tags", options).await?;
    }
    Ok(())
}

async fn fan_out_to_public_streams(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    status: &StatusRow,
    account: &AccountRow,
    payload: &str,
) -> AppResult<()> {
    let local = account.is_local();

    for name in status_tag_names(pool, status.id).await? {
        for channel in hashtag_channels(&name, local) {
            let _: usize = redis.publish(channel, payload).await?;
        }
    }

    if status.reply && status.in_reply_to_account_id != Some(account.id) {
        return Ok(());
    }

    let with_media: bool =
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM media_attachments WHERE status_id = $1")
            .bind(status.id)
            .fetch_one(pool)
            .await?
            > 0;

    for channel in public_channels(local, with_media) {
        let _: usize = redis.publish(channel, payload).await?;
    }

    Ok(())
}

fn signed_in_since(now: chrono::DateTime<chrono::Utc>) -> chrono::NaiveDateTime {
    (now - chrono::Duration::days(crate::models::user::active_duration_days())).naive_utc()
}

async fn status_tag_ids(pool: &PgPool, status_id: i64) -> AppResult<Vec<i64>> {
    Ok(
        sqlx::query_scalar("SELECT tag_id FROM statuses_tags WHERE status_id = $1")
            .bind(status_id)
            .fetch_all(pool)
            .await?,
    )
}

async fn status_tag_names(pool: &PgPool, status_id: i64) -> AppResult<Vec<String>> {
    Ok(sqlx::query_scalar(
        "SELECT tags.name FROM statuses_tags \
         JOIN tags ON tags.id = statuses_tags.tag_id WHERE statuses_tags.status_id = $1",
    )
    .bind(status_id)
    .fetch_all(pool)
    .await?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cache_key_and_envelope_are_the_ones_upstream_writes() {
        assert_eq!(cache_key(7), "fan-out/7");
        assert_eq!(
            anonymous_payload(&json!({ "id": "7" }), false),
            r#"{"event":"update","payload":{"id":"7"}}"#
        );
        assert_eq!(
            anonymous_payload(&json!({ "id": "7" }), true),
            r#"{"event":"status.update","payload":{"id":"7"}}"#
        );
    }

    #[test]
    fn the_hashtag_channels_are_downcased_and_local_only_for_local_statuses() {
        assert_eq!(
            hashtag_channels("CatsOfMastodon", true),
            vec![
                "timeline:hashtag:catsofmastodon",
                "timeline:hashtag:catsofmastodon:local"
            ]
        );
        assert_eq!(
            hashtag_channels("CatsOfMastodon", false),
            vec!["timeline:hashtag:catsofmastodon"]
        );
    }

    #[test]
    fn the_public_channels_split_by_locality_and_media() {
        assert_eq!(
            public_channels(true, false),
            vec!["timeline:public", "timeline:public:local"]
        );
        assert_eq!(
            public_channels(false, false),
            vec!["timeline:public", "timeline:public:remote"]
        );
        assert_eq!(
            public_channels(true, true),
            vec![
                "timeline:public",
                "timeline:public:local",
                "timeline:public:media",
                "timeline:public:local:media"
            ]
        );
        assert_eq!(
            public_channels(false, true),
            vec![
                "timeline:public",
                "timeline:public:remote",
                "timeline:public:media",
                "timeline:public:remote:media"
            ]
        );
    }
}
