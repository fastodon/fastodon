use crate::vendor::ruby_string::is_blank;
use std::path::Path;

use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::mailers::application_mailer::Translations;
use crate::app::services::{block_service, mute_service};
use crate::app::workers;
use crate::error::{AppError, AppResult};
use crate::models::account::{self, AccountRow, CounterKey};
use crate::models::account_note::AccountNote;
use crate::models::follow_request::FollowRequest;
use crate::vendor::i18n::interpolate;

const BATCH_SIZE: i64 = 1_000;

pub struct Context<'a> {
    pub pool: &'a PgPool,
    pub redis: &'a mut ConnectionManager,
    pub rails_root: &'a Path,
    pub default_locale: &'a str,
    pub root_url: Option<&'a str>,
    pub renderer: &'a crate::app::lib::inline_renderer::Renderer,
    pub payload_context: &'a crate::app::serializers::ap_hydrate::PayloadContext<'a>,
}

pub async fn perform(
    context: &mut Context<'_>,
    source_account_id: i64,
    target_account_id: i64,
) -> AppResult<()> {
    let source = match account::find(context.pool, source_account_id).await {
        Ok(account) => account,
        Err(AppError::NotFound) => return Ok(()),
        Err(error) => return Err(error),
    };
    let target = match account::find(context.pool, target_account_id).await {
        Ok(account) => account,
        Err(AppError::NotFound) => return Ok(()),
        Err(error) => return Err(error),
    };

    if target.is_local() && source.is_local() {
        let moved = rewrite_follows(context, &source, &target).await?;
        account::update_count(
            context.pool,
            context.redis,
            source.id,
            CounterKey::FollowersCount,
            -moved,
            None,
        )
        .await?;
        account::update_count(
            context.pool,
            context.redis,
            target.id,
            CounterKey::FollowersCount,
            moved,
            None,
        )
        .await?;
    } else {
        queue_follow_unfollows(context, &source, &target).await?;
    }

    let mut deferred: Option<AppError> = None;

    if let Err(error) = copy_account_notes(context, &source, &target).await {
        deferred = Some(error);
    }
    if let Err(error) = carry_blocks_over(context, &source, &target).await {
        deferred = Some(error);
    }
    if let Err(error) = carry_mutes_over(context, &source, &target).await {
        deferred = Some(error);
    }

    match deferred {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

async fn rewrite_follows(
    context: &mut Context<'_>,
    source: &AccountRow,
    target: &AccountRow,
) -> AppResult<i64> {
    let request_ids: Vec<i64> = sqlx::query_scalar(
        "SELECT follow_requests.id FROM follow_requests \
         JOIN follows ON follows.account_id = follow_requests.account_id \
         WHERE follows.target_account_id = $1 AND follow_requests.target_account_id = $2 \
         ORDER BY follow_requests.id ASC",
    )
    .bind(source.id)
    .bind(target.id)
    .fetch_all(context.pool)
    .await?;

    for request_id in request_ids {
        let Some(request) = FollowRequest::find(context.pool, request_id).await? else {
            continue;
        };
        move_list_memberships(context, &[request.id], target.id, true).await?;
        request
            .authorize(
                context.pool,
                context.redis,
                target.is_local(),
                context.root_url,
            )
            .await?;
    }

    let shared: Vec<i64> = sqlx::query_scalar(
        "SELECT source_follows.id FROM follows source_follows \
         JOIN accounts ON accounts.id = source_follows.account_id \
         WHERE source_follows.target_account_id = $1 AND accounts.domain IS NULL \
           AND EXISTS ( \
             SELECT 1 FROM follows target_follows \
             WHERE target_follows.account_id = source_follows.account_id \
               AND target_follows.target_account_id = $2) \
         ORDER BY source_follows.id ASC",
    )
    .bind(source.id)
    .bind(target.id)
    .fetch_all(context.pool)
    .await?;
    move_list_memberships(context, &shared, target.id, false).await?;

    let mut moved = 0_i64;
    loop {
        let batch: Vec<(i64, i64)> = sqlx::query_as(
            "SELECT source_follows.id, source_follows.account_id FROM follows source_follows \
             JOIN accounts ON accounts.id = source_follows.account_id \
             WHERE source_follows.target_account_id = $1 AND accounts.domain IS NULL \
               AND source_follows.account_id <> $2 \
               AND NOT EXISTS ( \
                 SELECT 1 FROM follows target_follows \
                 WHERE target_follows.account_id = source_follows.account_id \
                   AND target_follows.target_account_id = $2) \
             ORDER BY source_follows.id ASC LIMIT $3",
        )
        .bind(source.id)
        .bind(target.id)
        .bind(BATCH_SIZE)
        .fetch_all(context.pool)
        .await?;

        if batch.is_empty() {
            return Ok(moved);
        }

        let follow_ids: Vec<i64> = batch.iter().map(|(id, _)| *id).collect();

        sqlx::query("UPDATE list_accounts SET account_id = $2 WHERE follow_id = ANY($1)")
            .bind(&follow_ids)
            .bind(target.id)
            .execute(context.pool)
            .await?;

        let updated = sqlx::query("UPDATE follows SET target_account_id = $2 WHERE id = ANY($1)")
            .bind(&follow_ids)
            .bind(target.id)
            .execute(context.pool)
            .await?
            .rows_affected() as i64;
        moved += updated;

        for (_, follower_id) in &batch {
            for (a, b) in [
                (*follower_id, source.id),
                (source.id, *follower_id),
                (*follower_id, target.id),
                (target.id, *follower_id),
            ] {
                crate::config::cache::delete(
                    context.redis,
                    &crate::models::concerns::relationship_cacheable::relationship_cache_key(a, b),
                )
                .await?;
            }
        }
    }
}

async fn move_list_memberships(
    context: &mut Context<'_>,
    ids: &[i64],
    target_account_id: i64,
    by_follow_request: bool,
) -> AppResult<()> {
    if ids.is_empty() {
        return Ok(());
    }

    let column = if by_follow_request {
        "follow_request_id"
    } else {
        "follow_id"
    };
    let list_ids: Vec<i64> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT DISTINCT list_id FROM list_accounts WHERE {column} = ANY($1) ORDER BY list_id"
    )))
    .bind(ids)
    .fetch_all(context.pool)
    .await?;

    for list_id in list_ids {
        let _ = crate::models::list_account::ListAccount::create(
            context.pool,
            list_id,
            target_account_id,
        )
        .await;
    }

    Ok(())
}

async fn queue_follow_unfollows(
    context: &mut Context<'_>,
    source: &AccountRow,
    target: &AccountRow,
) -> AppResult<()> {
    let bypass_locked = target.is_local();
    let mut after_id = 0_i64;

    loop {
        let follower_ids: Vec<i64> = sqlx::query_scalar(
            "SELECT accounts.id FROM accounts \
             JOIN follows ON follows.account_id = accounts.id \
             WHERE follows.target_account_id = $1 AND accounts.domain IS NULL \
               AND accounts.id > $2 \
             ORDER BY accounts.id ASC LIMIT $3",
        )
        .bind(source.id)
        .bind(after_id)
        .bind(BATCH_SIZE)
        .fetch_all(context.pool)
        .await?;

        if follower_ids.is_empty() {
            return Ok(());
        }
        after_id = follower_ids[follower_ids.len() - 1];

        let args: Vec<Vec<serde_json::Value>> = follower_ids
            .iter()
            .map(|follower_id| {
                vec![
                    serde_json::Value::from(*follower_id),
                    serde_json::Value::from(source.id),
                    serde_json::Value::from(target.id),
                    serde_json::Value::from(bypass_locked),
                ]
            })
            .collect();
        workers::perform_bulk(context.redis, workers::unfollow_follow(), args).await?;
    }
}

async fn copy_account_notes(
    context: &mut Context<'_>,
    source: &AccountRow,
    target: &AccountRow,
) -> AppResult<()> {
    let notes: Vec<(i64, String)> = sqlx::query_as(
        "SELECT account_id, comment FROM account_notes WHERE target_account_id = $1 \
         ORDER BY id ASC",
    )
    .bind(source.id)
    .fetch_all(context.pool)
    .await?;

    for (author_id, comment) in notes {
        let locale = locale_for(context.pool, author_id, context.default_locale).await?;
        let translations = Translations::load_detached(context.rails_root, &locale).await?;
        let text = interpolate(
            &translations.text(&["move_handler", "copy_account_note_text"]),
            &[("acct", &source.acct())],
        );

        let existing = AccountNote::find_by_pair(context.pool, author_id, target.id).await?;
        match existing {
            None => {
                let combined = format!("{text}\n{comment}");
                match AccountNote::upsert(
                    context.pool,
                    context.redis,
                    author_id,
                    target.id,
                    &combined,
                )
                .await
                {
                    Ok(_) => {}
                    Err(AppError::Validation(_)) => {
                        match AccountNote::upsert(
                            context.pool,
                            context.redis,
                            author_id,
                            target.id,
                            &comment,
                        )
                        .await
                        {
                            Ok(_) | Err(AppError::Validation(_)) => {}
                            Err(error) => return Err(error),
                        }
                    }
                    Err(error) => return Err(error),
                }
            }
            Some(existing) => {
                let combined = format!("{text}\n{comment}\n\n\n{}", existing.comment);
                match AccountNote::upsert(
                    context.pool,
                    context.redis,
                    author_id,
                    target.id,
                    &combined,
                )
                .await
                {
                    Ok(_) | Err(AppError::Validation(_)) => {}
                    Err(error) => return Err(error),
                }
            }
        }
    }

    Ok(())
}

async fn carry_blocks_over(
    context: &mut Context<'_>,
    source: &AccountRow,
    target: &AccountRow,
) -> AppResult<()> {
    let blocker_ids: Vec<i64> = sqlx::query_scalar(
        "SELECT accounts.id FROM accounts \
         JOIN blocks ON blocks.account_id = accounts.id \
         WHERE blocks.target_account_id = $1 AND accounts.domain IS NULL \
         ORDER BY blocks.id ASC",
    )
    .bind(source.id)
    .fetch_all(context.pool)
    .await?;

    for blocker in account::find_by_ids(context.pool, &blocker_ids).await? {
        if blocker.is_blocking(context.pool, None, target.id).await?
            || blocker.is_following(context.pool, None, target.id).await?
        {
            continue;
        }

        block_service::call(
            context.pool,
            context.redis,
            &blocker,
            target,
            context.renderer,
            context.payload_context,
            context.root_url,
        )
        .await?;

        add_account_note_if_needed(context, &blocker, source, target, "carry_blocks_over_text")
            .await?;
    }

    Ok(())
}

async fn carry_mutes_over(
    context: &mut Context<'_>,
    source: &AccountRow,
    target: &AccountRow,
) -> AppResult<()> {
    let muters: Vec<(i64, bool)> = sqlx::query_as(
        "SELECT accounts.id, mutes.hide_notifications FROM accounts \
         JOIN mutes ON mutes.account_id = accounts.id \
         WHERE mutes.target_account_id = $1 AND accounts.domain IS NULL \
         ORDER BY mutes.id ASC",
    )
    .bind(source.id)
    .fetch_all(context.pool)
    .await?;

    let muter_ids: Vec<i64> = muters.iter().map(|(muter_id, _)| *muter_id).collect();
    let muter_rows = account::find_in_order(context.pool, &muter_ids).await?;
    for ((_, hide_notifications), muter) in muters.into_iter().zip(muter_rows) {
        let Some(muter) = muter else {
            continue;
        };
        if muter.is_muting(context.pool, None, target.id).await?
            || muter.is_following(context.pool, None, target.id).await?
        {
            continue;
        }

        mute_service::call(
            context.pool,
            context.redis,
            &muter,
            target.id,
            Some(hide_notifications),
            0,
        )
        .await?;

        add_account_note_if_needed(context, &muter, source, target, "carry_mutes_over_text")
            .await?;
    }

    Ok(())
}

async fn add_account_note_if_needed(
    context: &mut Context<'_>,
    author: &AccountRow,
    source: &AccountRow,
    target: &AccountRow,
    key: &str,
) -> AppResult<()> {
    if AccountNote::find_by_pair(context.pool, author.id, target.id)
        .await?
        .is_some()
    {
        return Ok(());
    }

    let locale = locale_for(context.pool, author.id, context.default_locale).await?;
    let translations = Translations::load_detached(context.rails_root, &locale).await?;
    let text = interpolate(
        &translations.text(&["move_handler", key]),
        &[("acct", &source.acct())],
    );

    AccountNote::upsert(context.pool, context.redis, author.id, target.id, &text).await?;
    Ok(())
}

async fn locale_for(pool: &PgPool, account_id: i64, fallback: &str) -> AppResult<String> {
    let locale: Option<Option<String>> = sqlx::query_scalar(
        "SELECT locale FROM users WHERE account_id = $1 ORDER BY id ASC LIMIT 1",
    )
    .bind(account_id)
    .fetch_optional(pool)
    .await?;
    Ok(locale
        .flatten()
        .filter(|value| !is_blank(value))
        .unwrap_or_else(|| fallback.to_owned()))
}
