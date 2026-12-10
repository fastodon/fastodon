use std::collections::BTreeMap;

use chrono::{DateTime, Duration, Utc};
use redis::aio::ConnectionManager;
use redis::AsyncCommands;
use sqlx::PgPool;

use crate::error::AppResult;
use crate::models::status::{StatusRow, Visibility};

pub const BATCH_SIZE: usize = 50;

pub const PUBLIC_CUTOFF_WEEKS: i64 = 2;

pub fn payload(status_id: i64) -> String {
    crate::vendor::active_support_json::encode(&serde_json::json!({
        "event": "delete",
        "payload": status_id.to_string(),
    }))
}

pub async fn call(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    statuses: &[StatusRow],
    skip_side_effects: bool,
    now: DateTime<Utc>,
) -> AppResult<()> {
    let mut statuses_and_reblogs: Vec<StatusRow> = Vec::new();
    for status in statuses {
        statuses_and_reblogs.push(status.clone());
        statuses_and_reblogs.extend(reblogs_of(pool, status.id).await?);
    }

    for status in statuses {
        if Visibility::from_i32(status.visibility) != Some(Visibility::Direct) {
            continue;
        }
        let author = crate::models::account::find(pool, status.account_id).await?;
        crate::models::status::unlink_from_conversations(
            pool,
            redis,
            status.id,
            status.account_id,
            Visibility::from_i32(status.visibility),
            author.is_local(),
        )
        .await?;
    }

    let deleted_ids = statuses_and_reblogs
        .iter()
        .map(|status| status.id)
        .collect::<Vec<_>>();
    for ids in deleted_ids.chunks(BATCH_SIZE) {
        sqlx::query("DELETE FROM statuses WHERE id = ANY($1)")
            .bind(ids)
            .execute(pool)
            .await?;
    }
    sqlx::query("DELETE FROM preview_cards_statuses WHERE status_id = ANY($1)")
        .bind(&deleted_ids)
        .execute(pool)
        .await?;

    for index in [
        crate::app::chewy::Index::Statuses,
        crate::app::chewy::Index::PublicStatuses,
    ] {
        crate::support::chewy::strategy::mastodon::update(
            redis,
            crate::config::chewy::enabled_from_process(),
            index,
            &deleted_ids,
        )
        .await?;
    }

    if skip_side_effects {
        return Ok(());
    }

    let mut by_account: BTreeMap<i64, Vec<&StatusRow>> = BTreeMap::new();
    for status in &statuses_and_reblogs {
        by_account
            .entry(status.account_id)
            .or_default()
            .push(status);
    }

    let signed_in_since =
        (now - Duration::days(crate::models::user::active_duration_days())).naive_utc();

    let account_ids: Vec<i64> = by_account.keys().copied().collect();
    let accounts = crate::models::account::find_in_order(pool, &account_ids).await?;
    for (account_statuses, account) in by_account.into_values().zip(accounts) {
        let Some(account) = account else {
            continue;
        };

        for follower_id in account
            .followers_for_local_distribution(pool, signed_in_since)
            .await?
        {
            for status in &account_statuses {
                crate::app::lib::feed_manager::unpush_from_feed(
                    redis,
                    "home",
                    follower_id,
                    status.id,
                    status.reblog_of_id,
                    None,
                    false,
                )
                .await?;
            }
        }

        for list_id in account
            .lists_for_local_distribution(pool, signed_in_since)
            .await?
        {
            for status in &account_statuses {
                crate::app::lib::feed_manager::unpush_from_feed(
                    redis,
                    "list",
                    list_id,
                    status.id,
                    status.reblog_of_id,
                    None,
                    false,
                )
                .await?;
            }
        }
    }

    let cutoff = crate::support::mastodon::snowflake::id_at_seconds(
        (now - Duration::weeks(PUBLIC_CUTOFF_WEEKS)).timestamp(),
    );
    for status in statuses {
        unpush_from_public_timelines(pool, redis, status, cutoff).await?;
    }

    Ok(())
}

async fn reblogs_of(pool: &PgPool, status_id: i64) -> AppResult<Vec<StatusRow>> {
    Ok(sqlx::query_as::<_, StatusRow>(sqlx::AssertSqlSafe(format!(
        "SELECT {} FROM statuses WHERE deleted_at IS NULL AND reblog_of_id = $1 ORDER BY id",
        crate::models::status::COLUMNS
    )))
    .bind(status_id)
    .fetch_all(pool)
    .await?)
}

async fn unpush_from_public_timelines(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    status: &StatusRow,
    cutoff: i64,
) -> AppResult<()> {
    if Visibility::from_i32(status.visibility) != Some(Visibility::Public) || status.id <= cutoff {
        return Ok(());
    }

    let body = payload(status.id);
    let local = status.is_local();

    let _: usize = redis.publish("timeline:public", &body).await?;
    let _: usize = redis
        .publish(
            if local {
                "timeline:public:local"
            } else {
                "timeline:public:remote"
            },
            &body,
        )
        .await?;

    let has_media: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM media_attachments WHERE status_id = $1)")
            .bind(status.id)
            .fetch_one(pool)
            .await?;
    if has_media {
        let _: usize = redis.publish("timeline:public:media", &body).await?;
        let _: usize = redis
            .publish(
                if local {
                    "timeline:public:local:media"
                } else {
                    "timeline:public:remote:media"
                },
                &body,
            )
            .await?;
    }

    let names = sqlx::query_scalar::<_, String>(
        "SELECT tags.name FROM tags \
         INNER JOIN statuses_tags ON statuses_tags.tag_id = tags.id \
         WHERE statuses_tags.status_id = $1 ORDER BY tags.id",
    )
    .bind(status.id)
    .fetch_all(pool)
    .await?;

    for name in names {
        let downcased = crate::vendor::ruby_string::downcase(&name);
        let _: usize = redis
            .publish(format!("timeline:hashtag:{downcased}"), &body)
            .await?;
        if local {
            let _: usize = redis
                .publish(format!("timeline:hashtag:{downcased}:local"), &body)
                .await?;
        }
    }

    Ok(())
}
