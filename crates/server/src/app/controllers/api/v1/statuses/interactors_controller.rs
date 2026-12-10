use axum::extract::{Path, RawQuery, State};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::Value;

use crate::app::controllers::api::v1::statuses::base_controller;
use crate::app::controllers::concerns::api::caching_concern;
use crate::app::controllers::concerns::api::pagination::{self, Params, DEFAULT_ACCOUNTS_LIMIT};
use crate::auth::OptionalCurrentUser;
use crate::error::AppResult;
use crate::models::account;
use crate::{app::serializers::ap_serializer, AppState};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Favourited,
    Reblogged,
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/api/v1/statuses/{status_id}/favourited_by",
            get(
                |state: State<AppState>,
                 user: OptionalCurrentUser,
                 path: Path<String>,
                 query: RawQuery| index(state, user, path, query, Kind::Favourited),
            ),
        )
        .route(
            "/api/v1/statuses/{status_id}/reblogged_by",
            get(
                |state: State<AppState>,
                 user: OptionalCurrentUser,
                 path: Path<String>,
                 query: RawQuery| index(state, user, path, query, Kind::Reblogged),
            ),
        )
}

pub async fn index(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    Path(status_id): Path<String>,
    RawQuery(raw): RawQuery,
    kind: Kind,
) -> AppResult<Response> {
    let viewer_account_id = user.resource_owner().map(|user| user.account_id);
    let status_id = crate::auth::parse_id(&status_id)?;
    let status = base_controller::set_status(&state, status_id, viewer_account_id).await?;
    user.require_scope(&["read", "read:accounts"])?;

    let params = Params::from_query(raw.as_deref());
    params.require_valid()?;
    let limit = params.limit(DEFAULT_ACCOUNTS_LIMIT, None);

    let mut redis = state.redis.clone();
    let mut excluded: Vec<i64> = Vec::new();
    if let Some(account_id) = viewer_account_id {
        let viewer = account::find(state.reading(), account_id).await?;
        excluded = viewer
            .excluded_from_timeline_account_ids(state.reading(), &mut redis)
            .await?;
    }

    let leading = if excluded.is_empty() { 1 } else { 2 };
    let cursor = params.cursor();
    let (table, anchor, extra) = match kind {
        Kind::Favourited => ("favourites", "favourites", ""),
        Kind::Reblogged => ("statuses", "statuses", " AND statuses.visibility IN (0,1)"),
    };
    let page = crate::models::concerns::paginable::paginate_by_max_id_on(
        &format!("{anchor}.id"),
        limit,
        cursor.max_id,
        cursor.since_id,
        leading + 1,
    );

    let owner = match kind {
        Kind::Favourited => "favourites.status_id",
        Kind::Reblogged => "statuses.reblog_of_id",
    };
    let exclusion = if excluded.is_empty() {
        String::new()
    } else {
        format!(" AND {anchor}.account_id <> ALL($1::bigint[])")
    };

    let sql = format!(
        "SELECT {anchor}.id, {anchor}.account_id FROM {table} \
         JOIN accounts ON accounts.id = {anchor}.account_id \
         WHERE {owner} = ${leading} AND accounts.suspended_at IS NULL AND accounts.requested_deletion_at IS NULL{extra}{exclusion}{}",
        page.sql
    );

    let mut query = sqlx::query_as::<_, (i64, i64)>(sqlx::AssertSqlSafe(&*sql));
    if !excluded.is_empty() {
        query = query.bind(excluded);
    }
    query = query.bind(status.id);
    for bind in &page.binds {
        query = query.bind(*bind);
    }
    let rows = query.fetch_all(state.reading()).await?;

    let renderer = crate::app::lib::inline_renderer::Renderer::shared();
    let mut documents: Vec<Value> = Vec::with_capacity(rows.len());
    let account_ids: Vec<i64> = rows.iter().map(|(_, account_id)| *account_id).collect();
    for row in account::find_by_ids(state.reading(), &account_ids).await? {
        let doc = crate::app::lib::inline_renderer::account_doc(
            state.reading(),
            &mut redis,
            renderer,
            &row,
            viewer_account_id,
        )
        .await?;
        documents.push(ap_serializer::render_rest(&doc));
    }

    let base = match kind {
        Kind::Favourited => renderer
            .routes()
            .api_v1_status_favourited_by_index_url(status.id),
        Kind::Reblogged => renderer
            .routes()
            .api_v1_status_reblogged_by_index_url(status.id),
    };
    let ids: Vec<i64> = rows.iter().map(|(id, _)| *id).collect();
    let window = pagination::window(&base, &params, &ids, limit, false);

    let mut response = (
        pagination::headers(window.next_path.as_deref(), window.prev_path.as_deref()),
        Json(Value::Array(documents)),
    )
        .into_response();
    if viewer_account_id.is_none() {
        caching_concern::cache_if_unauthenticated(&mut response);
    }
    Ok(response)
}
