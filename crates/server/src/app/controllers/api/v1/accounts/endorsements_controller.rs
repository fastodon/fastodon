use axum::extract::{Path, RawQuery, State};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::Value;

use crate::app::controllers::concerns::api::caching_concern;
use crate::app::controllers::concerns::api::pagination::{self, Params, DEFAULT_ACCOUNTS_LIMIT};
use crate::auth::{CurrentUser, OptionalCurrentUser};
use crate::error::{AppError, AppResult};
use crate::models::account::AccountRow;
use crate::{app::serializers::ap_serializer, app::serializers::rest_serializer, AppState};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/accounts/{account_id}/endorsements", get(index))
        .route("/api/v1/accounts/{account_id}/pin", post(create))
        .route("/api/v1/accounts/{account_id}/endorse", post(create))
        .route("/api/v1/accounts/{account_id}/unpin", post(destroy))
        .route("/api/v1/accounts/{account_id}/unendorse", post(destroy))
}

async fn find_account(state: &AppState, account_id: i64) -> AppResult<AccountRow> {
    crate::models::account::find_available_by_id(state.reading(), account_id)
        .await?
        .ok_or(AppError::NotFound)
}

pub async fn index(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    Path(account_id): Path<String>,
    RawQuery(raw): RawQuery,
) -> AppResult<Response> {
    user.require_scope(&["read", "read:accounts"])?;
    let account_id = crate::auth::parse_id(&account_id)?;
    let account = find_account(&state, account_id).await?;

    let params = Params::from_query(raw.as_deref());
    params.require_valid()?;
    let limit = params.limit(DEFAULT_ACCOUNTS_LIMIT, None);
    let cursor = params.cursor();

    let pins = if account.decision(false).is_unavailable() {
        Vec::new()
    } else {
        endorsed(&state, account.id, limit, cursor.max_id, cursor.since_id).await?
    };

    let renderer = crate::app::lib::inline_renderer::Renderer::shared();
    let mut redis = state.redis.clone();
    let mut documents: Vec<Value> = Vec::with_capacity(pins.len());
    for (_, target_account_id) in &pins {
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
        documents.push(ap_serializer::render_rest(&doc));
    }

    let ids: Vec<i64> = pins.iter().map(|(id, _)| *id).collect();
    let base = state
        .runtime
        .renderer
        .ctx
        .routes
        .api_v1_account_endorsements_url(account.id);
    let window = pagination::window(&base, &params, &ids, limit, false);

    let mut response = (
        pagination::headers(window.next_path.as_deref(), window.prev_path.as_deref()),
        Json(Value::Array(documents)),
    )
        .into_response();
    if user.resource_owner().is_none() {
        caching_concern::cache_if_unauthenticated(&mut response);
    }
    Ok(response)
}

async fn endorsed(
    state: &AppState,
    account_id: i64,
    limit: i64,
    max_id: Option<i64>,
    since_id: Option<i64>,
) -> AppResult<Vec<(i64, i64)>> {
    Ok(sqlx::query_as::<_, (i64, i64)>(
        "SELECT account_pins.id, account_pins.target_account_id FROM account_pins \
         JOIN accounts ON accounts.id = account_pins.target_account_id \
         WHERE account_pins.account_id = $1 AND accounts.suspended_at IS NULL AND accounts.requested_deletion_at IS NULL \
           AND ($2::bigint IS NULL OR account_pins.id < $2) \
           AND ($3::bigint IS NULL OR account_pins.id > $3) \
         ORDER BY account_pins.id DESC LIMIT $4",
    )
    .bind(account_id)
    .bind(max_id)
    .bind(since_id)
    .bind(limit)
    .fetch_all(state.reading())
    .await?)
}

pub async fn create(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(account_id): Path<String>,
) -> AppResult<Response> {
    user.require_scope(&["write", "write:accounts"])?;
    let account_id = crate::auth::parse_id(&account_id)?;
    let account = find_account(&state, account_id).await?;
    let mut redis = state.redis.clone();

    let existing = crate::models::account_pin::AccountPin::find_by_pair(
        state.writing(),
        user.account_id,
        account.id,
    )
    .await?;
    if existing.is_none() {
        crate::models::account_pin::AccountPin::create(
            state.writing(),
            &mut redis,
            user.account_id,
            account.id,
        )
        .await?;
    }

    render_relationship(&state, &user, &account).await
}

pub async fn destroy(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(account_id): Path<String>,
) -> AppResult<Response> {
    user.require_scope(&["write", "write:accounts"])?;
    let account_id = crate::auth::parse_id(&account_id)?;
    let account = find_account(&state, account_id).await?;
    let mut redis = state.redis.clone();

    if let Some(pin) = crate::models::account_pin::AccountPin::find_by_pair(
        state.writing(),
        user.account_id,
        account.id,
    )
    .await?
    {
        pin.destroy(state.writing(), &mut redis).await?;
    }

    render_relationship(&state, &user, &account).await
}

async fn render_relationship(
    state: &AppState,
    user: &CurrentUser,
    account: &AccountRow,
) -> AppResult<Response> {
    let mut redis = state.redis.clone();
    let accounts = vec![
        crate::app::presenters::account_relationships_presenter::AccountReference {
            id: account.id,
            domain: account.domain.clone(),
        },
    ];
    let relationships = crate::app::presenters::account_relationships_presenter::AccountRelationships::load(
        state.reading(),
        &mut redis,
        &accounts,
        user.account_id,
        crate::app::presenters::account_relationships_presenter::AccountRelationshipOverrides::default(),
    )
    .await?;

    Ok(
        Json(ap_serializer::render_rest(&rest_serializer::relationship(
            &relationships.relationship(account.id),
        )))
        .into_response(),
    )
}
