use axum::http::{HeaderMap, HeaderValue};
use axum::response::IntoResponse;
use sqlx::PgPool;

use crate::config::Routes;
use crate::error::AppResult;

pub const CACHE_CONTROL: &str = "private, no-store";
pub const REFERRER_POLICY: &str = "same-origin";

pub fn apply_response_headers(headers: &mut HeaderMap) {
    headers.insert("cache-control", HeaderValue::from_static(CACHE_CONTROL));
    headers.insert("referrer-policy", HeaderValue::from_static(REFERRER_POLICY));
}

pub struct Session {
    pub current: crate::app::controllers::application_controller::CurrentUser,
    pub cookie: String,
    pub routes: Routes,
}

pub enum Begin {
    Ready(Box<Session>),
    Halt(axum::response::Response),
}

pub async fn begin(
    state: &crate::AppState,
    peer: Option<std::net::SocketAddr>,
    headers: &HeaderMap,
) -> Begin {
    use crate::app::controllers::application_controller;

    let hosts = state.hosts();
    let routes = Routes::from_hosts(&hosts);

    let Some(secret) = crate::config::env::presence(&state.env, "SECRET_KEY_BASE") else {
        return Begin::Halt(
            crate::error::AppError::Internal("missing secret".into()).into_response(),
        );
    };

    let cookie = headers
        .get(axum::http::header::COOKIE)
        .and_then(|value| value.to_str().ok());
    if let Err(error) = crate::support::action_dispatch::remote_ip::for_headers(
        headers,
        peer.map(|peer| peer.ip()),
        &state.env,
    ) {
        return Begin::Halt(error_response(state, error, None));
    }

    let mut redis = state.redis.clone();
    let current = match application_controller::authenticate(
        state.writing(),
        &mut redis,
        cookie,
        secret,
        chrono::Utc::now(),
    )
    .await
    {
        Ok(Some(current)) => current,
        Ok(None) => return Begin::Halt(redirect_to(&routes.new_user_session_path(), None)),
        Err(error) => return Begin::Halt(error_response(state, error, None)),
    };

    let refreshed = application_controller::signed_session_cookie(
        &current.session.session_id,
        secret,
        chrono::Utc::now() + chrono::Duration::days(365),
        hosts.use_https,
    );

    match application_controller::require_functional_failure(&current, state.writing(), &routes)
        .await
    {
        Ok(Some(failure)) => {
            return Begin::Halt(redirect_to(&failure.redirect, Some(&refreshed)));
        }
        Ok(None) => {}
        Err(error) => return Begin::Halt(error_response(state, error, None)),
    }

    Begin::Ready(Box::new(Session {
        current,
        cookie: refreshed,
        routes,
    }))
}

pub fn redirect_to(path: &str, cookie: Option<&str>) -> axum::response::Response {
    use axum::response::IntoResponse;
    let mut response = axum::http::StatusCode::FOUND.into_response();
    if let Ok(location) = HeaderValue::from_str(path) {
        response
            .headers_mut()
            .insert(axum::http::header::LOCATION, location);
    }
    apply_response_headers(response.headers_mut());
    if let Some(cookie) = cookie {
        if let Ok(value) = HeaderValue::from_str(cookie) {
            response
                .headers_mut()
                .append(axum::http::header::SET_COOKIE, value);
        }
    }
    response
}

pub struct TargetUser {
    pub id: i64,
    pub account_id: i64,
    pub account_acct: String,
    pub role_id: Option<i64>,
    pub confirmed: bool,
    pub approved: bool,
}

#[derive(sqlx::FromRow)]
struct TargetUserRow {
    id: i64,
    account_id: i64,
    username: String,
    domain: Option<String>,
    role_id: Option<i64>,
    confirmed: bool,
    approved: bool,
}

async fn find_target_user(
    pool: &PgPool,
    column: &'static str,
    value: i64,
) -> AppResult<TargetUser> {
    let row: TargetUserRow = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT u.id, u.account_id, a.username, a.domain, u.role_id, \
         u.confirmed_at IS NOT NULL AS confirmed, u.approved \
         FROM users u JOIN accounts a ON a.id = u.account_id WHERE u.{column} = $1"
    )))
    .bind(value)
    .fetch_optional(pool)
    .await?
    .ok_or(crate::error::AppError::NotFound)?;

    Ok(TargetUser {
        id: row.id,
        account_id: row.account_id,
        account_acct: match row.domain {
            Some(domain) if !domain.is_empty() => format!("{}@{domain}", row.username),
            _ => row.username,
        },
        role_id: row.role_id,
        confirmed: row.confirmed,
        approved: row.approved,
    })
}

pub async fn user_for_account(pool: &PgPool, account_id: i64) -> AppResult<TargetUser> {
    find_target_user(pool, "account_id", account_id).await
}

pub async fn user_by_id(pool: &PgPool, user_id: i64) -> AppResult<TargetUser> {
    find_target_user(pool, "id", user_id).await
}

pub struct TargetRecord {
    pub role: Option<crate::models::user_role::UserRole>,
    pub confirmed: bool,
    pub approved: bool,
    pub user_id: i64,
    pub account_id: i64,
}

impl TargetRecord {
    pub fn as_record(&self) -> crate::policies::Record<'_> {
        crate::policies::Record {
            role: self.role.as_ref(),
            user_id: Some(self.user_id),
            account_id: Some(self.account_id),
            confirmed: self.confirmed,
            approved: self.approved,
            ..crate::policies::Record::default()
        }
    }
}

pub async fn user_record(pool: &PgPool, target: &TargetUser) -> AppResult<TargetRecord> {
    let role = match target.role_id {
        Some(role_id) => Some(
            crate::models::user_role::UserRoleRow::find(pool, role_id)
                .await?
                .as_role(),
        ),
        None => None,
    };
    Ok(TargetRecord {
        role,
        confirmed: target.confirmed,
        approved: target.approved,
        user_id: target.id,
        account_id: target.account_id,
    })
}

pub async fn begin_page(
    state: &crate::AppState,
    peer: Option<axum::Extension<axum::extract::ConnectInfo<std::net::SocketAddr>>>,
    headers: &HeaderMap,
) -> Result<
    crate::app::controllers::application_controller::Web,
    crate::app::controllers::application_controller::Halted,
> {
    use crate::app::controllers::application_controller::{begin_web, Guards};

    let mut web = begin_web(
        state,
        peer.map(|axum::Extension(axum::extract::ConnectInfo(peer))| peer),
        headers,
        Guards::default(),
    )
    .await
    .map_err(|halted| {
        let mut response = halted.into_response();
        apply_response_headers(response.headers_mut());
        crate::app::controllers::application_controller::Halted::from(response)
    })?;

    if web.current.is_none() {
        let path = web.routes.new_user_session_path();
        let mut response = web.redirect_to(&path);
        apply_response_headers(response.headers_mut());
        return Err(response.into());
    }

    let allowed = web
        .current
        .as_ref()
        .is_some_and(|current| crate::policies::admin_base::access(&current.actor()));
    if !allowed {
        return Err(finish_error(
            &mut web,
            crate::error::AppError::Forbidden(FORBIDDEN.to_owned()),
        )
        .into());
    }

    Ok(web)
}

pub fn finish_html(
    web: &mut crate::app::controllers::application_controller::Web,
    rendered: crate::app::views::page::Rendered,
) -> axum::response::Response {
    let response = rendered.into_response();
    let mut response = web.finish(response);
    apply_response_headers(response.headers_mut());
    response
}

pub fn finish_page(
    web: &mut crate::app::controllers::application_controller::Web,
    result: AppResult<crate::app::views::page::Rendered>,
) -> axum::response::Response {
    match result {
        Ok(rendered) => finish_html(web, rendered),
        Err(error) => finish_error(web, error),
    }
}

pub fn finish_response(
    web: &mut crate::app::controllers::application_controller::Web,
    result: AppResult<axum::response::Response>,
) -> axum::response::Response {
    result.unwrap_or_else(|error| finish_error(web, error))
}

pub fn finish_redirect(
    web: &mut crate::app::controllers::application_controller::Web,
    path: &str,
) -> axum::response::Response {
    let mut response = web.redirect_to(path);
    apply_response_headers(response.headers_mut());
    response
}

pub fn finish_error(
    web: &mut crate::app::controllers::application_controller::Web,
    error: crate::error::AppError,
) -> axum::response::Response {
    let mut response = web.halt(error);
    apply_response_headers(response.headers_mut());
    response
}

pub const FORBIDDEN: &str = "This action is not allowed";

pub fn current_user(
    web: &crate::app::controllers::application_controller::Web,
) -> AppResult<&crate::app::controllers::application_controller::CurrentUser> {
    web.current
        .as_ref()
        .ok_or_else(|| crate::error::AppError::Internal("missing admin user".to_owned()))
}

pub fn actor(
    web: &crate::app::controllers::application_controller::Web,
) -> AppResult<crate::policies::Actor<'_>> {
    Ok(current_user(web)?.actor())
}

pub fn authorize(
    web: &crate::app::controllers::application_controller::Web,
    allowed: impl FnOnce(&crate::policies::Actor<'_>) -> bool,
) -> AppResult<i64> {
    let current = current_user(web)?;
    if allowed(&current.actor()) {
        Ok(current.user.account_id)
    } else {
        Err(crate::error::AppError::Forbidden(FORBIDDEN.to_owned()))
    }
}

pub fn error_response(
    state: &crate::AppState,
    error: crate::error::AppError,
    cookie: Option<&str>,
) -> axum::response::Response {
    let mut response =
        crate::app::controllers::concerns::error_responses::respond_with_error(state, None, &error);
    apply_response_headers(response.headers_mut());
    if let Some(cookie) = cookie {
        if let Ok(value) = HeaderValue::from_str(cookie) {
            response
                .headers_mut()
                .append(axum::http::header::SET_COOKIE, value);
        }
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn admin_base_headers_match_upstream() {
        let mut headers = HeaderMap::new();
        apply_response_headers(&mut headers);
        assert_eq!(headers["cache-control"], CACHE_CONTROL);
        assert_eq!(headers["referrer-policy"], REFERRER_POLICY);
    }
}
