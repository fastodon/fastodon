use chrono::{DateTime, NaiveDateTime, Utc};
use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::serializers::ap_serializer::{self, Ctx, Relation};
use crate::app::workers;
use crate::error::AppResult;
use crate::models::account::AccountRow;
use crate::models::concerns::attachmentable::Storage;
use crate::models::follow::Follow;
use crate::models::status::StatusRow;

#[derive(Debug, Clone, Default)]
pub struct Options {
    pub reserve_email: bool,
    pub reserve_username: bool,
    pub skip_side_effects: bool,
    pub skip_activitypub: bool,
    pub suspended_at: Option<NaiveDateTime>,
    pub relationship_severance_event_id: Option<i64>,
}

impl Options {
    pub fn reserving() -> Self {
        Self {
            reserve_email: true,
            reserve_username: true,
            ..Self::default()
        }
    }
}

pub struct Context<'a> {
    pub pool: &'a PgPool,
    pub redis: &'a mut ConnectionManager,
    pub ap_ctx: &'a Ctx,
    pub now: DateTime<Utc>,
}

pub async fn call(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    account: &mut AccountRow,
    options: &Options,
) -> AppResult<()> {
    let mut options = options.clone();

    if account.is_local() && user_unconfirmed_or_pending(context.pool, account.id).await? {
        options.reserve_email = false;
        options.reserve_username = false;
        options.skip_side_effects = true;
    }
    if options.skip_side_effects {
        options.skip_activitypub = true;
    }

    record_severed_relationships(context, account, &options).await?;
    distribute_activities(context, account, &options).await?;
    purge_content(context, storage, account, &options).await?;
    fulfill_deletion_request(context, account).await?;

    Ok(())
}

async fn user_unconfirmed_or_pending(pool: &PgPool, account_id: i64) -> AppResult<bool> {
    Ok(sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT 1 FROM users \
         WHERE account_id = $1 AND (confirmed_at IS NULL OR approved = FALSE))",
    )
    .bind(account_id)
    .fetch_one(pool)
    .await?)
}

async fn record_severed_relationships(
    context: &mut Context<'_>,
    account: &AccountRow,
    options: &Options,
) -> AppResult<()> {
    let Some(event_id) = options.relationship_severance_event_id else {
        return Ok(());
    };
    let event = crate::models::relationship_severance_event::RelationshipSeveranceEvent::find(
        context.pool,
        event_id,
    )
    .await?;

    let active = Follow::recent_for_account(context.pool, account.id).await?;
    event
        .import_from_passive_follows(context.pool, &active)
        .await?;

    let passive = sqlx::query_as::<_, Follow>(sqlx::AssertSqlSafe(format!(
        "SELECT {} FROM follows WHERE target_account_id = $1 ORDER BY id",
        crate::models::follow::COLUMNS
    )))
    .bind(account.id)
    .fetch_all(context.pool)
    .await?;
    event
        .import_from_active_follows(context.pool, &passive)
        .await?;

    Ok(())
}

async fn distribute_activities(
    context: &mut Context<'_>,
    account: &AccountRow,
    options: &Options,
) -> AppResult<()> {
    if options.skip_activitypub {
        return Ok(());
    }

    if account.is_local() {
        return delete_actor(context, account).await;
    }
    if !account.is_activitypub() {
        return Ok(());
    }

    reject_follows(context, account).await?;
    undo_follows(context, account).await
}

async fn reject_follows(context: &mut Context<'_>, account: &AccountRow) -> AppResult<()> {
    let follows = Follow::recent_for_account(context.pool, account.id).await?;
    let target_ids: Vec<i64> = follows
        .iter()
        .map(|follow| follow.target_account_id)
        .collect();
    let targets = crate::models::account::find_many(context.pool, &target_ids).await?;
    for (follow, target) in follows.into_iter().zip(targets) {
        let payload = relation_payload(
            context.ap_ctx,
            &follow,
            account,
            &target,
            ap_serializer::reject_follow,
        );
        workers::perform_async(
            context.redis,
            workers::activitypub_delivery(),
            vec![
                serde_json::json!(payload),
                serde_json::json!(follow.target_account_id),
                serde_json::json!(account.inbox_url),
            ],
        )
        .await?;
    }
    Ok(())
}

async fn undo_follows(context: &mut Context<'_>, account: &AccountRow) -> AppResult<()> {
    let follows = sqlx::query_as::<_, Follow>(sqlx::AssertSqlSafe(format!(
        "SELECT {} FROM follows WHERE target_account_id = $1 ORDER BY id DESC",
        crate::models::follow::COLUMNS
    )))
    .bind(account.id)
    .fetch_all(context.pool)
    .await?;

    let follower_ids: Vec<i64> = follows.iter().map(|follow| follow.account_id).collect();
    let followers = crate::models::account::find_many(context.pool, &follower_ids).await?;
    for (follow, follower) in follows.into_iter().zip(followers) {
        let payload = relation_payload(
            context.ap_ctx,
            &follow,
            &follower,
            account,
            ap_serializer::undo_follow,
        );
        workers::perform_async(
            context.redis,
            workers::activitypub_delivery(),
            vec![
                serde_json::json!(payload),
                serde_json::json!(follow.account_id),
                serde_json::json!(account.inbox_url),
            ],
        )
        .await?;
    }
    Ok(())
}

fn relation_payload(
    ctx: &Ctx,
    follow: &Follow,
    follower: &AccountRow,
    followee: &AccountRow,
    serializer: fn(&Ctx, &Relation) -> ap_serializer::Doc,
) -> String {
    let relation = Relation {
        uri: follow.uri.clone(),
        id: follow.id,
        account: crate::app::lib::inline_renderer::account_ref(follower),
        target_account: crate::app::lib::inline_renderer::account_ref(followee),
    };
    crate::vendor::active_support_json::encode(&ap_serializer::render(&serializer(ctx, &relation)))
}

async fn delete_actor(context: &mut Context<'_>, account: &AccountRow) -> AppResult<()> {
    let record = ap_serializer::DeleteActor {
        account: crate::app::lib::inline_renderer::account_ref(account),
    };
    let payload = crate::vendor::active_support_json::encode(&ap_serializer::render(
        &ap_serializer::delete_actor(context.ap_ctx, &record),
    ));

    let mut delivery = follower_inboxes(context.pool, account.id).await?;
    for relay in crate::models::relay::Relay::inboxes_for_account(context.pool, account.id).await? {
        if !delivery.contains(&relay) {
            delivery.push(relay);
        }
    }

    let mut low_priority: Vec<String> = crate::models::account::inboxes(context.pool)
        .await?
        .into_iter()
        .filter(|inbox| !delivery.contains(inbox))
        .collect();
    if let Some(mut filter) = crate::models::account_reach_filter::AccountReachFilter::for_account(
        context.pool,
        account.id,
    )
    .await?
    {
        low_priority = filter
            .filter_inboxes(context.pool, context.redis, low_priority)
            .await?;
    }

    push_deliveries(
        context.redis,
        workers::activitypub_delivery(),
        &payload,
        account.id,
        &delivery,
    )
    .await?;
    push_deliveries(
        context.redis,
        workers::activitypub_low_priority_delivery(),
        &payload,
        account.id,
        &low_priority,
    )
    .await
}

async fn push_deliveries(
    redis: &mut ConnectionManager,
    worker: workers::Worker,
    payload: &str,
    account_id: i64,
    inboxes: &[String],
) -> AppResult<()> {
    let args: Vec<Vec<serde_json::Value>> = inboxes
        .iter()
        .map(|inbox_url| {
            vec![
                serde_json::json!(payload),
                serde_json::json!(account_id),
                serde_json::json!(inbox_url),
            ]
        })
        .collect();
    for chunk in args.chunks(1_000) {
        workers::perform_bulk_unlimited(redis, worker, chunk).await?;
    }
    Ok(())
}

async fn follower_inboxes(pool: &PgPool, account_id: i64) -> AppResult<Vec<String>> {
    let urls = sqlx::query_scalar::<_, String>(
        "SELECT coalesce(nullif(accounts.shared_inbox_url, ''), accounts.inbox_url) \
                AS preferred_inbox_url \
         FROM accounts INNER JOIN follows ON follows.account_id = accounts.id \
         WHERE follows.target_account_id = $1 AND accounts.protocol = 1 \
         GROUP BY preferred_inbox_url",
    )
    .bind(account_id)
    .fetch_all(pool)
    .await?;
    crate::models::account::keep_available_inboxes(pool, urls).await
}

async fn purge_content(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    account: &mut AccountRow,
    options: &Options,
) -> AppResult<()> {
    purge_user(context, account, options).await?;
    purge_profile(context, storage, account, options).await?;

    let reported = reported_status_ids(context.pool, account.id).await?;

    purge_statuses(context, account, options, &reported).await?;

    sqlx::query("DELETE FROM mentions WHERE account_id = $1 AND NOT (status_id = ANY($2))")
        .bind(account.id)
        .bind(&reported)
        .execute(context.pool)
        .await?;

    purge_media_attachments(context, storage, account, options, &reported).await?;

    sqlx::query("DELETE FROM polls WHERE account_id = $1 AND NOT (status_id = ANY($2))")
        .bind(account.id)
        .bind(&reported)
        .execute(context.pool)
        .await?;

    sqlx::query("DELETE FROM notifications WHERE from_account_id = $1")
        .bind(account.id)
        .execute(context.pool)
        .await?;
    sqlx::query("DELETE FROM notification_requests WHERE from_account_id = $1")
        .bind(account.id)
        .execute(context.pool)
        .await?;

    purge_favourites(context, account).await?;
    purge_bookmarks(context, account).await?;

    purge_feeds(context, account).await?;
    purge_other_associations(context, account, options).await?;

    // This needs to happen *after* delivery of `Delete` activities is scheduled.
    crate::models::account_reach_filter::destroy_for(context.pool, account.id).await?;

    if !options.reserve_username {
        sqlx::query("DELETE FROM accounts WHERE id = $1")
            .bind(account.id)
            .execute(context.pool)
            .await?;
        account.enqueue_accounts_index(context.redis).await?;
    }

    Ok(())
}

async fn purge_user(
    context: &mut Context<'_>,
    account: &AccountRow,
    options: &Options,
) -> AppResult<()> {
    if !account.is_local() {
        return Ok(());
    }
    let user_id: Option<i64> =
        crate::models::user::id_for_account(context.pool, account.id).await?;
    let Some(user_id) = user_id else {
        return Ok(());
    };
    let mut user = crate::models::user::PersistedUser::find(context.pool, user_id).await?;

    if options.reserve_email {
        user.disable(context.pool, context.redis).await?;
        sqlx::query("DELETE FROM invites WHERE user_id = $1 AND uses = 0")
            .bind(user.id)
            .execute(context.pool)
            .await?;
    } else {
        sqlx::query("DELETE FROM users WHERE id = $1")
            .bind(user.id)
            .execute(context.pool)
            .await?;
    }
    Ok(())
}

async fn purge_profile(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    account: &mut AccountRow,
    options: &Options,
) -> AppResult<()> {
    if !options.reserve_username {
        return Ok(());
    }

    let _ = crate::support::paperclip::write::destroy(
        &account.avatar_attachment(),
        storage.options,
        storage.store,
    )
    .await;
    let _ = crate::support::paperclip::write::destroy(
        &account.header_attachment(),
        storage.options,
        storage.store,
    )
    .await;

    account.silenced_at = None;
    if let Some(suspended_at) = options.suspended_at {
        account.suspended_at = Some(suspended_at);
        account.suspension_origin = Some(crate::models::account::SuspensionOrigin::Local.as_i32());
    } else if account.requested_deletion_at.is_none() {
        account.requested_deletion_at = Some(context.now.naive_utc());
    }
    account.locked = false;
    account.memorial = false;
    account.discoverable = Some(false);
    account.trendable = Some(false);
    account.display_name = String::new();
    account.note = String::new();
    account.fields = Some(serde_json::Value::Array(Vec::new()));
    account.moved_to_account_id = None;
    account.reviewed_at = None;
    account.requested_review_at = None;
    account.also_known_as = Some(Vec::new());
    account.clear_avatar();
    account.clear_header();
    account.avatar_remote_url = None;
    account.header_remote_url = String::new();
    account.avatar_description = String::new();
    account.header_description = String::new();

    sqlx::query(
        "UPDATE account_stats SET statuses_count = 0, following_count = 0, followers_count = 0, \
         updated_at = (now() AT TIME ZONE 'UTC') WHERE account_id = $1",
    )
    .bind(account.id)
    .execute(context.pool)
    .await?;

    crate::models::account::update_full(context.pool, account).await?;
    account.enqueue_accounts_index(context.redis).await?;
    Ok(())
}

async fn purge_statuses(
    context: &mut Context<'_>,
    account: &AccountRow,
    options: &Options,
    reported: &[i64],
) -> AppResult<()> {
    sqlx::query(
        "UPDATE statuses SET deleted_at = (now() AT TIME ZONE 'UTC') \
         WHERE deleted_at IS NULL AND account_id = $1 AND id = ANY($2)",
    )
    .bind(account.id)
    .bind(reported)
    .execute(context.pool)
    .await?;

    loop {
        let batch = sqlx::query_as::<_, StatusRow>(sqlx::AssertSqlSafe(format!(
            "SELECT {} FROM statuses \
             WHERE deleted_at IS NULL AND account_id = $1 AND NOT (id = ANY($2)) \
             ORDER BY id LIMIT 1000",
            crate::models::status::COLUMNS
        )))
        .bind(account.id)
        .bind(reported)
        .fetch_all(context.pool)
        .await?;

        if batch.is_empty() {
            return Ok(());
        }

        crate::app::services::batched_remove_status_service::call(
            context.pool,
            context.redis,
            &batch,
            options.skip_side_effects,
            context.now,
        )
        .await?;
    }
}

async fn purge_media_attachments(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    account: &AccountRow,
    options: &Options,
    reported: &[i64],
) -> AppResult<()> {
    let attachments = sqlx::query_as::<_, crate::models::media_attachment::MediaAttachmentRow>(
        sqlx::AssertSqlSafe(format!(
            "SELECT {} FROM media_attachments WHERE account_id = $1 ORDER BY id",
            crate::models::media_attachment::COLUMNS
        )),
    )
    .bind(account.id)
    .fetch_all(context.pool)
    .await?;

    for attachment in attachments {
        if options.reserve_username
            && attachment
                .status_id
                .is_some_and(|status_id| reported.contains(&status_id))
        {
            continue;
        }
        attachment
            .destroy(
                context.pool,
                context.redis,
                storage,
                crate::config::cache_buster::CacheBusterConfig::enabled_from_process(),
            )
            .await?;
    }
    Ok(())
}

async fn purge_favourites(context: &mut Context<'_>, account: &AccountRow) -> AppResult<()> {
    let status_ids =
        sqlx::query_scalar::<_, i64>("SELECT status_id FROM favourites WHERE account_id = $1")
            .bind(account.id)
            .fetch_all(context.pool)
            .await?;

    if status_ids.is_empty() {
        return Ok(());
    }

    sqlx::query(
        "UPDATE status_stats SET favourites_count = GREATEST(0, favourites_count - 1) \
         WHERE status_id = ANY($1)",
    )
    .bind(&status_ids)
    .execute(context.pool)
    .await?;

    crate::support::chewy::strategy::mastodon::update(
        context.redis,
        crate::config::chewy::enabled_from_process(),
        crate::app::chewy::Index::Statuses,
        &status_ids,
    )
    .await?;

    for status_id in &status_ids {
        crate::config::cache::delete(context.redis, &format!("v3:statuses/{status_id}")).await?;
        crate::config::cache::delete(
            context.redis,
            &format!("statuses/show:v3:statuses/{status_id}"),
        )
        .await?;
    }

    sqlx::query("DELETE FROM favourites WHERE account_id = $1")
        .bind(account.id)
        .execute(context.pool)
        .await?;
    Ok(())
}

async fn purge_bookmarks(context: &mut Context<'_>, account: &AccountRow) -> AppResult<()> {
    let status_ids =
        sqlx::query_scalar::<_, i64>("SELECT status_id FROM bookmarks WHERE account_id = $1")
            .bind(account.id)
            .fetch_all(context.pool)
            .await?;
    crate::support::chewy::strategy::mastodon::update(
        context.redis,
        crate::config::chewy::enabled_from_process(),
        crate::app::chewy::Index::Statuses,
        &status_ids,
    )
    .await?;
    sqlx::query("DELETE FROM bookmarks WHERE account_id = $1")
        .bind(account.id)
        .execute(context.pool)
        .await?;
    Ok(())
}

async fn purge_feeds(context: &mut Context<'_>, account: &AccountRow) -> AppResult<()> {
    if !account.is_local() {
        return Ok(());
    }
    crate::app::lib::feed_manager::clean_feeds(context.redis, "home", &[account.id]).await?;
    let list_ids = sqlx::query_scalar::<_, i64>("SELECT id FROM lists WHERE account_id = $1")
        .bind(account.id)
        .fetch_all(context.pool)
        .await?;
    crate::app::lib::feed_manager::clean_feeds(context.redis, "list", &list_ids).await
}

async fn purge_other_associations(
    context: &mut Context<'_>,
    account: &AccountRow,
    options: &Options,
) -> AppResult<()> {
    let on_suspend: [(&str, &str); 28] = [
        ("account_notes", "account_id"),
        ("account_pins", "account_id"),
        ("follows", "account_id"),
        ("account_aliases", "account_id"),
        ("blocks", "account_id"),
        ("blocks", "target_account_id"),
        ("conversation_mutes", "account_id"),
        ("account_conversations", "account_id"),
        ("custom_filters", "account_id"),
        ("account_domain_blocks", "account_id"),
        ("featured_tags", "account_id"),
        ("follow_requests", "account_id"),
        ("list_accounts", "account_id"),
        ("account_migrations", "account_id"),
        ("mutes", "account_id"),
        ("mutes", "target_account_id"),
        ("notifications", "account_id"),
        ("lists", "account_id"),
        ("follows", "target_account_id"),
        ("report_notes", "account_id"),
        ("scheduled_statuses", "account_id"),
        ("status_pins", "account_id"),
        ("account_notes", "target_account_id"),
        ("account_pins", "target_account_id"),
        ("tag_follows", "account_id"),
        ("follow_requests", "target_account_id"),
        ("collections", "account_id"),
        ("generated_annual_reports", "account_id"),
    ];

    for (table, column) in on_suspend {
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "DELETE FROM {table} WHERE {column} = $1"
        )))
        .bind(account.id)
        .execute(context.pool)
        .await?;
    }

    sqlx::query(
        "WITH deleted AS (DELETE FROM collection_items WHERE account_id = $1 \
         RETURNING collection_id) \
         UPDATE collections SET item_count = GREATEST(item_count - counts.removed, 0) \
         FROM (SELECT collection_id, count(*) AS removed FROM deleted GROUP BY collection_id) counts \
         WHERE collections.id = counts.collection_id",
    )
    .bind(account.id)
    .execute(context.pool)
    .await?;

    if options.reserve_username {
        return Ok(());
    }

    let on_destroy: [(&str, &str); 5] = [
        ("reports", "account_id"),
        ("account_moderation_notes", "target_account_id"),
        ("reports", "target_account_id"),
        ("severed_relationships", "local_account_id"),
        ("severed_relationships", "remote_account_id"),
    ];
    for (table, column) in on_destroy {
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "DELETE FROM {table} WHERE {column} = $1"
        )))
        .bind(account.id)
        .execute(context.pool)
        .await?;
    }

    Ok(())
}

async fn fulfill_deletion_request(
    context: &mut Context<'_>,
    account: &AccountRow,
) -> AppResult<()> {
    sqlx::query("DELETE FROM account_deletion_requests WHERE account_id = $1")
        .bind(account.id)
        .execute(context.pool)
        .await?;
    Ok(())
}

async fn reported_status_ids(pool: &PgPool, account_id: i64) -> AppResult<Vec<i64>> {
    let rows = sqlx::query_scalar::<_, Vec<i64>>(
        "SELECT status_ids FROM reports \
         WHERE target_account_id = $1 AND action_taken_at IS NULL ORDER BY id",
    )
    .bind(account_id)
    .fetch_all(pool)
    .await?;

    let mut ids: Vec<i64> = Vec::new();
    for row in rows {
        for id in row {
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
    }
    Ok(ids)
}
