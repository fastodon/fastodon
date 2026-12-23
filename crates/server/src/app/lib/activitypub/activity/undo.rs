use crate::vendor::ruby_string::is_blank;
use serde_json::Value;

use super::Activity;
use crate::app::services::activitypub_context::Context;
use crate::error::AppResult;
use crate::models::account::AccountRow;
use crate::models::concerns::attachmentable::Storage;
use crate::models::favourite::Favourite;
use crate::models::follow::Follow;
use crate::models::follow_request::FollowRequest;
use crate::models::status::StatusRow;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Noop,
    Deferred,
    AnnounceUndone(i64),
    AcceptUndone(i64),
    FollowUndone,
    RequestUndone(i64),
    LikeUndone(i64),
    BlockUndone,
}

pub async fn perform(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    activity: &Activity,
) -> AppResult<Outcome> {
    let account = crate::models::account::find(context.pool, activity.account().id).await?;

    match activity.object().get("type").and_then(Value::as_str) {
        Some("Announce") => undo_announce(context, storage, activity, &account).await,
        Some("Accept") => undo_accept(context, activity, &account).await,
        Some("Follow") => undo_follow(context, activity, &account).await,
        Some("Like") => undo_like(context, activity, &account).await,
        Some("Block") => undo_block(context, activity, &account).await,
        None => handle_reference(context, storage, activity, &account).await,
        Some(_) => Ok(Outcome::Noop),
    }
}

async fn handle_reference(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    activity: &Activity,
    account: &AccountRow,
) -> AppResult<Outcome> {
    let Some(object_uri) = activity.object_uri() else {
        return Ok(Outcome::Noop);
    };

    if let Some(status_id) = sqlx::query_scalar::<_, i64>(
        "SELECT id FROM statuses \
         WHERE deleted_at IS NULL AND reblog_of_id IS NOT NULL AND uri = $1 \
           AND account_id = $2 ORDER BY id DESC LIMIT 1",
    )
    .bind(&object_uri)
    .bind(account.id)
    .fetch_optional(context.pool)
    .await?
    {
        remove_status(context, storage, status_id).await?;
        return Ok(Outcome::AnnounceUndone(status_id));
    }

    if let Some(request) = sqlx::query_as::<_, FollowRequest>(sqlx::AssertSqlSafe(format!(
        "SELECT {} FROM follow_requests WHERE account_id = $1 AND uri = $2 LIMIT 1",
        crate::models::follow_request::COLUMNS
    )))
    .bind(account.id)
    .bind(&object_uri)
    .fetch_optional(context.pool)
    .await?
    {
        request.destroy(context.pool, context.redis).await?;
        return Ok(Outcome::RequestUndone(request.id));
    }

    if let Some(follow) = sqlx::query_as::<_, Follow>(sqlx::AssertSqlSafe(format!(
        "SELECT {} FROM follows WHERE account_id = $1 AND uri = $2 LIMIT 1",
        crate::models::follow::COLUMNS
    )))
    .bind(account.id)
    .bind(&object_uri)
    .fetch_optional(context.pool)
    .await?
    {
        follow.destroy(context.pool, context.redis).await?;
        return Ok(Outcome::FollowUndone);
    }

    if let Some(target_account_id) = sqlx::query_scalar::<_, i64>(
        "SELECT target_account_id FROM blocks WHERE account_id = $1 AND uri = $2 LIMIT 1",
    )
    .bind(account.id)
    .bind(&object_uri)
    .fetch_optional(context.pool)
    .await?
    {
        let target = crate::models::account::find(context.pool, target_account_id).await?;
        unblock(context, account, &target).await?;
        return Ok(Outcome::BlockUndone);
    }

    activity.delete_later(context.redis, &object_uri).await?;
    Ok(Outcome::Deferred)
}

async fn undo_announce(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    activity: &Activity,
    account: &AccountRow,
) -> AppResult<Outcome> {
    let Some(object_uri) = activity.object_uri() else {
        return Ok(Outcome::Noop);
    };

    let mut status_id = find_status(context, account.id, &object_uri).await?;
    if status_id.is_none() {
        if let Some(atom_uri) = activity.object().get("atomUri").and_then(Value::as_str) {
            if !is_blank(atom_uri) {
                status_id = find_status(context, account.id, atom_uri).await?;
            }
        }
    }

    let Some(status_id) = status_id else {
        activity.delete_later(context.redis, &object_uri).await?;
        return Ok(Outcome::Deferred);
    };

    remove_status(context, storage, status_id).await?;
    Ok(Outcome::AnnounceUndone(status_id))
}

async fn undo_accept(
    context: &mut Context<'_>,
    activity: &Activity,
    account: &AccountRow,
) -> AppResult<Outcome> {
    let Some(target_uri) = target_uri(activity) else {
        return Ok(Outcome::Noop);
    };

    let follow = sqlx::query_as::<_, Follow>(sqlx::AssertSqlSafe(format!(
        "SELECT {} FROM follows WHERE target_account_id = $1 AND uri = $2 LIMIT 1",
        crate::models::follow::COLUMNS
    )))
    .bind(account.id)
    .bind(&target_uri)
    .fetch_optional(context.pool)
    .await?;

    let Some(follow) = follow else {
        return Ok(Outcome::Noop);
    };
    let request = follow.revoke_request(context.pool, context.redis).await?;
    Ok(Outcome::AcceptUndone(request.id))
}

async fn undo_follow(
    context: &mut Context<'_>,
    activity: &Activity,
    account: &AccountRow,
) -> AppResult<Outcome> {
    let Some(target) = local_target(context, activity).await? else {
        return Ok(Outcome::Noop);
    };

    if account.is_following(context.pool, None, target.id).await? {
        if let Some(follow) = Follow::find_by_pair(context.pool, account.id, target.id).await? {
            follow.destroy(context.pool, context.redis).await?;
        }
        return Ok(Outcome::FollowUndone);
    }

    if account.has_requested(context.pool, target.id).await? {
        if let Some(request) =
            FollowRequest::find_by_pair(context.pool, account.id, target.id).await?
        {
            request.destroy(context.pool, context.redis).await?;
            return Ok(Outcome::RequestUndone(request.id));
        }
        return Ok(Outcome::Noop);
    }

    defer(context, activity).await
}

async fn undo_like(
    context: &mut Context<'_>,
    activity: &Activity,
    account: &AccountRow,
) -> AppResult<Outcome> {
    let Some(target_uri) = target_uri(activity) else {
        return Ok(Outcome::Noop);
    };
    let Some(status_id) = activity
        .status_from_uri(
            context.pool,
            Some(&target_uri),
            context.tag_manager,
            context.ostatus,
        )
        .await?
    else {
        return Ok(Outcome::Noop);
    };

    let status = StatusRow::find(context.pool, status_id).await?;
    let author = crate::models::account::find(context.pool, status.account_id).await?;
    if !author.is_local() {
        return Ok(Outcome::Noop);
    }

    let Some(favourite) = Favourite::find_by_pair(context.pool, account.id, status.id).await?
    else {
        return defer(context, activity).await;
    };

    favourite
        .destroy(context.pool, context.redis, false)
        .await?;
    Ok(Outcome::LikeUndone(favourite.id))
}

async fn undo_block(
    context: &mut Context<'_>,
    activity: &Activity,
    account: &AccountRow,
) -> AppResult<Outcome> {
    let Some(target) = local_target(context, activity).await? else {
        return Ok(Outcome::Noop);
    };

    if !account.is_blocking(context.pool, None, target.id).await? {
        return defer(context, activity).await;
    }

    unblock(context, account, &target).await?;
    Ok(Outcome::BlockUndone)
}

async fn defer(context: &mut Context<'_>, activity: &Activity) -> AppResult<Outcome> {
    let Some(object_uri) = activity.object_uri() else {
        return Ok(Outcome::Noop);
    };
    activity.delete_later(context.redis, &object_uri).await?;
    Ok(Outcome::Deferred)
}

async fn local_target(
    context: &mut Context<'_>,
    activity: &Activity,
) -> AppResult<Option<AccountRow>> {
    let Some(target_uri) = target_uri(activity) else {
        return Ok(None);
    };
    let Some(target_id) = activity
        .account_from_uri(
            context.pool,
            Some(&target_uri),
            context.tag_manager,
            context.ostatus,
        )
        .await?
    else {
        return Ok(None);
    };
    let target = crate::models::account::find(context.pool, target_id).await?;
    Ok(target.is_local().then_some(target))
}

async fn unblock(
    context: &mut Context<'_>,
    account: &AccountRow,
    target: &AccountRow,
) -> AppResult<()> {
    crate::app::services::unblock_service::call(
        context.pool,
        context.redis,
        account,
        target,
        |_| String::new(),
    )
    .await?;
    Ok(())
}

async fn remove_status(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    status_id: i64,
) -> AppResult<()> {
    let mut status = StatusRow::find(context.pool, status_id).await?;
    let revocation = crate::app::services::revoke_quote_service::Revocation::of_status_inbound(
        context, status_id,
    )
    .await?;
    let mut remove_context = crate::app::services::remove_status_service::Context {
        pool: context.pool,
        redis: context.redis,
        s3_permissions: context.s3_permissions,
        cache_buster_enabled: context.cache_buster_enabled,
        now: context.now,
    };
    crate::app::services::remove_status_service::call(
        &mut remove_context,
        storage,
        &mut status,
        &crate::app::services::remove_status_service::Options::default(),
        |_| None,
        revocation,
    )
    .await
}

async fn find_status(context: &Context<'_>, account_id: i64, uri: &str) -> AppResult<Option<i64>> {
    Ok(sqlx::query_scalar::<_, i64>(
        "SELECT id FROM statuses WHERE deleted_at IS NULL AND uri = $1 AND account_id = $2 \
         ORDER BY id DESC LIMIT 1",
    )
    .bind(uri)
    .bind(account_id)
    .fetch_optional(context.pool)
    .await?)
}

fn target_uri(activity: &Activity) -> Option<String> {
    match crate::app::helpers::json_ld_helper::value_or_id(
        activity.object().get("object").unwrap_or(&Value::Null),
    ) {
        Some(Value::String(uri)) => Some(uri),
        _ => None,
    }
}
