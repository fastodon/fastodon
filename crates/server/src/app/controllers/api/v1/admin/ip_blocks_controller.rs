use axum::extract::{Path, RawQuery, State};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::{json, Value};

use crate::app::controllers::api::v1::admin::trends::base_controller::pundit;
use crate::app::controllers::concerns::accountable_concern::log_action;
use crate::app::controllers::concerns::api::pagination::{self, Params};
use crate::auth::OptionalCurrentUser;
use crate::error::AppResult;
use crate::models::admin_action_log::LogTarget;
use crate::models::ip_block::{IpBlock, Severity};
use crate::policies;
use crate::vendor::action_controller::Parameters;
use crate::vendor::cidr::Cidr;
use crate::{app::serializers::ap_serializer, app::serializers::rest_serializer, AppState};

pub const LIMIT: i64 = 100;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/admin/ip_blocks", get(index).post(create))
        .route(
            "/api/v1/admin/ip_blocks/{id}",
            get(show).put(update).patch(update).delete(destroy),
        )
}

fn serialize(record: &IpBlock) -> Value {
    ap_serializer::render_rest(&rest_serializer::admin_ip_block(
        &rest_serializer::AdminIpBlock {
            id: record.id,
            ip: record.to_cidr(),
            severity: record
                .severity()
                .map(Severity::name)
                .unwrap_or_default()
                .to_owned(),
            comment: Some(record.comment.clone()),
            created_at: record.created_at.and_utc(),
            expires_at: record.expires_at.map(|at| at.and_utc()),
        },
    ))
}

fn authorize_read(user: &OptionalCurrentUser) -> AppResult<()> {
    user.require_scope(&["admin:read", "admin:read:ip_blocks"])
}

fn authorize_write(user: &OptionalCurrentUser) -> AppResult<()> {
    user.require_scope(&["admin:write", "admin:write:ip_blocks"])
}

struct ResourceParams {
    ip: Option<Cidr>,
    severity: Option<i32>,
    comment: Option<String>,
    expires_in: Option<Option<i64>>,
}

fn resource_params(params: &Parameters) -> ResourceParams {
    ResourceParams {
        ip: params
            .string("ip")
            .as_deref()
            .and_then(|value| Cidr::parse(value).ok()),
        severity: params
            .string("severity")
            .as_deref()
            .and_then(Severity::from_name)
            .map(Severity::value),
        comment: params.string("comment"),
        expires_in: params.get("expires_in").map(|_| {
            params
                .string("expires_in")
                .map(|value| crate::vendor::ruby_coerce::to_i(&value))
        }),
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
    let cursor = params.cursor();

    let records = IpBlock::paginate_by_id(
        state.reading(),
        limit,
        cursor.max_id,
        cursor.since_id,
        cursor.min_id,
    )
    .await?;

    pundit(&state, &user)
        .await?
        .authorize(policies::ip_block::index)?;

    let ids: Vec<i64> = records.iter().map(|record| record.id).collect();
    let base = state
        .runtime
        .renderer
        .ctx
        .routes
        .api_v1_admin_ip_blocks_url();
    let window = pagination::window(&base, &params, &ids, limit, true);

    let body: Vec<Value> = records.iter().map(serialize).collect();
    Ok((
        pagination::headers(window.next_path.as_deref(), window.prev_path.as_deref()),
        Json(Value::Array(body)),
    )
        .into_response())
}

pub async fn show(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    Path(id): Path<String>,
) -> AppResult<Response> {
    authorize_read(&user)?;
    let id = crate::auth::parse_id(&id)?;
    let record = IpBlock::find(state.reading(), id).await?;
    pundit(&state, &user)
        .await?
        .authorize(policies::ip_block::show)?;
    Ok(Json(serialize(&record)).into_response())
}

pub async fn create(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    request: axum::extract::Request,
) -> AppResult<Response> {
    authorize_write(&user)?;
    pundit(&state, &user)
        .await?
        .authorize(policies::ip_block::create)?;

    let params = Parameters::from_request(request).await?;
    let attributes = resource_params(&params);
    let record = IpBlock::create(
        state.writing(),
        attributes.ip,
        attributes.severity,
        attributes.comment.as_deref().unwrap_or_default(),
        attributes.expires_in.flatten(),
    )
    .await?;

    log(&state, &user, "create", &record).await?;
    Ok(Json(serialize(&record)).into_response())
}

pub async fn update(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    Path(id): Path<String>,
    request: axum::extract::Request,
) -> AppResult<Response> {
    authorize_write(&user)?;
    let id = crate::auth::parse_id(&id)?;
    let record = IpBlock::find(state.reading(), id).await?;
    pundit(&state, &user)
        .await?
        .authorize(policies::ip_block::update)?;

    let params = Parameters::from_request(request).await?;
    let attributes = resource_params(&params);
    let record = record
        .update(
            state.writing(),
            attributes.ip,
            attributes.severity,
            attributes.comment.as_deref(),
            attributes.expires_in,
        )
        .await?;

    log(&state, &user, "update", &record).await?;
    Ok(Json(serialize(&record)).into_response())
}

pub async fn destroy(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    Path(id): Path<String>,
) -> AppResult<Response> {
    authorize_write(&user)?;
    let id = crate::auth::parse_id(&id)?;
    let record = IpBlock::find(state.reading(), id).await?;
    pundit(&state, &user)
        .await?
        .authorize(policies::ip_block::destroy)?;

    record.destroy(state.writing()).await?;

    log(&state, &user, "destroy", &record).await?;
    Ok(Json(json!({})).into_response())
}

async fn log(
    state: &AppState,
    user: &OptionalCurrentUser,
    action: &str,
    record: &IpBlock,
) -> AppResult<()> {
    let Some(current) = user.resource_owner() else {
        return Ok(());
    };
    log_action(
        state.writing(),
        current.account_id,
        action,
        LogTarget {
            target_type: Some("IpBlock".to_owned()),
            target_id: Some(record.id),
            human_identifier: Some(record.to_log_human_identifier()),
            ..LogTarget::default()
        },
    )
    .await?;
    Ok(())
}
