use axum::extract::{Path, RawQuery, State};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Map, Value};

use crate::app::controllers::concerns::api::pagination::{self, query_pairs, Params};
use crate::auth::CurrentUser;
use crate::error::{AppError, AppResult};
use crate::models::notification::{Browserable, NotificationRow};
use crate::AppState;

pub const DEFAULT_NOTIFICATIONS_LIMIT: i64 = 40;
pub const DEFAULT_NOTIFICATIONS_COUNT_LIMIT: i64 = 100;
pub const MAX_NOTIFICATIONS_COUNT_LIMIT: i64 = 1_000;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/notifications", get(index))
        .route("/api/v1/notifications/clear", post(clear))
        .route("/api/v1/notifications/unread_count", get(unread_count))
        .route("/api/v1/notifications/{id}", get(show))
        .route("/api/v1/notifications/{id}/dismiss", post(dismiss))
}

pub struct Filters {
    pub types: Vec<String>,
    pub exclude_types: Vec<String>,
    pub from_account_id: Option<i64>,
    pub include_filtered: bool,
    pub supported_types: Option<Vec<String>>,
}

pub fn filters(raw: Option<&str>) -> Filters {
    let pairs = query_pairs(raw);
    let list = |name: &str| -> Vec<String> {
        let bracketed = format!("{name}[]");
        pairs
            .iter()
            .filter(|(key, _)| key == name || *key == bracketed)
            .map(|(_, value)| value.clone())
            .collect()
    };
    let single =
        |name: &str| crate::app::controllers::concerns::api::pagination::param(&pairs, name);

    let supported = list("supported_types");
    Filters {
        types: list("types"),
        exclude_types: list("exclude_types"),
        from_account_id: single("account_id").map(crate::vendor::ruby_coerce::to_i),
        include_filtered: crate::vendor::active_model::truthy(single("include_filtered")),
        supported_types: (!supported.is_empty()).then_some(supported),
    }
}

pub fn carried(raw: Option<&str>) -> Vec<(String, String)> {
    query_pairs(raw)
        .into_iter()
        .filter(|(key, _)| {
            matches!(
                key.trim_end_matches("[]"),
                "limit"
                    | "account_id"
                    | "types"
                    | "exclude_types"
                    | "include_filtered"
                    | "supported_types"
            )
        })
        .collect()
}

pub async fn index(
    State(state): State<AppState>,
    user: CurrentUser,
    RawQuery(raw): RawQuery,
) -> AppResult<Response> {
    user.require_scope(&["read", "read:notifications"])?;

    let params = Params::from_query(raw.as_deref());
    params.require_valid()?;
    let limit = params.limit(DEFAULT_NOTIFICATIONS_LIMIT, None);
    let filters = filters(raw.as_deref());

    let types = filters.types.iter().map(String::as_str).collect::<Vec<_>>();
    let exclude_types = filters
        .exclude_types
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>();
    let rows = NotificationRow::browserable_for_account(
        state.reading(),
        user.account_id,
        Browserable {
            types: &types,
            exclude_types: &exclude_types,
            include_filtered: filters.include_filtered,
        },
        filters.from_account_id,
        limit,
        params.cursor(),
    )
    .await?;

    let renderer = crate::app::lib::inline_renderer::Renderer::shared();
    let mut redis = state.redis.clone();
    let now = chrono::Utc::now();
    let recipient = crate::app::lib::inline_renderer::Viewer::new(user.account_id, now);
    let mut documents = Vec::with_capacity(rows.len());
    for row in &rows {
        documents.push(crate::app::serializers::ap_serializer::render_rest(
            &crate::app::lib::inline_renderer::notification_doc(
                state.reading(),
                &mut redis,
                renderer,
                row,
                &recipient,
                filters.supported_types.clone(),
                now,
            )
            .await?,
        ));
    }

    let ids: Vec<i64> = rows.iter().map(|row| row.id).collect();
    let base = renderer.routes().api_v1_notifications_url();
    let carried = carried(raw.as_deref());

    let headers = if ids.is_empty() {
        axum::http::HeaderMap::new()
    } else {
        let mut next = carried.clone();
        next.push((
            "max_id".to_owned(),
            ids.last().expect("non-empty").to_string(),
        ));
        let mut prev = carried;
        prev.push((
            "min_id".to_owned(),
            ids.first().expect("non-empty").to_string(),
        ));
        pagination::headers(
            Some(&pagination::url_with(&base, &next)),
            Some(&pagination::url_with(&base, &prev)),
        )
    };

    Ok((headers, Json(Value::Array(documents))).into_response())
}

pub async fn unread_count(
    State(state): State<AppState>,
    user: CurrentUser,
    RawQuery(raw): RawQuery,
) -> AppResult<Json<Value>> {
    user.require_scope(&["read", "read:notifications"])?;

    let params = Params::from_query(raw.as_deref());
    params.require_valid()?;
    let limit = params.limit(
        DEFAULT_NOTIFICATIONS_COUNT_LIMIT,
        Some(MAX_NOTIFICATIONS_COUNT_LIMIT),
    );
    let filters = filters(raw.as_deref());

    let last_read_id = crate::models::marker::Marker::for_user_and_timelines(
        state.reading(),
        user.user_id,
        &["notifications".to_owned()],
    )
    .await?
    .into_iter()
    .next()
    .map(|marker| marker.last_read_id);

    let types = filters.types.iter().map(String::as_str).collect::<Vec<_>>();
    let exclude_types = filters
        .exclude_types
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>();
    let rows = NotificationRow::browserable_for_account(
        state.reading(),
        user.account_id,
        Browserable {
            types: &types,
            exclude_types: &exclude_types,
            include_filtered: filters.include_filtered,
        },
        filters.from_account_id,
        limit,
        crate::models::concerns::paginable::Cursor::new(None, None, last_read_id),
    )
    .await?;

    Ok(Json(json!({ "count": rows.len() })))
}

pub async fn show(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
    RawQuery(raw): RawQuery,
) -> AppResult<Json<Value>> {
    user.require_scope(&["read", "read:notifications"])?;
    let id = crate::auth::parse_id(&id)?;

    let row = set_notification(&state, user.account_id, id).await?;
    let renderer = crate::app::lib::inline_renderer::Renderer::shared();
    let mut redis = state.redis.clone();
    let now = chrono::Utc::now();
    let recipient = crate::app::lib::inline_renderer::Viewer::new(user.account_id, now);

    Ok(Json(crate::app::serializers::ap_serializer::render_rest(
        &crate::app::lib::inline_renderer::notification_doc(
            state.reading(),
            &mut redis,
            renderer,
            &row,
            &recipient,
            filters(raw.as_deref()).supported_types,
            now,
        )
        .await?,
    )))
}

pub async fn clear(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<Value>> {
    user.require_scope(&["write", "write:notifications"])?;

    sqlx::query("DELETE FROM notifications WHERE account_id = $1")
        .bind(user.account_id)
        .execute(state.writing())
        .await?;

    Ok(Json(Value::Object(Map::new())))
}

pub async fn dismiss(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    user.require_scope(&["write", "write:notifications"])?;
    let id = crate::auth::parse_id(&id)?;

    let row = NotificationRow::find(state.reading(), id).await?;
    if row.account_id != user.account_id {
        return Err(AppError::NotFound);
    }
    row.destroy(state.writing()).await?;

    Ok(Json(Value::Object(Map::new())))
}

async fn set_notification(
    state: &AppState,
    account_id: i64,
    id: i64,
) -> AppResult<NotificationRow> {
    let row = NotificationRow::find(state.reading(), id).await?;
    if row.account_id != account_id {
        return Err(AppError::NotFound);
    }
    let suspended: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM accounts WHERE id = $1 AND suspended_at IS NOT NULL)",
    )
    .bind(row.from_account_id)
    .fetch_one(state.reading())
    .await?;
    if suspended {
        return Err(AppError::NotFound);
    }
    Ok(row)
}
