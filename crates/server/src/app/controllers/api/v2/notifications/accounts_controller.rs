use axum::extract::{Path, RawQuery, State};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::Value;

use crate::app::controllers::concerns::api::pagination::{self, Params, DEFAULT_ACCOUNTS_LIMIT};
use crate::auth::CurrentUser;
use crate::error::AppResult;
use crate::models::notification::{NotificationRow, ROW_COLUMNS};
use crate::{app::lib::inline_renderer, app::serializers::ap_serializer, AppState};

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/v2/notifications/{group_key}/accounts", get(index))
}

pub async fn index(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(group_key): Path<String>,
    RawQuery(raw): RawQuery,
) -> AppResult<Response> {
    user.require_scope(&["read", "read:notifications"])?;
    user.require_user()?;

    let params = Params::from_query(raw.as_deref());
    params.require_valid()?;
    let limit = params.limit(DEFAULT_ACCOUNTS_LIMIT, None);
    let cursor = params.cursor();

    let mut query = sqlx::QueryBuilder::<sqlx::Postgres>::new(format!(
        "SELECT {ROW_COLUMNS} FROM notifications \
         JOIN accounts ON accounts.id = notifications.from_account_id \
         WHERE notifications.account_id = "
    ));
    query
        .push_bind(user.account_id)
        .push(" AND accounts.suspended_at IS NULL AND accounts.requested_deletion_at IS NULL AND notifications.group_key = ")
        .push_bind(&group_key);
    if let Some(max_id) = cursor.max_id {
        query.push(" AND notifications.id < ").push_bind(max_id);
    }
    if let Some(since_id) = cursor.since_id {
        query.push(" AND notifications.id > ").push_bind(since_id);
    }
    query
        .push(" ORDER BY notifications.id DESC LIMIT ")
        .push_bind(limit);

    let rows: Vec<NotificationRow> = query.build_query_as().fetch_all(state.reading()).await?;

    let mut redis = state.redis.clone();
    let account_ids: Vec<i64> = rows.iter().map(|row| row.from_account_id).collect();
    let mut documents = Vec::with_capacity(rows.len());
    for account in crate::models::account::find_many(state.reading(), &account_ids).await? {
        documents.push(ap_serializer::render_rest(
            &inline_renderer::account_doc(
                state.reading(),
                &mut redis,
                &state.runtime.renderer,
                &account,
                Some(user.account_id),
            )
            .await?,
        ));
    }

    let ids: Vec<i64> = rows.iter().map(|row| row.id).collect();
    let base = state
        .runtime
        .renderer
        .ctx
        .routes
        .api_v2_notification_accounts_url(&group_key);
    let window = pagination::window(&base, &params, &ids, limit, true);

    Ok((
        pagination::headers(window.next_path.as_deref(), window.prev_path.as_deref()),
        Json(Value::Array(documents)),
    )
        .into_response())
}
