use crate::app::serializers::rest_serializer::NOTIFICATION_PROPERTIES;
use crate::error::AppResult;
use chrono::NaiveDateTime;
use sqlx::PgPool;

#[derive(Debug, Clone, Default)]
pub struct NotificationPolicyFacts {
    pub drop_not_following: bool,
    pub drop_not_followers: bool,
    pub drop_new_accounts: bool,
    pub drop_private_mentions: bool,
    pub drop_limited_accounts: bool,
    pub drop_bots: bool,
    pub filter_not_following: bool,
    pub filter_not_followers: bool,
    pub filter_new_accounts: bool,
    pub filter_private_mentions: bool,
    pub filter_limited_accounts: bool,
    pub filter_bots: bool,
}

#[derive(Debug, Clone)]
pub struct NotifyFacts {
    pub notification_type: String,
    pub recipient_unavailable: bool,
    pub from_self: bool,
    pub from_staff: bool,
    pub recipient_domain_blocking: bool,
    pub blocking: bool,
    pub muting_notifications: bool,
    pub conversation_muted: bool,
    pub blocked_mention: bool,
    pub override_for_sender: bool,
    pub not_following: bool,
    pub not_follower: bool,
    pub new_account: bool,
    pub target_direct_visibility: bool,
    pub response_to_recipient: bool,
    pub silenced_option: bool,
    pub sender_silenced: bool,
    pub from_bot: bool,
    pub policy: NotificationPolicyFacts,
}

impl NotifyFacts {
    fn message(&self) -> bool {
        self.notification_type == "mention"
    }

    fn filterable(&self) -> bool {
        NOTIFICATION_PROPERTIES
            .iter()
            .find(|(name, _, _)| *name == self.notification_type)
            .is_some_and(|(_, filterable, _)| *filterable)
    }

    fn domain_blocking(&self) -> bool {
        self.recipient_domain_blocking && self.not_following
    }

    fn self_notification_dropped(&self) -> bool {
        self.from_self
            && !matches!(
                self.notification_type.as_str(),
                "poll" | "severed_relationships" | "moderation_warning" | "annual_report"
            )
    }

    fn private_mention_not_in_response(&self) -> bool {
        self.message() && self.target_direct_visibility && !self.response_to_recipient
    }

    fn silenced(&self) -> bool {
        self.silenced_option || self.sender_silenced
    }

    fn policy_blocks(&self, drop: bool) -> bool {
        let p = &self.policy;
        let (limited, not_following, not_followers, new_accounts, private_mentions, bots) = if drop
        {
            (
                p.drop_limited_accounts,
                p.drop_not_following,
                p.drop_not_followers,
                p.drop_new_accounts,
                p.drop_private_mentions,
                p.drop_bots,
            )
        } else {
            (
                p.filter_limited_accounts,
                p.filter_not_following,
                p.filter_not_followers,
                p.filter_new_accounts,
                p.filter_private_mentions,
                p.filter_bots,
            )
        };

        (limited && self.silenced() && self.not_following)
            || (not_following && self.not_following)
            || (not_followers && self.not_follower)
            || (new_accounts && self.new_account && self.not_following)
            || (private_mentions && self.not_following && self.private_mention_not_in_response())
            || (bots && self.from_bot && self.not_following)
    }

    pub fn drop(&self) -> bool {
        let mut blocked = self.recipient_unavailable;
        blocked |= self.self_notification_dropped();

        if self.message() && self.from_staff {
            return blocked;
        }

        blocked |= self.domain_blocking();
        blocked |= self.blocking;
        blocked |= self.muting_notifications;
        blocked |= self.conversation_muted;
        if self.message() {
            blocked |= self.blocked_mention;
        }

        if blocked {
            return true;
        }
        if !self.filterable() {
            return false;
        }
        if self.override_for_sender {
            return false;
        }

        self.policy_blocks(true)
    }

    pub fn filter(&self) -> bool {
        if !self.filterable() {
            return false;
        }
        if self.override_for_sender {
            return false;
        }
        if self.message() && self.from_staff {
            return false;
        }

        self.policy_blocks(false)
    }
}

pub const NEW_ACCOUNT_THRESHOLD_SECONDS: i64 = 30 * 24 * 60 * 60;

pub const NEW_FOLLOWER_THRESHOLD_SECONDS: i64 = 3 * 24 * 60 * 60;

#[derive(Debug, Clone)]
pub struct NotificationSubject<'a> {
    pub notification_type: &'a str,
    pub recipient_id: i64,
    pub sender_id: i64,
    pub target_status: Option<TargetStatus>,
    pub silenced_option: bool,
    pub blocked_mention: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct TargetStatus {
    pub id: i64,
    /// `statuses.visibility`, an `integer` column.
    pub visibility: i32,
    pub in_reply_to_id: Option<i64>,
    pub conversation_id: Option<i64>,
}

impl TargetStatus {
    fn direct(&self) -> bool {
        self.visibility == 3
    }
}

pub async fn gather_facts(
    pool: &PgPool,
    subject: &NotificationSubject<'_>,
    now: NaiveDateTime,
) -> AppResult<NotifyFacts> {
    let recipient = AccountFacts::load(pool, subject.recipient_id).await?;
    let sender = AccountFacts::load(pool, subject.sender_id).await?;

    let from_staff = sender.local()
        && sender.has_user
        && bypass_block(pool, sender.role_id, recipient.role_id).await?;

    let exists = |sql: &'static str, a: i64, b: i64| async move {
        sqlx::query_scalar::<_, bool>(sql)
            .bind(a)
            .bind(b)
            .fetch_one(pool)
            .await
    };

    let not_following = !exists(
        "SELECT EXISTS(SELECT 1 FROM follows WHERE account_id=$1 AND target_account_id=$2)",
        subject.recipient_id,
        subject.sender_id,
    )
    .await?;

    let follow_created_at: Option<NaiveDateTime> = sqlx::query_scalar(
        "SELECT created_at FROM follows WHERE account_id=$1 AND target_account_id=$2",
    )
    .bind(subject.sender_id)
    .bind(subject.recipient_id)
    .fetch_optional(pool)
    .await?;
    let not_follower = follow_created_at.is_none_or(|created| {
        created > now - chrono::Duration::seconds(NEW_FOLLOWER_THRESHOLD_SECONDS)
    });

    let blocking = exists(
        "SELECT EXISTS(SELECT 1 FROM blocks WHERE account_id=$1 AND target_account_id=$2)",
        subject.recipient_id,
        subject.sender_id,
    )
    .await?;

    let muting_notifications = sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT 1 FROM mutes WHERE account_id=$1 AND target_account_id=$2 \
         AND hide_notifications = TRUE)",
    )
    .bind(subject.recipient_id)
    .bind(subject.sender_id)
    .fetch_one(pool)
    .await?;

    let override_for_sender = exists(
        "SELECT EXISTS(SELECT 1 FROM notification_permissions \
         WHERE account_id=$1 AND from_account_id=$2)",
        subject.recipient_id,
        subject.sender_id,
    )
    .await?;

    let recipient_domain_blocking = match sender.domain.as_deref() {
        Some(domain) => {
            sqlx::query_scalar::<_, bool>(
                "SELECT EXISTS(SELECT 1 FROM account_domain_blocks \
                 WHERE account_id=$1 AND domain=$2)",
            )
            .bind(subject.recipient_id)
            .bind(domain)
            .fetch_one(pool)
            .await?
        }
        None => false,
    };

    let conversation_muted = match subject
        .target_status
        .and_then(|status| status.conversation_id)
    {
        Some(conversation_id) => {
            sqlx::query_scalar::<_, bool>(
                "SELECT EXISTS(SELECT 1 FROM conversation_mutes \
                 WHERE account_id=$1 AND conversation_id=$2)",
            )
            .bind(subject.recipient_id)
            .bind(conversation_id)
            .fetch_one(pool)
            .await?
        }
        None => false,
    };

    let response_to_recipient = match subject.target_status {
        Some(status) => {
            response_to_recipient(pool, status, subject.recipient_id, subject.sender_id).await?
        }
        None => false,
    };

    let policy = load_policy(pool, subject.recipient_id).await?;

    Ok(NotifyFacts {
        notification_type: subject.notification_type.to_owned(),
        recipient_unavailable: recipient.unavailable(),
        from_self: subject.recipient_id == subject.sender_id,
        from_staff,
        recipient_domain_blocking,
        blocking,
        muting_notifications,
        conversation_muted,
        blocked_mention: subject.blocked_mention,
        override_for_sender,
        not_following,
        not_follower,
        new_account: sender.created_at
            > now - chrono::Duration::seconds(NEW_ACCOUNT_THRESHOLD_SECONDS),
        target_direct_visibility: subject.target_status.is_some_and(|status| status.direct()),
        response_to_recipient,
        silenced_option: subject.silenced_option,
        sender_silenced: sender.silenced_at.is_some(),
        from_bot: sender.bot(),
        policy,
    })
}

#[derive(Debug, Clone, sqlx::FromRow)]
struct AccountFacts {
    domain: Option<String>,
    created_at: NaiveDateTime,
    silenced_at: Option<NaiveDateTime>,
    suspended_at: Option<NaiveDateTime>,
    actor_type: Option<String>,
    role_id: Option<i64>,
    has_user: bool,
}

impl AccountFacts {
    async fn load(pool: &PgPool, id: i64) -> AppResult<Self> {
        Ok(sqlx::query_as::<_, Self>(
            "SELECT a.domain, a.created_at, a.silenced_at, a.suspended_at, a.actor_type, \
                    u.role_id, (u.id IS NOT NULL) AS has_user \
             FROM accounts a LEFT JOIN users u ON u.account_id = a.id WHERE a.id = $1",
        )
        .bind(id)
        .fetch_one(pool)
        .await?)
    }

    fn local(&self) -> bool {
        self.domain.is_none()
    }

    fn unavailable(&self) -> bool {
        self.suspended_at.is_some()
    }

    fn bot(&self) -> bool {
        matches!(self.actor_type.as_deref(), Some("Service" | "Application"))
    }
}

async fn bypass_block(
    pool: &PgPool,
    sender_role_id: Option<i64>,
    recipient_role_id: Option<i64>,
) -> AppResult<bool> {
    let Some(sender_role_id) = sender_role_id else {
        return Ok(false);
    };
    let sender = crate::models::user_role::UserRoleRow::find(pool, sender_role_id)
        .await?
        .as_role();
    let recipient = match recipient_role_id {
        Some(id) => Some(
            crate::models::user_role::UserRoleRow::find(pool, id)
                .await?
                .as_role(),
        ),
        None => None,
    };
    let everyone = crate::models::user_role::UserRoleRow::everyone(pool)
        .await?
        .as_role();
    Ok(sender.bypass_block(recipient.as_ref().or(Some(&everyone)), everyone.permissions))
}

async fn load_policy(pool: &PgPool, recipient_id: i64) -> AppResult<NotificationPolicyFacts> {
    use crate::models::notification_policy::{NotificationPolicy, Policy};

    let policy = NotificationPolicy::find_or_initialize_for_account(pool, recipient_id).await?;
    let drop = |value: Policy| value == Policy::Drop;
    let filter = |value: Policy| value == Policy::Filter;
    Ok(NotificationPolicyFacts {
        drop_not_following: drop(policy.for_not_following),
        drop_not_followers: drop(policy.for_not_followers),
        drop_new_accounts: drop(policy.for_new_accounts),
        drop_private_mentions: drop(policy.for_private_mentions),
        drop_limited_accounts: drop(policy.for_limited_accounts),
        drop_bots: drop(policy.for_bots),
        filter_not_following: filter(policy.for_not_following),
        filter_not_followers: filter(policy.for_not_followers),
        filter_new_accounts: filter(policy.for_new_accounts),
        filter_private_mentions: filter(policy.for_private_mentions),
        filter_limited_accounts: filter(policy.for_limited_accounts),
        filter_bots: filter(policy.for_bots),
    })
}

async fn response_to_recipient(
    pool: &PgPool,
    target: TargetStatus,
    recipient_id: i64,
    sender_id: i64,
) -> AppResult<bool> {
    let Some(in_reply_to_id) = target.in_reply_to_id else {
        return Ok(false);
    };
    let count: i64 = sqlx::query_scalar(
        r#"
        WITH RECURSIVE ancestors(id, in_reply_to_id, mention_id, path, depth) AS (
            SELECT s.id, s.in_reply_to_id, m.id, ARRAY[s.id], 0
            FROM statuses s
            LEFT JOIN mentions m ON m.silent = FALSE AND m.account_id = $3 AND m.status_id = s.id
            WHERE s.id = $1
          UNION ALL
            SELECT s.id, s.in_reply_to_id, m.id, ancestors.path || s.id, ancestors.depth + 1
            FROM ancestors
            JOIN statuses s ON s.id = ancestors.in_reply_to_id
            LEFT JOIN mentions m ON m.silent = FALSE AND m.account_id = $3 AND m.status_id = s.id
                 AND s.account_id = $2
            WHERE ancestors.mention_id IS NULL AND NOT s.id = ANY(path) AND ancestors.depth < $4
        )
        SELECT COUNT(*)
        FROM ancestors
        JOIN statuses s ON s.id = ancestors.id
        WHERE ancestors.mention_id IS NOT NULL AND s.account_id = $2 AND s.visibility = 3
        "#,
    )
    .bind(in_reply_to_id)
    .bind(recipient_id)
    .bind(sender_id)
    .bind(100_i32)
    .fetch_one(pool)
    .await?;
    Ok(count > 0)
}

use redis::aio::ConnectionManager;
use redis::AsyncCommands;

use crate::app::lib::inline_renderer::Renderer;
use crate::models::notification::{NewNotification, NotificationRow};

pub const NON_EMAIL_TYPES: [&str; 11] = [
    "admin.report",
    "admin.sign_up",
    "update",
    "quoted_update",
    "poll",
    "status",
    "moderation_warning",
    "severed_relationships",
    "annual_report",
    "added_to_collection",
    "collection_update",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Deliveries {
    pub notification_id: Option<i64>,
    pub add_to_conversation: Option<i64>,
    pub web_push_subscription_ids: Vec<i64>,
    pub send_email: bool,
}

pub async fn call(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    subject: &NotificationSubject<'_>,
    activity_id: i64,
    activity_type: &str,
    now: chrono::DateTime<chrono::Utc>,
) -> AppResult<Deliveries> {
    let mut deliveries = Deliveries {
        notification_id: None,
        add_to_conversation: None,
        web_push_subscription_ids: Vec::new(),
        send_email: false,
    };

    let user: Option<(i64, Option<String>)> =
        sqlx::query_as("SELECT id,locale FROM users WHERE account_id = $1 ORDER BY id ASC LIMIT 1")
            .bind(subject.recipient_id)
            .fetch_optional(pool)
            .await?;
    let Some((user_id, user_locale)) = user else {
        return Ok(deliveries);
    };

    let facts = gather_facts(pool, subject, now.naive_utc()).await?;
    if facts.drop() {
        return Ok(deliveries);
    }
    let filtered = facts.filter();

    let mut notification = NotificationRow::create(
        pool,
        NewNotification {
            account_id: subject.recipient_id,
            activity_id,
            activity_type: activity_type.to_owned(),
            filtered,
            group_key: None,
            notification_type: subject.notification_type.to_owned(),
        },
    )
    .await?;
    notification.set_group_key(pool, redis).await?;
    deliveries.notification_id = Some(notification.id);

    if !activity_exists(pool, activity_type, activity_id).await? {
        return Ok(deliveries);
    }

    if filtered {
        update_notification_request(pool, subject, &notification).await?;
        return Ok(deliveries);
    }

    let subscribed = subscribed_to_streaming_api(redis, subject.recipient_id).await?;
    if subscribed {
        let payload = crate::app::lib::inline_renderer::render_notification(
            pool,
            redis,
            renderer,
            notification.id,
            subject.recipient_id,
            None,
            now,
        )
        .await?;
        let message = crate::vendor::active_support_json::encode(&serde_json::json!({
            "event": "notification",
            "payload": payload,
        }));
        let _: usize = redis
            .publish(
                format!("timeline:{}:notifications", subject.recipient_id),
                message,
            )
            .await?;
    }

    deliveries.web_push_subscription_ids =
        pushable_subscription_ids(pool, user_id, &notification).await?;
    for subscription_id in &deliveries.web_push_subscription_ids {
        crate::app::workers::perform_async(
            redis,
            crate::app::workers::web_push_notification(),
            vec![
                serde_json::Value::from(*subscription_id),
                serde_json::Value::from(notification.id),
            ],
        )
        .await?;
    }

    if subject.notification_type == "mention" {
        if let Some(status) = subject.target_status.filter(|status| status.direct()) {
            crate::models::account_conversation::AccountConversation::add_status(
                pool,
                redis,
                subject.recipient_id,
                status.id,
            )
            .await?;
            deliveries.add_to_conversation = Some(status.id);
        }
    }

    let has_web_push: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM web_push_subscriptions WHERE user_id = $1)",
    )
    .bind(user_id)
    .fetch_one(pool)
    .await?;
    let settings = crate::models::user_settings::UserSettings::load_for_user(pool, user_id).await?;
    let always_send_emails = settings
        .get("always_send_emails")
        .ok()
        .and_then(|value| value.as_bool())
        .unwrap_or(false);
    let type_allows_email = !NON_EMAIL_TYPES.contains(&subject.notification_type)
        && settings
            .get(&format!(
                "notification_emails.{}",
                subject.notification_type
            ))
            .ok()
            .and_then(|value| value.as_bool())
            .unwrap_or(false);
    let online = subscribed || has_web_push;
    let mail_action = crate::app::workers::mail_delivery_job::NotificationAction::from_name(
        subject.notification_type,
    );
    deliveries.send_email =
        (!online || always_send_emails) && type_allows_email && mail_action.is_some();
    if let Some(action) = mail_action.filter(|_| deliveries.send_email) {
        let locale = crate::models::user::normalize_locale(user_locale.as_deref())
            .unwrap_or_else(crate::models::user::mailer_locale);
        crate::app::workers::mail_delivery_job::enqueue_native(
            redis,
            &crate::app::workers::mail_delivery_job::Payload::Notification {
                recipient_account_id: subject.recipient_id,
                notification_id: notification.id,
                action,
                locale,
            },
            Some(now + chrono::Duration::minutes(2)),
        )
        .await?;
    }

    Ok(deliveries)
}

async fn activity_exists(pool: &PgPool, activity_type: &str, activity_id: i64) -> AppResult<bool> {
    let table = match activity_type {
        "Status" => "statuses",
        "Mention" => "mentions",
        "Favourite" => "favourites",
        "Follow" => "follows",
        "FollowRequest" => "follow_requests",
        "Poll" => "polls",
        "Report" => "reports",
        "Account" => "accounts",
        "AccountWarning" => "account_warnings",
        "AccountRelationshipSeveranceEvent" => "account_relationship_severance_events",
        "GeneratedAnnualReport" => "generated_annual_reports",
        "Quote" => "quotes",
        _ => return Ok(false),
    };
    Ok(sqlx::query_scalar::<_, bool>(sqlx::AssertSqlSafe(format!(
        "SELECT EXISTS(SELECT 1 FROM {table} WHERE id = $1)"
    )))
    .bind(activity_id)
    .fetch_one(pool)
    .await?)
}

async fn subscribed_to_streaming_api(
    redis: &mut ConnectionManager,
    recipient_id: i64,
) -> AppResult<bool> {
    let a: bool = redis
        .exists(format!("subscribed:timeline:{recipient_id}"))
        .await?;
    if a {
        return Ok(true);
    }
    Ok(redis
        .exists(format!("subscribed:timeline:{recipient_id}:notifications"))
        .await?)
}

async fn update_notification_request(
    pool: &PgPool,
    subject: &NotificationSubject<'_>,
    notification: &NotificationRow,
) -> AppResult<()> {
    if !matches!(subject.notification_type, "mention" | "quote") {
        return Ok(());
    }
    let Some(status_id) = notification.target_status_id(pool).await? else {
        return Ok(());
    };
    crate::models::notification_request::NotificationRequest::upsert(
        pool,
        subject.recipient_id,
        subject.sender_id,
        status_id,
    )
    .await?;
    Ok(())
}

async fn pushable_subscription_ids(
    pool: &PgPool,
    user_id: i64,
    notification: &NotificationRow,
) -> AppResult<Vec<i64>> {
    let ids: Vec<i64> =
        sqlx::query_scalar("SELECT id FROM web_push_subscriptions WHERE user_id = $1")
            .bind(user_id)
            .fetch_all(pool)
            .await?;
    let Some(kind) = notification.resolved_type() else {
        return Ok(Vec::new());
    };
    let kind = match kind {
        crate::models::notification::NotificationType::Known(known) => known.name().to_owned(),
        crate::models::notification::NotificationType::Other(name) => name,
    };

    let mut pushable = Vec::new();
    for id in ids {
        let subscription =
            crate::models::web_push_subscription::WebPushSubscription::find(pool, id).await?;
        if subscription
            .pushable_for_notification(
                pool,
                &kind,
                notification.account_id,
                notification.from_account_id,
            )
            .await?
        {
            pushable.push(id);
        }
    }
    Ok(pushable)
}
