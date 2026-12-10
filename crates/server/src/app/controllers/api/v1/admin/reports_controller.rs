use axum::extract::{Path, RawQuery, State};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use indexmap::IndexMap;
use serde_json::Value;

use crate::app::controllers::api::v1::admin::trends::base_controller as admin_base;
use crate::app::controllers::concerns::accountable_concern::log_action;
use crate::app::controllers::concerns::api::pagination::{self, query_pairs, Params};
use crate::auth::OptionalCurrentUser;
use crate::error::{AppError, AppResult};
use crate::models::admin_action_log::LogTarget;
use crate::models::report::Report;
use crate::models::report_filter::ReportFilter;
use crate::policies;
use crate::vendor::action_controller::Parameters;
use crate::AppState;

pub const LIMIT: i64 = 100;

pub const FILTER_PARAMS: [&str; 4] = ["resolved", "unresolved", "account_id", "target_account_id"];

pub const PAGINATION_PARAMS: [&str; 5] = [
    "limit",
    "resolved",
    "unresolved",
    "account_id",
    "target_account_id",
];

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/admin/reports", get(index))
        .route(
            "/api/v1/admin/reports/{id}",
            get(show).put(update).patch(update),
        )
        .route(
            "/api/v1/admin/reports/{id}/assign_to_self",
            post(assign_to_self),
        )
        .route("/api/v1/admin/reports/{id}/unassign", post(unassign))
        .route("/api/v1/admin/reports/{id}/reopen", post(reopen))
        .route("/api/v1/admin/reports/{id}/resolve", post(resolve))
}

fn authorize_read(user: &OptionalCurrentUser) -> AppResult<()> {
    user.require_scope(&["admin:read", "admin:read:reports"])
}

fn authorize_write(user: &OptionalCurrentUser) -> AppResult<()> {
    user.require_scope(&["admin:write", "admin:write:reports"])
}

async fn serialize(state: &AppState, report: &Report) -> AppResult<Value> {
    let mut redis = state.redis.clone();
    let doc = crate::app::serializers::rest_hydrate::admin_report(
        state.reading(),
        &mut redis,
        &state.runtime.renderer,
        report,
        chrono::Utc::now(),
    )
    .await?;
    Ok(crate::app::serializers::ap_serializer::render_rest(&doc))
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

    let mut filter_params: IndexMap<String, String> = IndexMap::new();
    for (key, value) in query_pairs(raw.as_deref()) {
        if FILTER_PARAMS.contains(&key.as_str()) {
            filter_params.insert(key, value);
        }
    }

    let reports = ReportFilter::new(filter_params)
        .results_paginated(state.reading(), limit, params.cursor())
        .await
        .map_err(|error| match error {
            crate::models::report_filter::Error::Database(error) => AppError::Db(error),
            other => AppError::InvalidParameter(other.to_string()),
        })?;

    admin_base::pundit(&state, &user)
        .await?
        .authorize(policies::report::index)?;

    let ids: Vec<i64> = reports.iter().map(|report| report.id).collect();
    let base = state.runtime.renderer.ctx.routes.api_v1_admin_reports_url();
    let carried: Vec<(String, String)> = query_pairs(raw.as_deref())
        .into_iter()
        .filter(|(key, _)| PAGINATION_PARAMS.contains(&key.as_str()))
        .collect();
    let window = pagination::window_with(&base, &carried, &ids, limit, true);

    let mut body = Vec::with_capacity(reports.len());
    for report in &reports {
        body.push(serialize(&state, report).await?);
    }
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
    let report = Report::find(state.reading(), id).await?;
    admin_base::pundit(&state, &user)
        .await?
        .authorize(policies::report::show)?;
    Ok(Json(serialize(&state, &report).await?).into_response())
}

pub async fn update(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    Path(id): Path<String>,
    request: axum::extract::Request,
) -> AppResult<Response> {
    let (state, user, report) = authorize_update(state, user, id).await?;

    let params = Parameters::from_request(request).await?;
    let rule_ids: Vec<i64> = params
        .array("rule_ids")
        .iter()
        .map(|value| crate::vendor::ruby_coerce::to_i(value))
        .collect();
    let report = report
        .update_category(
            state.writing(),
            params.string("category").as_deref(),
            params.get("rule_ids").map(|_| rule_ids),
        )
        .await?;

    log(&state, &user, "update", &report).await?;
    Ok(Json(serialize(&state, &report).await?).into_response())
}

pub async fn assign_to_self(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    Path(id): Path<String>,
) -> AppResult<Response> {
    let (state, user, report) = authorize_update(state, user, id).await?;
    let current_account_id = current_account(&user)?;
    let report = report
        .assign_to_self(state.writing(), current_account_id)
        .await?;
    log(&state, &user, "assigned_to_self", &report).await?;
    Ok(Json(serialize(&state, &report).await?).into_response())
}

pub async fn unassign(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    Path(id): Path<String>,
) -> AppResult<Response> {
    let (state, user, report) = authorize_update(state, user, id).await?;
    let report = report.unassign(state.writing()).await?;
    log(&state, &user, "unassigned", &report).await?;
    Ok(Json(serialize(&state, &report).await?).into_response())
}

pub async fn reopen(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    Path(id): Path<String>,
) -> AppResult<Response> {
    let (state, user, report) = authorize_update(state, user, id).await?;
    let report = report.unresolve(state.writing()).await?;
    log(&state, &user, "reopen", &report).await?;
    Ok(Json(serialize(&state, &report).await?).into_response())
}

pub async fn resolve(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    Path(id): Path<String>,
) -> AppResult<Response> {
    let (state, user, report) = authorize_update(state, user, id).await?;
    let current_account_id = current_account(&user)?;
    let report = report.resolve(state.writing(), current_account_id).await?;
    log(&state, &user, "resolve", &report).await?;
    Ok(Json(serialize(&state, &report).await?).into_response())
}

async fn authorize_update(
    state: AppState,
    user: OptionalCurrentUser,
    id: String,
) -> AppResult<(AppState, OptionalCurrentUser, Report)> {
    authorize_write(&user)?;
    let id = crate::auth::parse_id(&id)?;
    let report = Report::find(state.reading(), id).await?;
    admin_base::pundit(&state, &user)
        .await?
        .authorize(policies::report::update)?;
    Ok((state, user, report))
}

fn current_account(user: &OptionalCurrentUser) -> AppResult<i64> {
    user.resource_owner()
        .map(|current| current.account_id)
        .ok_or(AppError::NotPermitted)
}

async fn log(
    state: &AppState,
    user: &OptionalCurrentUser,
    action: &str,
    report: &Report,
) -> AppResult<()> {
    let Some(current) = user.resource_owner() else {
        return Ok(());
    };
    log_action(
        state.writing(),
        current.account_id,
        action,
        LogTarget {
            target_type: Some("Report".to_owned()),
            target_id: Some(report.id),
            human_identifier: Some(report.to_log_human_identifier().to_string()),
            ..LogTarget::default()
        },
    )
    .await?;
    Ok(())
}
