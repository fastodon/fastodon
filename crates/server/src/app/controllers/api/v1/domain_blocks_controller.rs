use axum::extract::{RawQuery, Request, State};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::{json, Value};

use crate::app::controllers::concerns::api::pagination::{self, Params};
use crate::auth::CurrentUser;
use crate::error::AppResult;
use crate::vendor::action_controller::Parameters;
use crate::AppState;

pub const BLOCK_LIMIT: i64 = 100;

pub fn routes() -> Router<AppState> {
    Router::new().route(
        "/api/v1/domain_blocks",
        get(show).post(create).delete(destroy),
    )
}

pub async fn show(
    State(state): State<AppState>,
    user: CurrentUser,
    RawQuery(raw): RawQuery,
) -> AppResult<Response> {
    user.require_scope(&["follow", "read", "read:blocks"])?;

    let params = Params::from_query(raw.as_deref());
    params.require_valid()?;

    let limit = params.limit(BLOCK_LIMIT, None);
    let cursor = params.cursor();
    let page = crate::models::concerns::paginable::paginate_by_max_id_on(
        "account_domain_blocks.id",
        limit,
        cursor.max_id,
        cursor.since_id,
        2,
    );

    let sql = format!(
        "SELECT account_domain_blocks.id, account_domain_blocks.domain \
         FROM account_domain_blocks WHERE account_domain_blocks.account_id = $1{}",
        page.sql
    );
    let mut query =
        sqlx::query_as::<_, (i64, String)>(sqlx::AssertSqlSafe(&*sql)).bind(user.account_id);
    for bind in &page.binds {
        query = query.bind(*bind);
    }
    let rows = query.fetch_all(state.reading()).await?;

    let domains: Vec<Value> = rows
        .iter()
        .map(|(_, domain)| Value::String(domain.clone()))
        .collect();
    let ids: Vec<i64> = rows.iter().map(|(id, _)| *id).collect();
    let base = state.runtime.renderer.ctx.routes.api_v1_domain_blocks_url();
    let window = pagination::window(&base, &params, &ids, limit, false);

    Ok((
        pagination::headers(window.next_path.as_deref(), window.prev_path.as_deref()),
        Json(Value::Array(domains)),
    )
        .into_response())
}

pub async fn create(
    State(state): State<AppState>,
    user: CurrentUser,
    request: Request,
) -> AppResult<Json<Value>> {
    user.require_scope(&["follow", "write", "write:blocks"])?;

    let account = crate::models::account::find(state.writing(), user.account_id).await?;
    let params = Parameters::from_request(request).await?;
    let domain = params.string("domain").unwrap_or_default();
    let mut redis = state.redis.clone();
    account
        .block_domain(state.writing(), &mut redis, &domain)
        .await?;

    crate::app::workers::perform_async(
        &mut redis,
        crate::app::workers::after_account_domain_block(),
        vec![Value::from(user.account_id), Value::String(domain)],
    )
    .await?;

    Ok(Json(json!({})))
}

pub async fn destroy(
    State(state): State<AppState>,
    user: CurrentUser,
    request: Request,
) -> AppResult<Json<Value>> {
    user.require_scope(&["follow", "write", "write:blocks"])?;

    let account = crate::models::account::find(state.writing(), user.account_id).await?;
    let params = Parameters::from_request(request).await?;
    let domain = params.string("domain").unwrap_or_default();
    let mut redis = state.redis.clone();
    account
        .unblock_domain(state.writing(), &mut redis, &domain)
        .await?;

    Ok(Json(json!({})))
}
