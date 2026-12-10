use crate::vendor::ruby_json::truthy;
use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::lib::inline_renderer::Renderer;
use crate::app::services::notify_service::{self, Deliveries, NotificationSubject, TargetStatus};
use crate::error::AppResult;
use crate::models::notification::{self, KnownType, NotificationType};

pub fn replaces_existing(notification_type: &NotificationType) -> bool {
    matches!(
        notification_type,
        NotificationType::Known(KnownType::Update)
            | NotificationType::Known(KnownType::QuotedUpdate)
            | NotificationType::Known(KnownType::CollectionUpdate)
    )
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Arguments {
    pub silenced: bool,
    pub blocked_mention: bool,
}

impl Arguments {
    pub fn from_options(options: Option<&serde_json::Value>) -> Self {
        let Some(options) = options.and_then(serde_json::Value::as_object) else {
            return Self::default();
        };
        let flag = |name: &str| options.get(name).is_some_and(truthy);
        Self {
            silenced: flag("silenced"),
            blocked_mention: flag("blocked_mention"),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Activity<'a> {
    pub id: i64,
    pub class_name: &'a str,
    pub declared_type: Option<&'a str>,
}

pub async fn perform(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    receiver_account_id: i64,
    activity: Activity<'_>,
    arguments: Arguments,
    now: chrono::DateTime<chrono::Utc>,
) -> AppResult<Option<Deliveries>> {
    let Activity {
        id: activity_id,
        class_name: activity_class_name,
        declared_type,
    } = activity;
    if crate::models::account::find_by_id(pool, receiver_account_id)
        .await?
        .is_none()
        || !notification::activity_exists(pool, activity_class_name, activity_id).await?
    {
        return Ok(None);
    }

    let stored_type = declared_type
        .map(str::to_owned)
        .unwrap_or_else(|| crate::app::lib::activitypub::underscore(activity_class_name));
    let Some(resolved) = notification::resolve_type(Some(&stored_type), Some(activity_class_name))
    else {
        return Ok(None);
    };

    if replaces_existing(&resolved) {
        sqlx::query(
            "DELETE FROM notifications \
             WHERE account_id = $1 AND activity_type = $2 AND activity_id = $3 AND type = $4",
        )
        .bind(receiver_account_id)
        .bind(activity_class_name)
        .bind(activity_id)
        .bind(&stored_type)
        .execute(pool)
        .await?;
    } else {
        let exists: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM notifications \
             WHERE account_id = $1 AND activity_type = $2 AND activity_id = $3 AND type = $4)",
        )
        .bind(receiver_account_id)
        .bind(activity_class_name)
        .bind(activity_id)
        .bind(&stored_type)
        .fetch_one(pool)
        .await?;
        if exists {
            return Ok(None);
        }
    }

    let Some(sender_id) = notification::resolve_from_account_id(
        pool,
        activity_class_name,
        activity_id,
        Some(&resolved),
        Some(receiver_account_id),
    )
    .await?
    else {
        return Ok(None);
    };

    let target_status =
        match notification::resolve_target_status_id(pool, &resolved, activity_id).await? {
            Some(status_id) => target_status_facts(pool, status_id).await?,
            None => None,
        };

    let deliveries = notify_service::call(
        pool,
        redis,
        renderer,
        &NotificationSubject {
            notification_type: &stored_type,
            recipient_id: receiver_account_id,
            sender_id,
            target_status,
            silenced_option: arguments.silenced,
            blocked_mention: arguments.blocked_mention,
        },
        activity_id,
        activity_class_name,
        now,
    )
    .await?;

    Ok(Some(deliveries))
}

pub async fn target_status_facts(pool: &PgPool, status_id: i64) -> AppResult<Option<TargetStatus>> {
    let row: Option<(i64, i32, Option<i64>, Option<i64>)> = sqlx::query_as(
        "SELECT id, visibility, in_reply_to_id, conversation_id FROM statuses WHERE id = $1",
    )
    .bind(status_id)
    .fetch_optional(pool)
    .await?;
    Ok(row.map(
        |(id, visibility, in_reply_to_id, conversation_id)| TargetStatus {
            id,
            visibility,
            in_reply_to_id,
            conversation_id,
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_three_update_types_replace_an_existing_notification() {
        for name in ["update", "quoted_update", "collection_update"] {
            let resolved = notification::resolve_type(Some(name), None).expect("known type");
            assert!(replaces_existing(&resolved), "{name} should replace");
        }
        for name in ["mention", "favourite", "reblog", "follow", "poll"] {
            let resolved = notification::resolve_type(Some(name), None).expect("known type");
            assert!(!replaces_existing(&resolved), "{name} should not replace");
        }
    }
}
