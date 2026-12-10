use axum::extract::{ConnectInfo, State};
use axum::http::header::{CONTENT_TYPE, LOCATION};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};
use chrono::{DateTime, Days, NaiveDate, Utc};
use sqlx::PgPool;

use crate::app::controllers::admin::base_controller;
use crate::app::controllers::admin::dashboard_view;
use crate::app::controllers::admin::server_checks_controller::CheckEnvironment;
use crate::app::controllers::application_controller;
use crate::error::{AppError, AppResult};
use crate::models::admin_server_check::{Context as CheckContext, ServerCheck};
use crate::policies::{self, Actor};
use crate::AppState;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimePeriod {
    pub start_at: NaiveDate,
    pub end_at: NaiveDate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PendingCounts {
    pub appeals: i64,
    pub reports: i64,
    pub tags: i64,
    pub users: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dashboard {
    pub pending: PendingCounts,
    /// `@pending_server_checks`: the important checks the user may see.
    pub pending_server_checks: i64,
    pub time_period: TimePeriod,
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/admin", get(admin_redirect))
        .route("/admin/dashboard", get(show))
}

pub async fn admin_redirect() -> Response {
    redirect("/admin/dashboard", None)
}

pub async fn show(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
) -> Response {
    let mut web = match application_controller::begin_web(
        &state,
        peer.as_ref().map(|Extension(ConnectInfo(peer))| *peer),
        &headers,
        application_controller::Guards::default(),
    )
    .await
    {
        Ok(web) => web,
        Err(halted) => {
            let mut response = halted.into_response();
            base_controller::apply_response_headers(response.headers_mut());
            return response;
        }
    };
    let Some(current) = web.current.as_ref() else {
        let path = web.routes.new_user_session_path();
        let mut response = web.redirect_to(&path);
        base_controller::apply_response_headers(response.headers_mut());
        return response;
    };
    let checks = CheckEnvironment::resolve(&state);
    let dashboard = match index(&checks.context(&state), &current.actor(), Utc::now()).await {
        Ok(dashboard) => dashboard,
        Err(AppError::Forbidden(_)) | Err(AppError::NotPermitted) => {
            return web.halt(AppError::Forbidden("This action is not allowed".to_owned()));
        }
        Err(error) => return web.halt(error),
    };
    let rendered = match dashboard_view::render(&state, &mut web, &dashboard).await {
        Ok(rendered) => rendered,
        Err(error) => return web.halt(error),
    };
    let mut response = (StatusCode::OK, rendered.body).into_response();
    response.headers_mut().insert(
        CONTENT_TYPE,
        HeaderValue::from_static("text/html; charset=utf-8"),
    );
    if let Ok(value) = HeaderValue::from_str(&rendered.content_security_policy) {
        response
            .headers_mut()
            .insert("content-security-policy", value);
    }
    base_controller::apply_response_headers(response.headers_mut());
    web.finish(response)
}

fn redirect(path: &str, cookie: Option<&str>) -> Response {
    let mut response = StatusCode::FOUND.into_response();
    if let Ok(location) = HeaderValue::from_str(path) {
        response.headers_mut().insert(LOCATION, location);
    }
    set_admin_headers(response.headers_mut(), cookie);
    response
}

fn set_admin_headers(headers: &mut HeaderMap, cookie: Option<&str>) {
    base_controller::apply_response_headers(headers);
    if let Some(cookie) = cookie.and_then(|value| HeaderValue::from_str(value).ok()) {
        headers.insert(axum::http::header::SET_COOKIE, cookie);
    }
}

impl PendingCounts {
    pub async fn load(pool: &PgPool) -> AppResult<Self> {
        let appeals = sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM appeals WHERE approved_at IS NULL AND rejected_at IS NULL",
        )
        .fetch_one(pool);
        let reports = sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM reports WHERE action_taken_at IS NULL",
        )
        .fetch_one(pool);
        let tags = sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM tags JOIN tag_trends ON tag_trends.tag_id = tags.id WHERE tags.reviewed_at IS NULL AND tags.requested_review_at IS NOT NULL",
        )
        .fetch_one(pool);
        let users =
            sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM users WHERE approved = FALSE")
                .fetch_one(pool);
        let (appeals, reports, tags, users) = tokio::try_join!(appeals, reports, tags, users)?;
        Ok(Self {
            appeals,
            reports,
            tags,
            users,
        })
    }
}

pub async fn index(
    checks: &CheckContext<'_>,
    actor: &Actor<'_>,
    now: DateTime<Utc>,
) -> AppResult<Dashboard> {
    if !policies::dashboard::index(actor) {
        return Err(AppError::Forbidden("This action is not allowed".to_owned()));
    }
    let pending = PendingCounts::load(checks.pool).await?;
    let pending_server_checks = ServerCheck::checks_for(checks, actor)
        .await?
        .iter()
        .filter(|check| check.important())
        .count() as i64;
    Ok(Dashboard {
        pending,
        pending_server_checks,
        time_period: time_period(now),
    })
}

pub fn time_period(now: DateTime<Utc>) -> TimePeriod {
    TimePeriod {
        start_at: now
            .date_naive()
            .checked_sub_days(Days::new(29))
            .unwrap_or_else(|| now.date_naive()),
        end_at: now.date_naive(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dashboard_period_matches_the_exclusive_upstream_range() {
        let now = DateTime::parse_from_rfc3339("2026-08-03T17:45:00Z")
            .unwrap()
            .with_timezone(&Utc);
        assert_eq!(
            time_period(now),
            TimePeriod {
                start_at: NaiveDate::from_ymd_opt(2026, 7, 5).unwrap(),
                end_at: NaiveDate::from_ymd_opt(2026, 8, 3).unwrap(),
            }
        );
    }
}
