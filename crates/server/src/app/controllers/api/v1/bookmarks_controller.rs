use axum::extract::{RawQuery, State};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::Value;

use crate::app::controllers::concerns::api::pagination::{self, Params, DEFAULT_STATUSES_LIMIT};
use crate::auth::CurrentUser;
use crate::error::AppResult;
use crate::models::status::StatusRow;
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/bookmarks", get(index))
        .route("/api/v1/favourites", get(favourites))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Bookmark,
    Favourite,
}

impl Kind {
    fn table(self) -> &'static str {
        match self {
            Kind::Bookmark => "bookmarks",
            Kind::Favourite => "favourites",
        }
    }
}

pub async fn index(
    State(state): State<AppState>,
    user: CurrentUser,
    RawQuery(raw): RawQuery,
) -> AppResult<Response> {
    user.require_scope(&["read", "read:bookmarks"])?;
    render(&state, &user, raw.as_deref(), Kind::Bookmark).await
}

pub async fn favourites(
    State(state): State<AppState>,
    user: CurrentUser,
    RawQuery(raw): RawQuery,
) -> AppResult<Response> {
    user.require_scope(&["read", "read:favourites"])?;
    render(&state, &user, raw.as_deref(), Kind::Favourite).await
}

async fn render(
    state: &AppState,
    user: &CurrentUser,
    raw: Option<&str>,
    kind: Kind,
) -> AppResult<Response> {
    let params = Params::from_query(raw);
    params.require_valid()?;

    let limit = params.limit(DEFAULT_STATUSES_LIMIT, None);
    let table = kind.table();
    let page = crate::models::concerns::paginable::to_a_paginated_by_id_on(
        &format!("{table}.id"),
        limit,
        params.cursor(),
        2,
    );

    let sql = format!(
        "SELECT {table}.id, {table}.status_id FROM {table} \
         JOIN statuses ON statuses.id = {table}.status_id \
         WHERE {table}.account_id = $1{}",
        page.sql
    );

    let mut query =
        sqlx::query_as::<_, (i64, i64)>(sqlx::AssertSqlSafe(&*sql)).bind(user.account_id);
    for bind in &page.binds {
        query = query.bind(*bind);
    }
    let mut rows = query.fetch_all(state.reading()).await?;
    if page.reverse_after_fetch {
        rows.reverse();
    }

    let renderer = crate::app::lib::inline_renderer::Renderer::shared();
    let mut redis = state.redis.clone();
    let now = chrono::Utc::now();
    let viewer = crate::app::lib::inline_renderer::Viewer::new(user.account_id, now);
    let mut documents: Vec<Value> = Vec::with_capacity(rows.len());

    let status_ids: Vec<i64> = rows.iter().map(|(_, status_id)| *status_id).collect();
    for status in StatusRow::find_by_ids(state.reading(), &status_ids).await? {
        let doc = crate::app::lib::inline_renderer::status_doc_for(
            state.reading(),
            &mut redis,
            renderer,
            &status,
            false,
            Some(&viewer),
            now,
        )
        .await?;
        documents.push(crate::app::serializers::ap_serializer::render_rest(&doc));
    }

    let ids: Vec<i64> = rows.iter().map(|(id, _)| *id).collect();
    let base = match kind {
        Kind::Bookmark => renderer.routes().api_v1_bookmarks_url(),
        Kind::Favourite => renderer.routes().api_v1_favourites_url(),
    };
    let window = pagination::window(&base, &params, &ids, limit, true);

    Ok((
        pagination::headers(window.next_path.as_deref(), window.prev_path.as_deref()),
        Json(Value::Array(documents)),
    )
        .into_response())
}
