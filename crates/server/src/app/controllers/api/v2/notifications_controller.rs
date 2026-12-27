use axum::extract::{Path, RawQuery, State};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::json;

use crate::app::controllers::concerns::api::pagination::{self, query_pairs, Params};
use crate::app::serializers::grouped_notifications_hydrate as hydrate;
use crate::auth::CurrentUser;
use crate::error::{AppError, AppResult};
use crate::models::notification::{Browserable, GroupPage, NotificationRow};
use crate::models::notification_group::{NotificationGroup, PaginationRange};
use crate::AppState;

pub const DEFAULT_NOTIFICATIONS_LIMIT: i64 = 40;
pub const DEFAULT_NOTIFICATIONS_COUNT_LIMIT: i64 = 100;
pub const MAX_NOTIFICATIONS_COUNT_LIMIT: i64 = 1_000;

pub const PAGINATION_PARAMS: [&str; 6] = [
    "limit",
    "include_filtered",
    "types",
    "exclude_types",
    "grouped_types",
    "supported_types",
];

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v2/notifications", get(index))
        .route("/api/v2/notifications/unread_count", get(unread_count))
        .route("/api/v2/notifications/clear", post(clear))
        .route("/api/v2/notifications/{group_key}", get(show))
        .route("/api/v2/notifications/{group_key}/dismiss", post(dismiss))
}

fn expand_accounts_param(raw: Option<&str>) -> AppResult<Option<String>> {
    let value =
        crate::app::controllers::concerns::api::pagination::query_param(raw, "expand_accounts");
    match value.as_deref() {
        None | Some("full") => Ok(Some("full".to_owned())),
        Some("partial_avatars") => Ok(Some("partial_avatars".to_owned())),
        Some(other) => Err(AppError::InvalidParameter(format!(
            "Invalid value for 'expand_accounts': '{other}', allowed values are 'full' and 'partial_avatars'"
        ))),
    }
}

fn supported_types(raw: Option<&str>) -> Option<Vec<String>> {
    let values = crate::app::controllers::concerns::api::pagination::list_param(
        &query_pairs(raw),
        "supported_types",
    );
    (!values.is_empty()).then_some(values)
}

fn browserable_of(raw: Option<&str>) -> (Vec<String>, Vec<String>, bool) {
    let types =
        crate::app::controllers::concerns::api::pagination::list_param(&query_pairs(raw), "types");
    let exclude_types = crate::app::controllers::concerns::api::pagination::list_param(
        &query_pairs(raw),
        "exclude_types",
    );
    let include_filtered = crate::vendor::active_model::truthy(
        crate::app::controllers::concerns::api::pagination::query_param(raw, "include_filtered")
            .as_deref(),
    );
    (types, exclude_types, include_filtered)
}

pub async fn index(
    State(state): State<AppState>,
    user: CurrentUser,
    RawQuery(raw): RawQuery,
) -> AppResult<Response> {
    user.require_scope(&["read", "read:notifications"])?;
    user.require_user()?;

    let params = Params::from_query(raw.as_deref());
    params.require_valid()?;
    let limit = params.limit(DEFAULT_NOTIFICATIONS_LIMIT, None);
    let cursor = params.cursor();
    let expand_accounts = expand_accounts_param(raw.as_deref())?;

    let (types, exclude_types, include_filtered) = browserable_of(raw.as_deref());
    let type_refs: Vec<&str> = types.iter().map(String::as_str).collect();
    let exclude_refs: Vec<&str> = exclude_types.iter().map(String::as_str).collect();
    let grouped = crate::app::controllers::concerns::api::pagination::list_param(
        &query_pairs(raw.as_deref()),
        "grouped_types",
    );
    let grouped_refs: Vec<&str> = grouped.iter().map(String::as_str).collect();
    let grouped_types = (!grouped_refs.is_empty()).then_some(grouped_refs.as_slice());

    let ascending = cursor.is_min_id_paged();
    let mut notifications = crate::models::notification::paginate_groups_browserable(
        state.reading(),
        user.account_id,
        GroupPage {
            limit,
            ascending,
            max_id: cursor.max_id,
            lower_id: if ascending {
                cursor.min_id
            } else {
                cursor.since_id
            },
        },
        grouped_types,
        Browserable {
            types: &type_refs,
            exclude_types: &exclude_refs,
            include_filtered,
        },
    )
    .await?;
    if ascending {
        notifications.reverse();
    }

    let pagination_range = pagination_range(&notifications, limit, &cursor);
    let groups = NotificationGroup::from_notifications(
        state.reading(),
        &notifications,
        pagination_range,
        grouped_types,
    )
    .await?;

    let mut redis = state.redis.clone();
    let doc = hydrate::dedup_notification_group(
        state.reading(),
        &mut redis,
        &state.runtime.renderer,
        &groups,
        user.account_id,
        expand_accounts.as_deref(),
        supported_types(raw.as_deref()),
    )
    .await?;

    let ids: Vec<i64> = notifications.iter().map(|row| row.id).collect();
    let base = state.runtime.renderer.ctx.routes.api_v2_notifications_url();
    let carried: Vec<(String, String)> = query_pairs(raw.as_deref())
        .into_iter()
        .filter(|(key, _)| {
            PAGINATION_PARAMS.contains(&key.as_str())
                || PAGINATION_PARAMS.contains(&key.trim_end_matches("[]"))
        })
        .collect();
    let window = pagination::window_with(&base, &carried, &ids, i64::MAX, true);

    Ok((
        window.headers(),
        Json(crate::app::serializers::ap_serializer::render_rest(&doc)),
    )
        .into_response())
}

fn pagination_range(
    notifications: &[NotificationRow],
    limit: i64,
    cursor: &crate::models::concerns::paginable::Cursor,
) -> Option<PaginationRange> {
    let first = notifications.first()?;
    let last = notifications.last()?;

    let incomplete = (notifications.len() as i64) < limit;
    if !incomplete {
        return Some(PaginationRange {
            begin: Some(last.id),
            end: Some(first.id),
            exclude_end: false,
        });
    }

    if cursor.min_id.is_some() {
        Some(PaginationRange {
            begin: Some(last.id),
            end: cursor.max_id,
            exclude_end: true,
        })
    } else {
        Some(PaginationRange {
            begin: cursor.since_id.map(|since| since + 1),
            end: Some(first.id),
            exclude_end: false,
        })
    }
}

pub async fn unread_count(
    State(state): State<AppState>,
    user: CurrentUser,
    RawQuery(raw): RawQuery,
) -> AppResult<Response> {
    user.require_scope(&["read", "read:notifications"])?;
    user.require_user()?;

    let params = Params::from_query(raw.as_deref());
    let limit = params.limit(
        DEFAULT_NOTIFICATIONS_COUNT_LIMIT,
        Some(MAX_NOTIFICATIONS_COUNT_LIMIT),
    );

    let last_read_id: Option<i64> = sqlx::query_scalar(
        "SELECT last_read_id FROM markers WHERE user_id = $1 AND timeline = 'notifications'",
    )
    .bind(user.user_id)
    .fetch_optional(state.reading())
    .await?;

    let (types, exclude_types, include_filtered) = browserable_of(raw.as_deref());
    let type_refs: Vec<&str> = types.iter().map(String::as_str).collect();
    let exclude_refs: Vec<&str> = exclude_types.iter().map(String::as_str).collect();
    let grouped = crate::app::controllers::concerns::api::pagination::list_param(
        &query_pairs(raw.as_deref()),
        "grouped_types",
    );
    let grouped_refs: Vec<&str> = grouped.iter().map(String::as_str).collect();
    let grouped_types = (!grouped_refs.is_empty()).then_some(grouped_refs.as_slice());

    let count = crate::models::notification::count_groups_browserable(
        state.reading(),
        user.account_id,
        GroupPage {
            limit,
            ascending: true,
            max_id: None,
            lower_id: last_read_id,
        },
        grouped_types,
        Browserable {
            types: &type_refs,
            exclude_types: &exclude_refs,
            include_filtered,
        },
    )
    .await?;

    Ok(Json(json!({ "count": count })).into_response())
}

pub async fn show(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(group_key): Path<String>,
    RawQuery(raw): RawQuery,
) -> AppResult<Response> {
    user.require_scope(&["read", "read:notifications"])?;
    user.require_user()?;

    let row: Option<NotificationRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {} FROM notifications \
         JOIN accounts ON accounts.id = notifications.from_account_id \
         WHERE notifications.account_id = $1 AND {} \
           AND accounts.suspended_at IS NULL AND accounts.requested_deletion_at IS NULL LIMIT 1",
        crate::models::notification::QUALIFIED_ROW_COLUMNS,
        crate::models::notification::BY_GROUP_KEY,
    )))
    .bind(user.account_id)
    .bind(&group_key)
    .bind(crate::models::notification::ungrouped_id(&group_key))
    .fetch_optional(state.reading())
    .await?;
    let row = row.ok_or(AppError::NotFound)?;

    let groups = NotificationGroup::from_notifications(state.reading(), &[row], None, None).await?;

    let mut redis = state.redis.clone();
    let doc = hydrate::dedup_notification_group(
        state.reading(),
        &mut redis,
        &state.runtime.renderer,
        &groups,
        user.account_id,
        None,
        supported_types(raw.as_deref()),
    )
    .await?;

    Ok(Json(crate::app::serializers::ap_serializer::render_rest(&doc)).into_response())
}

pub async fn clear(State(state): State<AppState>, user: CurrentUser) -> AppResult<Response> {
    user.require_scope(&["write", "write:notifications"])?;
    user.require_user()?;

    sqlx::query("DELETE FROM notifications WHERE account_id = $1")
        .bind(user.account_id)
        .execute(state.writing())
        .await?;

    Ok(Json(json!({})).into_response())
}

pub async fn dismiss(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(group_key): Path<String>,
) -> AppResult<Response> {
    user.require_scope(&["write", "write:notifications"])?;
    user.require_user()?;

    // `by_group_key(...).destroy_all`
    let rows: Vec<NotificationRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {} FROM notifications WHERE notifications.account_id = $1 AND {}",
        crate::models::notification::ROW_COLUMNS,
        crate::models::notification::BY_GROUP_KEY,
    )))
    .bind(user.account_id)
    .bind(&group_key)
    .bind(crate::models::notification::ungrouped_id(&group_key))
    .fetch_all(state.writing())
    .await?;
    for row in rows {
        row.destroy(state.writing()).await?;
    }

    Ok(Json(json!({})).into_response())
}
