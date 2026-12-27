use axum::extract::{Path, RawQuery, State};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};

use crate::app::controllers::concerns::accountable_concern::log_action;
use crate::app::controllers::concerns::api::pagination::{self, Params};
use crate::auth::OptionalCurrentUser;
use crate::error::AppResult;
use crate::models::canonical_email_block::{self, CanonicalEmailBlock};
use crate::policies;
use crate::vendor::action_controller::Parameters;
use crate::{app::serializers::ap_serializer, app::serializers::rest_serializer, AppState};

pub const LIMIT: i64 = 100;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/api/v1/admin/canonical_email_blocks",
            get(index).post(create),
        )
        .route("/api/v1/admin/canonical_email_blocks/test", post(test))
        .route(
            "/api/v1/admin/canonical_email_blocks/{id}",
            get(show).delete(destroy),
        )
}

fn serialize(record: &CanonicalEmailBlock) -> Value {
    ap_serializer::render_rest(&rest_serializer::admin_canonical_email_block(
        record.id,
        &record.canonical_email_hash,
    ))
}

fn authorize_read(user: &OptionalCurrentUser) -> AppResult<()> {
    match &user.0 {
        Some(current) => {
            current.require_scope(&["admin:read", "admin:read:canonical_email_blocks"])
        }
        None => Ok(()),
    }
}

fn authorize_write(user: &OptionalCurrentUser) -> AppResult<()> {
    match &user.0 {
        Some(current) => {
            current.require_scope(&["admin:write", "admin:write:canonical_email_blocks"])
        }
        None => Ok(()),
    }
}

pub async fn index(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    RawQuery(raw): RawQuery,
) -> AppResult<Response> {
    authorize_read(&user)?;

    let params = Params::from_query(raw.as_deref());
    params.require_valid()?;
    let limit = params.limit(LIMIT, None);

    let records =
        canonical_email_block::paginated_by_id(state.reading(), limit, params.cursor()).await?;

    user.admin()?
        .authorize(policies::canonical_email_block::index)?;

    let ids: Vec<i64> = records.iter().map(|record| record.id).collect();
    let base = state
        .runtime
        .renderer
        .ctx
        .routes
        .api_v1_admin_canonical_email_blocks_url();
    let window = pagination::window(&base, &params, &ids, limit, true);

    let body: Vec<Value> = records.iter().map(serialize).collect();
    Ok((window.headers(), Json(Value::Array(body))).into_response())
}

pub async fn show(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    Path(id): Path<String>,
) -> AppResult<Response> {
    authorize_read(&user)?;
    let id = crate::auth::parse_id(&id)?;
    let record = find(&state, id).await?;
    user.admin()?
        .authorize(policies::canonical_email_block::show)?;
    Ok(Json(serialize(&record)).into_response())
}

pub async fn test(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    request: axum::extract::Request,
) -> AppResult<Response> {
    authorize_read(&user)?;
    let params = Parameters::from_request(request).await?;
    let email = params.require_string("email")?;
    let records = canonical_email_block::matching_email(state.reading(), &email).await?;
    user.admin()?
        .authorize(policies::canonical_email_block::test)?;

    let body: Vec<Value> = records.iter().map(serialize).collect();
    Ok(Json(Value::Array(body)).into_response())
}

pub async fn create(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    request: axum::extract::Request,
) -> AppResult<Response> {
    authorize_write(&user)?;
    user.admin()?
        .authorize(policies::canonical_email_block::create)?;

    let params = Parameters::from_request(request).await?;
    let mut hash = String::new();
    for (key, value) in &params.value {
        match key.as_str() {
            "canonical_email_hash" => {
                hash = crate::vendor::action_controller::to_param_string(value).unwrap_or_default();
            }
            "email" => {
                hash = canonical_email_block::digest_for(
                    &crate::vendor::action_controller::to_param_string(value).unwrap_or_default(),
                );
            }
            _ => {}
        }
    }

    let record = canonical_email_block::create_with_hash(state.writing(), &hash)
        .await?
        .map_err(|error| {
            crate::app::lib::validation_error_formatter::validation(&[
                crate::app::lib::validation_error_formatter::ToEntry::entry(error),
            ])
        })?;

    let account_id = user.admin_account_id()?;
    log_action(
        state.writing(),
        account_id,
        "create",
        crate::models::admin_action_log::LogTarget::from(&record),
    )
    .await?;

    Ok(Json(serialize(&record)).into_response())
}

pub async fn destroy(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    Path(id): Path<String>,
) -> AppResult<Response> {
    authorize_write(&user)?;
    let id = crate::auth::parse_id(&id)?;
    let record = find(&state, id).await?;
    user.admin()?
        .authorize(policies::canonical_email_block::destroy)?;

    canonical_email_block::destroy(state.writing(), record.id).await?;

    let account_id = user.admin_account_id()?;
    log_action(
        state.writing(),
        account_id,
        "destroy",
        crate::models::admin_action_log::LogTarget::from(&record),
    )
    .await?;

    Ok(Json(json!({})).into_response())
}

async fn find(state: &AppState, id: i64) -> AppResult<CanonicalEmailBlock> {
    canonical_email_block::find(state.reading(), id).await
}
