use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::services::unfollow_service;
use crate::app::workers;
use crate::error::AppResult;
use crate::models::account::{self, AccountRow};
use crate::models::account_relationship_severance_event::AccountRelationshipSeveranceEvent;
use crate::models::follow::Follow;
use crate::models::follow_request::FollowRequest;
use crate::models::relationship_severance_event::{EventType, RelationshipSeveranceEvent};

const BATCH_SIZE: i64 = 1_000;

pub async fn call(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    account: &AccountRow,
    domain: &str,
    ap_ctx: &crate::app::serializers::ap_serializer::Ctx,
) -> AppResult<()> {
    let mut event: Option<RelationshipSeveranceEvent> = None;

    clear_notifications(pool, account.id, domain).await?;
    clear_notification_permissions(pool, account.id, domain).await?;
    remove_follows(pool, redis, account, domain, ap_ctx, &mut event).await?;
    reject_existing_followers(pool, redis, account, domain, ap_ctx, &mut event).await?;
    reject_pending_follow_requests(pool, redis, account, domain, ap_ctx).await?;
    notify_of_severed_relationships(pool, redis, account, event.as_ref()).await
}

async fn clear_notifications(pool: &PgPool, account_id: i64, domain: &str) -> AppResult<()> {
    sqlx::query(
        "DELETE FROM notifications WHERE account_id = $1 AND from_account_id IN \
         (SELECT id FROM accounts WHERE domain IS NOT DISTINCT FROM $2)",
    )
    .bind(account_id)
    .bind(domain)
    .execute(pool)
    .await?;
    Ok(())
}

async fn clear_notification_permissions(
    pool: &PgPool,
    account_id: i64,
    domain: &str,
) -> AppResult<()> {
    sqlx::query(
        "DELETE FROM notification_permissions WHERE account_id = $1 AND from_account_id IN \
         (SELECT id FROM accounts WHERE domain IS NOT DISTINCT FROM $2)",
    )
    .bind(account_id)
    .bind(domain)
    .execute(pool)
    .await?;
    Ok(())
}

async fn severance_event(
    pool: &PgPool,
    domain: &str,
    event: &mut Option<RelationshipSeveranceEvent>,
) -> AppResult<RelationshipSeveranceEvent> {
    if let Some(existing) = event {
        return Ok(existing.clone());
    }
    let created =
        RelationshipSeveranceEvent::create(pool, EventType::UserDomainBlock, domain).await?;
    *event = Some(created.clone());
    Ok(created)
}

async fn remove_follows(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    account: &AccountRow,
    domain: &str,
    ap_ctx: &crate::app::serializers::ap_serializer::Ctx,
    event: &mut Option<RelationshipSeveranceEvent>,
) -> AppResult<()> {
    loop {
        let follows = sqlx::query_as::<_, Follow>(sqlx::AssertSqlSafe(format!(
            "SELECT {} FROM follows \
             INNER JOIN accounts ON accounts.id = follows.target_account_id \
             WHERE follows.account_id = $1 AND accounts.domain IS NOT DISTINCT FROM $2 \
             ORDER BY follows.id ASC LIMIT $3",
            follow_columns()
        )))
        .bind(account.id)
        .bind(domain)
        .bind(BATCH_SIZE)
        .fetch_all(pool)
        .await?;

        if follows.is_empty() {
            return Ok(());
        }

        severance_event(pool, domain, event)
            .await?
            .import_from_active_follows(pool, &follows)
            .await?;

        let target_ids: Vec<i64> = follows
            .iter()
            .map(|follow| follow.target_account_id)
            .collect();
        let targets = account::find_many(pool, &target_ids).await?;
        for (follow, target) in follows.iter().zip(targets) {
            let undo_follow = |id| {
                crate::app::serializers::ap_hydrate::relation_payload(
                    ap_ctx,
                    account,
                    &target,
                    id,
                    follow.uri.clone(),
                    crate::app::serializers::ap_serializer::undo_follow,
                )
            };
            let reject_follow = |id| {
                crate::app::serializers::ap_hydrate::relation_payload(
                    ap_ctx,
                    account,
                    &target,
                    id,
                    follow.uri.clone(),
                    crate::app::serializers::ap_serializer::reject_follow,
                )
            };
            unfollow_service::call(
                pool,
                redis,
                account,
                &target,
                false,
                undo_follow,
                reject_follow,
            )
            .await?;
        }
    }
}

async fn reject_existing_followers(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    account: &AccountRow,
    domain: &str,
    ap_ctx: &crate::app::serializers::ap_serializer::Ctx,
    event: &mut Option<RelationshipSeveranceEvent>,
) -> AppResult<()> {
    loop {
        let follows = sqlx::query_as::<_, Follow>(sqlx::AssertSqlSafe(format!(
            "SELECT {} FROM follows \
             INNER JOIN accounts ON accounts.id = follows.account_id \
             WHERE follows.target_account_id = $1 AND accounts.domain IS NOT DISTINCT FROM $2 \
             ORDER BY follows.id ASC LIMIT $3",
            follow_columns()
        )))
        .bind(account.id)
        .bind(domain)
        .bind(BATCH_SIZE)
        .fetch_all(pool)
        .await?;

        if follows.is_empty() {
            return Ok(());
        }

        severance_event(pool, domain, event)
            .await?
            .import_from_passive_follows(pool, &follows)
            .await?;

        let follower_ids: Vec<i64> = follows.iter().map(|follow| follow.account_id).collect();
        let followers = account::find_many(pool, &follower_ids).await?;
        for (follow, follower) in follows.iter().zip(followers) {
            follow.destroy(pool, redis).await?;

            if follower.is_activitypub() {
                let payload = crate::app::serializers::ap_hydrate::relation_payload(
                    ap_ctx,
                    &follower,
                    account,
                    follow.id,
                    follow.uri.clone(),
                    crate::app::serializers::ap_serializer::reject_follow,
                );
                workers::perform_async(
                    redis,
                    workers::activitypub_delivery(),
                    vec![
                        serde_json::json!(payload),
                        serde_json::json!(account.id),
                        serde_json::json!(follower.inbox_url),
                    ],
                )
                .await?;
            }
        }
    }
}

async fn reject_pending_follow_requests(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    account: &AccountRow,
    domain: &str,
    ap_ctx: &crate::app::serializers::ap_serializer::Ctx,
) -> AppResult<()> {
    let requests = sqlx::query_as::<_, FollowRequest>(sqlx::AssertSqlSafe(format!(
        "SELECT {} FROM follow_requests \
         INNER JOIN accounts ON accounts.id = follow_requests.account_id \
         WHERE follow_requests.target_account_id = $1 \
           AND accounts.domain IS NOT DISTINCT FROM $2 \
         ORDER BY follow_requests.id ASC",
        follow_request_columns()
    )))
    .bind(account.id)
    .bind(domain)
    .fetch_all(pool)
    .await?;

    let follower_ids: Vec<i64> = requests.iter().map(|request| request.account_id).collect();
    let followers = account::find_many(pool, &follower_ids).await?;
    for (request, follower) in requests.iter().zip(followers) {
        request.destroy(pool, redis).await?;

        if follower.is_activitypub() {
            let payload = crate::app::serializers::ap_hydrate::relation_payload(
                ap_ctx,
                &follower,
                account,
                request.id,
                request.uri.clone(),
                crate::app::serializers::ap_serializer::reject_follow,
            );
            workers::perform_async(
                redis,
                workers::activitypub_delivery(),
                vec![
                    serde_json::json!(payload),
                    serde_json::json!(account.id),
                    serde_json::json!(follower.inbox_url),
                ],
            )
            .await?;
        }
    }

    Ok(())
}

async fn notify_of_severed_relationships(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    account: &AccountRow,
    event: Option<&RelationshipSeveranceEvent>,
) -> AppResult<()> {
    let Some(event) = event else {
        return Ok(());
    };

    let record = AccountRelationshipSeveranceEvent::create(pool, account.id, event.id).await?;

    workers::perform_async(
        redis,
        workers::local_notification(),
        vec![
            serde_json::json!(account.id),
            serde_json::json!(record.id),
            serde_json::json!("AccountRelationshipSeveranceEvent"),
            serde_json::json!("severed_relationships"),
        ],
    )
    .await?;

    Ok(())
}

fn follow_columns() -> String {
    crate::models::follow::COLUMNS
        .split(", ")
        .map(|column| format!("follows.{}", column.trim()))
        .collect::<Vec<_>>()
        .join(", ")
}

fn follow_request_columns() -> String {
    crate::models::follow_request::COLUMNS
        .split(", ")
        .map(|column| format!("follow_requests.{}", column.trim()))
        .collect::<Vec<_>>()
        .join(", ")
}
