use axum::extract::{Path, RawQuery, Request, State};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::{json, Value};

use crate::app::controllers::concerns::api::pagination::{self, Params, DEFAULT_ACCOUNTS_LIMIT};
use crate::auth::CurrentUser;
use crate::error::AppResult;
use crate::models::list::List;
use crate::vendor::action_controller::Parameters;
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new().route(
        "/api/v1/lists/{list_id}/accounts",
        get(show).post(create).delete(destroy),
    )
}

pub async fn show(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(list_id): Path<String>,
    RawQuery(raw): RawQuery,
) -> AppResult<Response> {
    user.require_scope(&["read", "read:lists"])?;
    let list_id = crate::auth::parse_id(&list_id)?;

    let list = List::find_for_account(state.reading(), user.account_id, list_id).await?;
    let params = Params::from_query(raw.as_deref());
    params.require_valid()?;

    let unlimited = params.limit.as_deref() == Some("0");
    let limit = params.limit(DEFAULT_ACCOUNTS_LIMIT, None);

    let (sql, binds) = if unlimited {
        (
            "SELECT list_accounts.id, list_accounts.account_id FROM list_accounts \
             JOIN accounts ON accounts.id = list_accounts.account_id \
             WHERE list_accounts.list_id = $1 AND accounts.suspended_at IS NULL AND accounts.requested_deletion_at IS NULL"
                .to_owned(),
            Vec::new(),
        )
    } else {
        let cursor = params.cursor();
        let page = crate::models::concerns::paginable::paginate_by_max_id_on(
            "list_accounts.id",
            limit,
            cursor.max_id,
            cursor.since_id,
            2,
        );
        (
            format!(
                "SELECT list_accounts.id, list_accounts.account_id FROM list_accounts \
                 JOIN accounts ON accounts.id = list_accounts.account_id \
                 WHERE list_accounts.list_id = $1 AND accounts.suspended_at IS NULL AND accounts.requested_deletion_at IS NULL{}",
                page.sql
            ),
            page.binds,
        )
    };

    let mut query = sqlx::query_as::<_, (i64, i64)>(sqlx::AssertSqlSafe(&*sql)).bind(list.id);
    for bind in &binds {
        query = query.bind(*bind);
    }
    let rows = query.fetch_all(state.reading()).await?;

    let renderer = &state.runtime.renderer;
    let mut redis = state.redis.clone();
    let mut documents: Vec<Value> = Vec::with_capacity(rows.len());
    for (_, account_id) in &rows {
        let Some(account) =
            crate::models::account::find_by_id(state.reading(), *account_id).await?
        else {
            continue;
        };
        let doc = crate::app::lib::inline_renderer::account_doc(
            state.reading(),
            &mut redis,
            renderer,
            &account,
            None,
        )
        .await?;
        documents.push(crate::app::serializers::ap_serializer::render_rest(&doc));
    }

    if unlimited {
        return Ok(Json(Value::Array(documents)).into_response());
    }

    let ids: Vec<i64> = rows.iter().map(|(id, _)| *id).collect();
    let base = renderer.ctx.routes.api_v1_list_accounts_url(list.id);
    let window = pagination::window(&base, &params, &ids, limit, false);

    Ok((
        pagination::headers(window.next_path.as_deref(), window.prev_path.as_deref()),
        Json(Value::Array(documents)),
    )
        .into_response())
}

pub async fn create(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(list_id): Path<String>,
    request: Request,
) -> AppResult<Json<Value>> {
    user.require_scope(&["write", "write:lists"])?;
    let list_id = crate::auth::parse_id(&list_id)?;

    let list = List::find_for_account(state.writing(), user.account_id, list_id).await?;
    let params = Parameters::from_request(request).await?;
    let account_ids = requested_account_ids(&params);

    let found: Vec<i64> = sqlx::query_scalar("SELECT id FROM accounts WHERE id = ANY($1)")
        .bind(&account_ids)
        .fetch_all(state.reading())
        .await?;
    if found.len() != account_ids.len() {
        return Err(crate::error::AppError::NotFound);
    }

    let mut redis = state.redis.clone();
    crate::app::services::add_accounts_to_list_service::call(
        state.writing(),
        &mut redis,
        &list,
        &account_ids,
    )
    .await?;

    Ok(Json(json!({})))
}

pub async fn destroy(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(list_id): Path<String>,
    request: Request,
) -> AppResult<Json<Value>> {
    user.require_scope(&["write", "write:lists"])?;
    let list_id = crate::auth::parse_id(&list_id)?;

    let list = List::find_for_account(state.writing(), user.account_id, list_id).await?;
    let params = Parameters::from_request(request).await?;
    let account_ids = requested_account_ids(&params);

    let existing: Vec<i64> =
        sqlx::query_scalar("SELECT id FROM accounts WHERE id = ANY($1) ORDER BY id ASC")
            .bind(&account_ids)
            .fetch_all(state.reading())
            .await?;

    let mut redis = state.redis.clone();
    crate::app::services::remove_accounts_from_list_service::call(
        state.writing(),
        &mut redis,
        &list,
        &existing,
    )
    .await?;

    Ok(Json(json!({})))
}

fn requested_account_ids(params: &Parameters) -> Vec<i64> {
    params
        .array("account_ids")
        .iter()
        .map(|value| crate::vendor::ruby_coerce::to_i(value))
        .collect()
}
