use redis::aio::ConnectionManager;
use serde_json::Value;
use sqlx::PgPool;

use crate::app::lib::inline_renderer::{self, Renderer};
use crate::app::presenters::grouped_notifications_presenter as presenter;
use crate::app::serializers::ap_serializer::Doc;
use crate::app::serializers::rest_serializer as rest;
use crate::error::{AppError, AppResult};
use crate::models::account;
use crate::models::notification::NotificationType;
use crate::models::notification_group::NotificationGroup;
use crate::models::status::StatusRow;

pub fn kind_of(group: &NotificationGroup) -> AppResult<String> {
    match group.notification.resolved_type() {
        Some(NotificationType::Known(known)) => Ok(known.name().to_owned()),
        Some(NotificationType::Other(name)) => Ok(name),
        None => Err(AppError::Validation(
            "Notification type is missing".to_owned(),
        )),
    }
}

pub fn groups_for_presenter(groups: &[NotificationGroup]) -> Vec<presenter::Group> {
    groups
        .iter()
        .map(|group| presenter::Group {
            target_status: None,
            sample_accounts: group.sample_accounts.iter().map(|row| row.id).collect(),
        })
        .collect()
}

pub async fn group_doc(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    group: &NotificationGroup,
    supported_notification_types: Option<Vec<String>>,
) -> AppResult<Doc> {
    let kind = kind_of(group)?;
    let most_recent_notification_id = group
        .most_recent_notification_id
        .unwrap_or(group.notification.id);

    let pagination = group.pagination_data.as_ref().map(|data| rest::Pagination {
        min_id: data
            .min_id
            .unwrap_or(most_recent_notification_id)
            .to_string(),
        latest_notification_at: match data.latest_notification_at {
            Some(at) => Value::String(
                at.and_utc()
                    .to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
            ),
            None => Value::Null,
        },
    });

    let status_id = if rest::notification_status_type(&kind) {
        group.notification.target_status_id(pool).await?
    } else {
        None
    };

    let extras = crate::app::serializers::notification_extras::load(
        pool,
        redis,
        renderer,
        &group.notification,
        &kind,
        supported_notification_types.clone(),
        group.sample_accounts.len(),
    )
    .await?;

    Ok(rest::notification_group(&rest::NotificationGroup {
        group_key: group.group_key.clone(),
        notifications_count: group.notifications_count,
        kind,
        most_recent_notification_id,
        pagination,
        supported_notification_types,
        fallback: extras.fallback,
        event_present: extras.event_present,
        report_present: extras.report_present,
        collection_present: extras.collection_present,
        sample_account_ids: group
            .sample_accounts
            .iter()
            .map(|row| row.id.to_string())
            .collect(),
        status_id: status_id.map(|id| id.to_string()),
        report: extras.report,
        event: extras.event,
        moderation_warning: extras.moderation_warning,
        annual_report: extras.annual_report,
        collection: extras.collection,
    }))
}

pub async fn dedup_notification_group(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    groups: &[NotificationGroup],
    viewer_account_id: i64,
    expand_accounts: Option<&str>,
    supported_notification_types: Option<Vec<String>>,
) -> AppResult<Doc> {
    let presented = groups_for_presenter(groups);
    let expand_partial = presenter::partial_avatars(expand_accounts);
    let full_account_ids = presenter::accounts(&presented, expand_accounts);
    let partial_account_ids = presenter::partial_accounts(&presented, expand_accounts);

    let mut accounts = Vec::with_capacity(full_account_ids.len());
    for row in account::find_many(pool, &full_account_ids).await? {
        accounts.push(
            inline_renderer::account_doc(pool, redis, renderer, &row, Some(viewer_account_id))
                .await?,
        );
    }

    let mut partial_accounts = Vec::with_capacity(partial_account_ids.len());
    for row in account::find_many(pool, &partial_account_ids).await? {
        let associations = inline_renderer::AccountAssociations::default();
        let facts =
            inline_renderer::load_account(pool, redis, renderer, &row, &associations, None).await?;
        partial_accounts.push(rest::partial_account(&renderer.ctx, &facts));
    }

    let mut status_ids = Vec::new();
    let mut notification_groups = Vec::with_capacity(groups.len());
    for group in groups {
        let doc = group_doc(
            pool,
            redis,
            renderer,
            group,
            supported_notification_types.clone(),
        )
        .await?;
        let kind = kind_of(group)?;
        if rest::notification_status_type(&kind) {
            if let Some(id) = group.notification.target_status_id(pool).await? {
                if !status_ids.contains(&id) {
                    status_ids.push(id);
                }
            }
        }
        notification_groups.push(doc);
    }

    let now = chrono::Utc::now();
    let viewer = inline_renderer::Viewer::new(viewer_account_id, now);
    let mut statuses = Vec::with_capacity(status_ids.len());
    for row in StatusRow::find_by_ids(pool, &status_ids).await? {
        statuses.push(
            inline_renderer::status_doc_for(pool, redis, renderer, &row, false, Some(&viewer), now)
                .await?,
        );
    }

    Ok(rest::dedup_notification_group(
        &rest::DedupNotificationGroup {
            accounts,
            partial_accounts,
            expand_partial,
            statuses,
            notification_groups,
        },
    ))
}
