use axum::extract::{Path, RawQuery, State};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::{json, Value};

use crate::app::controllers::concerns::accountable_concern::log_action;
use crate::app::controllers::concerns::api::pagination::{self, Params};
use crate::auth::OptionalCurrentUser;
use crate::error::AppResult;
use crate::models::email_domain_block::EmailDomainBlockRow;
use crate::models::trends::history::History;
use crate::policies;
use crate::vendor::action_controller::Parameters;
use crate::{app::serializers::ap_serializer, app::serializers::rest_serializer, AppState};

pub const LIMIT: i64 = 100;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/admin/email_domain_blocks", get(index).post(create))
        .route(
            "/api/v1/admin/email_domain_blocks/{id}",
            get(show).delete(destroy),
        )
}

async fn serialize(state: &AppState, record: &EmailDomainBlockRow) -> AppResult<Value> {
    let mut redis = state.redis.clone();
    let history = History::new("email_domain_blocks", record.id)
        .as_json(&mut redis, chrono::Utc::now())
        .await?;
    Ok(ap_serializer::render_rest(
        &rest_serializer::admin_email_domain_block(&rest_serializer::AdminEmailDomainBlock {
            id: record.id,
            domain: record.domain.clone(),
            created_at: record.created_at.and_utc(),
            history,
            allow_with_approval: record.allow_with_approval,
        }),
    ))
}

fn authorize_read(user: &OptionalCurrentUser) -> AppResult<()> {
    user.require_scope(&["admin:read", "admin:read:email_domain_blocks"])
}

fn authorize_write(user: &OptionalCurrentUser) -> AppResult<()> {
    user.require_scope(&["admin:write", "admin:write:email_domain_blocks"])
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
        EmailDomainBlockRow::paginated_by_id(state.reading(), limit, params.cursor()).await?;

    user.admin()?
        .authorize(policies::email_domain_block::index)?;

    let ids: Vec<i64> = records.iter().map(|record| record.id).collect();
    let base = state
        .runtime
        .renderer
        .ctx
        .routes
        .api_v1_admin_email_domain_blocks_url();
    let window = pagination::window(&base, &params, &ids, limit, true);

    let mut body = Vec::with_capacity(records.len());
    for record in &records {
        body.push(serialize(&state, record).await?);
    }
    Ok((window.headers(), Json(Value::Array(body))).into_response())
}

pub async fn show(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    Path(id): Path<String>,
) -> AppResult<Response> {
    authorize_read(&user)?;
    let id = crate::auth::parse_id(&id)?;
    let record = EmailDomainBlockRow::find(state.reading(), id).await?;
    user.admin()?
        .authorize(policies::email_domain_block::show)?;
    Ok(Json(serialize(&state, &record).await?).into_response())
}

pub async fn create(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    request: axum::extract::Request,
) -> AppResult<Response> {
    authorize_write(&user)?;
    user.admin()?
        .authorize(policies::email_domain_block::create)?;

    let params = Parameters::from_request(request).await?;
    let record = EmailDomainBlockRow::create(
        state.writing(),
        &params.string("domain").unwrap_or_default(),
        params.bool("allow_with_approval").unwrap_or(false),
        None,
    )
    .await?;

    let account_id = user.admin_account_id()?;
    log_action(
        state.writing(),
        account_id,
        "create",
        crate::models::admin_action_log::LogTarget::from(&record),
    )
    .await?;

    Ok(Json(serialize(&state, &record).await?).into_response())
}

pub async fn destroy(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    Path(id): Path<String>,
) -> AppResult<Response> {
    authorize_write(&user)?;
    let id = crate::auth::parse_id(&id)?;
    let record = EmailDomainBlockRow::find(state.reading(), id).await?;
    user.admin()?
        .authorize(policies::email_domain_block::destroy)?;

    record.destroy(state.writing()).await?;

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
