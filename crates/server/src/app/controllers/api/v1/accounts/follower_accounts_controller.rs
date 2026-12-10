use axum::extract::{Path, RawQuery, State};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::Value;

use crate::app::controllers::concerns::api::caching_concern;
use crate::app::controllers::concerns::api::pagination::{self, Params, DEFAULT_ACCOUNTS_LIMIT};
use crate::auth::OptionalCurrentUser;
use crate::error::AppResult;
use crate::models::account;
use crate::{app::serializers::ap_serializer, AppState};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Followers,
    Following,
}

impl Direction {
    fn anchor_column(self) -> &'static str {
        match self {
            Direction::Followers => "follows.account_id",
            Direction::Following => "follows.target_account_id",
        }
    }

    fn owner_column(self) -> &'static str {
        match self {
            Direction::Followers => "follows.target_account_id",
            Direction::Following => "follows.account_id",
        }
    }
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/api/v1/accounts/{account_id}/followers",
            get(
                |state: State<AppState>,
                 user: OptionalCurrentUser,
                 path: Path<String>,
                 query: RawQuery| {
                    index(state, user, path, query, Direction::Followers)
                },
            ),
        )
        .route(
            "/api/v1/accounts/{account_id}/following",
            get(
                |state: State<AppState>,
                 user: OptionalCurrentUser,
                 path: Path<String>,
                 query: RawQuery| {
                    index(state, user, path, query, Direction::Following)
                },
            ),
        )
}

pub async fn index(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    Path(account_id): Path<String>,
    RawQuery(raw): RawQuery,
    direction: Direction,
) -> AppResult<Response> {
    user.require_scope(&["read", "read:accounts"])?;
    let viewer_account_id = user.resource_owner().map(|user| user.account_id);
    let account_id = crate::auth::parse_id(&account_id)?;

    let target = account::find_available(state.reading(), account_id).await?;

    let params = Params::from_query(raw.as_deref());
    params.require_valid()?;
    let limit = params.limit(DEFAULT_ACCOUNTS_LIMIT, None);

    let mut redis = state.redis.clone();
    let rows = if hide_results(&state, &target, viewer_account_id).await? {
        Vec::new()
    } else {
        load_accounts(
            &state,
            &mut redis,
            &target,
            viewer_account_id,
            direction,
            &params,
            limit,
        )
        .await?
    };

    let renderer = crate::app::lib::inline_renderer::Renderer::shared();
    let mut documents: Vec<Value> = Vec::with_capacity(rows.len());
    let account_ids: Vec<i64> = rows.iter().map(|(_, follower_id)| *follower_id).collect();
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

    let base = match direction {
        Direction::Followers => renderer.routes().api_v1_account_followers_url(target.id),
        Direction::Following => renderer
            .routes()
            .api_v1_account_following_index_url(target.id),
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

async fn hide_results(
    state: &AppState,
    target: &account::AccountRow,
    viewer_account_id: Option<i64>,
) -> AppResult<bool> {
    if target.suspended_at.is_some() && !target.is_instance_actor() {
        return Ok(true);
    }
    let hides = match viewer_account_id {
        Some(viewer) if viewer == target.id => false,
        _ => target.hide_collections.unwrap_or(false),
    };
    if hides {
        return Ok(true);
    }
    let Some(viewer) = viewer_account_id else {
        return Ok(false);
    };
    Ok(sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT 1 FROM blocks WHERE account_id=$1 AND target_account_id=$2)",
    )
    .bind(target.id)
    .bind(viewer)
    .fetch_one(state.reading())
    .await?)
}

async fn load_accounts(
    state: &AppState,
    redis: &mut redis::aio::ConnectionManager,
    target: &account::AccountRow,
    viewer_account_id: Option<i64>,
    direction: Direction,
    params: &Params,
    limit: i64,
) -> AppResult<Vec<(i64, i64)>> {
    let mut excluded: Vec<i64> = Vec::new();
    if let Some(viewer) = viewer_account_id {
        if viewer != target.id {
            let viewer_row = account::find(state.reading(), viewer).await?;
            excluded = viewer_row
                .excluded_from_timeline_account_ids(state.reading(), redis)
                .await?;
        }
    }

    let leading = if excluded.is_empty() { 1 } else { 2 };
    let cursor = params.cursor();
    let page = crate::models::concerns::paginable::paginate_by_max_id_on(
        "follows.id",
        limit,
        cursor.max_id,
        cursor.since_id,
        leading + 1,
    );

    let exclusion = if excluded.is_empty() {
        String::new()
    } else {
        format!(" AND {} <> ALL($1::bigint[])", direction.anchor_column())
    };

    let sql = format!(
        "SELECT follows.id, {anchor} FROM follows \
         WHERE {owner} = ${leading}{exclusion}{page}",
        anchor = direction.anchor_column(),
        owner = direction.owner_column(),
        exclusion = exclusion,
        page = page.sql,
    );

    let mut query = sqlx::query_as::<_, (i64, i64)>(sqlx::AssertSqlSafe(&*sql));
    if !excluded.is_empty() {
        query = query.bind(excluded);
    }
    query = query.bind(target.id);
    for bind in &page.binds {
        query = query.bind(*bind);
    }
    Ok(query.fetch_all(state.reading()).await?)
}
