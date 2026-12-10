use axum::extract::{RawQuery, State};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::Value;

use crate::app::controllers::concerns::api::pagination::{self, Params, DEFAULT_ACCOUNTS_LIMIT};
use crate::auth::CurrentUser;
use crate::error::AppResult;
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/v1/endorsements", get(index))
}

pub fn is_unlimited(params: &Params) -> bool {
    params.limit.as_deref() == Some("0")
}

pub async fn index(
    State(state): State<AppState>,
    user: CurrentUser,
    RawQuery(raw): RawQuery,
) -> AppResult<Response> {
    user.require_scope(&["read", "read:accounts"])?;

    let params = Params::from_query(raw.as_deref());
    params.require_valid()?;

    let unlimited = is_unlimited(&params);
    let limit = params.limit(DEFAULT_ACCOUNTS_LIMIT, None);

    let (sql, binds) = if unlimited {
        (
            "SELECT account_pins.id, account_pins.target_account_id FROM account_pins \
             JOIN accounts ON accounts.id = account_pins.target_account_id \
             WHERE account_pins.account_id = $1 AND accounts.suspended_at IS NULL AND accounts.requested_deletion_at IS NULL \
             ORDER BY account_pins.id DESC"
                .to_owned(),
            Vec::new(),
        )
    } else {
        let cursor = params.cursor();
        let page = crate::models::concerns::paginable::paginate_by_max_id_on(
            "account_pins.id",
            limit,
            cursor.max_id,
            cursor.since_id,
            2,
        );
        (
            format!(
                "SELECT account_pins.id, account_pins.target_account_id FROM account_pins \
                 JOIN accounts ON accounts.id = account_pins.target_account_id \
                 WHERE account_pins.account_id = $1 AND accounts.suspended_at IS NULL AND accounts.requested_deletion_at IS NULL{}",
                page.sql
            ),
            page.binds,
        )
    };

    let mut query =
        sqlx::query_as::<_, (i64, i64)>(sqlx::AssertSqlSafe(&*sql)).bind(user.account_id);
    for bind in &binds {
        query = query.bind(*bind);
    }
    let rows = query.fetch_all(state.reading()).await?;

    let renderer = crate::app::lib::inline_renderer::Renderer::shared();
    let mut redis = state.redis.clone();
    let mut documents: Vec<Value> = Vec::with_capacity(rows.len());
    for (_, target_account_id) in &rows {
        let Some(target) =
            crate::models::account::find_by_id(state.reading(), *target_account_id).await?
        else {
            continue;
        };
        let doc = crate::app::lib::inline_renderer::account_doc(
            state.reading(),
            &mut redis,
            renderer,
            &target,
            None,
        )
        .await?;
        documents.push(crate::app::serializers::ap_serializer::render_rest(&doc));
    }

    if unlimited {
        return Ok(Json(Value::Array(documents)).into_response());
    }

    let ids: Vec<i64> = rows.iter().map(|(id, _)| *id).collect();
    let window = pagination::window(
        &renderer.routes().api_v1_endorsements_url(),
        &params,
        &ids,
        limit,
        false,
    );

    Ok((
        pagination::headers(window.next_path.as_deref(), window.prev_path.as_deref()),
        Json(Value::Array(documents)),
    )
        .into_response())
}
