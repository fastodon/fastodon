use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};

use crate::auth::CurrentUser;
use crate::error::{AppError, AppResult};
use crate::models::async_refresh::AsyncRefresh;
use crate::models::generated_annual_report::GeneratedAnnualReport;
use crate::{app::serializers::ap_serializer, app::serializers::rest_serializer, AppState};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/annual_reports", get(index))
        .route("/api/v1/annual_reports/{id}", get(show))
        .route("/api/v1/annual_reports/{id}/state", get(state))
        .route("/api/v1/annual_reports/{id}/generate", post(generate))
        .route("/api/v1/annual_reports/{id}/read", post(read))
}

pub async fn index(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<Value>> {
    user.require_scope(&["read", "read:accounts"])?;
    let reports = GeneratedAnnualReport::pending(state.reading(), user.account_id).await?;
    Ok(Json(
        render_reports(&state, user.account_id, reports).await?,
    ))
}

pub async fn show(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    user.require_scope(&["read", "read:accounts"])?;
    let report = report(&state, user.account_id, year(&id)).await?;
    Ok(Json(
        render_reports(&state, user.account_id, vec![report]).await?,
    ))
}

pub async fn state(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
) -> AppResult<Response> {
    user.require_scope(&["read", "read:accounts"])?;
    let year = year(&id);
    let mut redis = state.redis.clone();
    let (report_state, refresh) = crate::app::lib::annual_report::state(
        &state.database,
        &mut redis,
        &state.runtime.settings,
        user.account_id,
        year,
        chrono::Utc::now(),
    )
    .await?;
    let mut response = Json(json!({ "state": report_state.name() })).into_response();
    if let Some(refresh) = refresh.filter(AsyncRefresh::is_running) {
        add_refresh_header(&mut response, &refresh, 2)?;
    }
    Ok(response)
}

pub async fn generate(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
) -> AppResult<Response> {
    user.require_scope(&["write", "write:accounts"])?;
    let year = year(&id);
    let mut redis = state.redis.clone();
    let campaign = crate::app::lib::annual_report::current_campaign(
        state.writing(),
        &mut redis,
        &state.runtime.settings,
        chrono::Utc::now(),
    )
    .await?;
    if campaign != Some(year)
        || GeneratedAnnualReport::exists(state.writing(), user.account_id, year).await?
    {
        return Ok(Json(json!({})).into_response());
    }
    let key = crate::app::lib::annual_report::refresh_key(user.account_id, year);
    let refresh = AsyncRefresh::new(&mut redis, &key).await?;
    if refresh.is_running() {
        let mut response = StatusCode::ACCEPTED.into_response();
        add_refresh_header(&mut response, &refresh, 2)?;
        return Ok(response);
    }
    let refresh = AsyncRefresh::create(&mut redis, &key, false).await?;
    crate::app::workers::generate_annual_report_worker::enqueue(&mut redis, user.account_id, year)
        .await?;
    let mut response = StatusCode::ACCEPTED.into_response();
    add_refresh_header(&mut response, &refresh, 2)?;
    Ok(response)
}

pub async fn read(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    user.require_scope(&["write", "write:accounts"])?;
    report(&state, user.account_id, year(&id))
        .await?
        .view(state.writing())
        .await?;
    Ok(Json(json!({})))
}

async fn report(state: &AppState, account_id: i64, year: i32) -> AppResult<GeneratedAnnualReport> {
    GeneratedAnnualReport::find_by_account_and_year(state.writing(), account_id, year)
        .await?
        .ok_or(AppError::NotFound)
}

async fn render_reports(
    state: &AppState,
    viewer_account_id: i64,
    reports: Vec<GeneratedAnnualReport>,
) -> AppResult<Value> {
    let presenter = crate::app::presenters::annual_reports_presenter::AnnualReportsPresenter::load(
        state.reading(),
        reports,
    )
    .await?;
    let renderer = crate::app::lib::inline_renderer::Renderer::shared();
    let mut redis = state.redis.clone();
    let annual_reports = presenter
        .annual_reports
        .iter()
        .map(|report| presenter.report_doc(&renderer.ctx.routes, report))
        .collect();
    let mut accounts = Vec::with_capacity(presenter.accounts.len());
    for account in &presenter.accounts {
        accounts.push(
            crate::app::lib::inline_renderer::account_doc(
                state.reading(),
                &mut redis,
                renderer,
                account,
                Some(viewer_account_id),
            )
            .await?,
        );
    }
    let now = chrono::Utc::now();
    let viewer = crate::app::lib::inline_renderer::Viewer::new(viewer_account_id, now);
    let mut statuses = Vec::with_capacity(presenter.statuses.len());
    for status in &presenter.statuses {
        statuses.push(
            crate::app::lib::inline_renderer::status_doc_for(
                state.reading(),
                &mut redis,
                renderer,
                status,
                false,
                Some(&viewer),
                now,
            )
            .await?,
        );
    }
    Ok(ap_serializer::render_rest(
        &rest_serializer::annual_reports(&rest_serializer::AnnualReports {
            annual_reports,
            accounts,
            statuses,
        }),
    ))
}

fn year(value: &str) -> i32 {
    i32::try_from(crate::vendor::ruby_coerce::to_i(value)).unwrap_or(0)
}

fn add_refresh_header(
    response: &mut Response,
    refresh: &AsyncRefresh,
    retry_seconds: i64,
) -> AppResult<()> {
    let env = crate::config::env::process();
    crate::app::controllers::concerns::async_refreshes_concern::add_async_refresh_header(
        response,
        refresh,
        crate::config::env::get(env, "SECRET_KEY_BASE").unwrap_or_default(),
        retry_seconds,
    )
}
