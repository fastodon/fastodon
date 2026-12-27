use std::net::{IpAddr, Ipv6Addr};

use axum::body::{to_bytes, Body};
use axum::extract::{ConnectInfo, Request, State};
use axum::http::header::{AUTHORIZATION, CONTENT_TYPE};
use axum::http::{HeaderValue, Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::Router;
use chrono::{SecondsFormat, Utc};

use crate::app::helpers::json_ld_helper::present;
use crate::error::{AppError, AppResult};
use crate::vendor::action_controller::Parameters;
use crate::AppState;

pub const COUNTER_SCRIPT: &str = "local count=redis.call('INCRBY',KEYS[1],1); local ttl=redis.call('TTL',KEYS[1]); if ttl<0 then redis.call('EXPIRE',KEYS[1],ARGV[1]); end; return count";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Throttle {
    pub name: &'static str,
    pub discriminator: String,
    pub limit: i64,
    pub period: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Identity {
    pub user_id: Option<i64>,
    pub token_id: Option<i64>,
    pub warden_user_id: Option<i64>,
    pub attempt_user_id: Option<i64>,
}

pub fn path_matches(path: &str, expected: &str) -> bool {
    path == expected
        || path
            .strip_prefix(expected)
            .is_some_and(|tail| tail.starts_with('.'))
}

pub fn throttleable_remote_ip(remote_ip: IpAddr) -> String {
    match remote_ip {
        IpAddr::V4(address) => address.to_string(),
        IpAddr::V6(address) => {
            let masked = Ipv6Addr::from(u128::from(address) & (!0_u128 << 64));
            crate::models::ip_block::ip_to_s(IpAddr::V6(masked))
        }
    }
}

fn email(params: &Parameters) -> Option<String> {
    params
        .dig(&["user", "email"])
        .filter(|value| present(value))
        .and_then(serde_json::Value::as_str)
        .map(crate::models::canonical_email::canonicalize_email)
}

fn paging(params: &Parameters) -> bool {
    ["page", "min_id", "max_id", "since_id"]
        .iter()
        .any(|key| params.get(key).is_some_and(present))
}

pub fn throttles(
    method: &Method,
    path: &str,
    remote_ip: IpAddr,
    params: &Parameters,
    identity: &Identity,
) -> Vec<Throttle> {
    let api = path.starts_with("/api");
    let ip = throttleable_remote_ip(remote_ip);
    let user = identity.user_id;
    let unauthenticated = user.is_none();
    let mut out = Vec::new();
    let mut add = |condition: bool,
                   name: &'static str,
                   discriminator: &dyn Fn() -> Option<String>,
                   limit,
                   period| {
        if condition {
            if let Some(discriminator) = discriminator() {
                out.push(Throttle {
                    name,
                    discriminator,
                    limit,
                    period,
                });
            }
        }
    };
    add(
        api,
        "throttle_authenticated_api",
        &|| user.map(|value| value.to_string()),
        1_500,
        300,
    );
    add(
        api,
        "throttle_per_token_api",
        &|| identity.token_id.map(|value| value.to_string()),
        300,
        300,
    );
    add(
        api && unauthenticated,
        "throttle_unauthenticated_api",
        &|| Some(ip.clone()),
        300,
        300,
    );
    add(
        method == Method::POST && is_api_media(path),
        "throttle_api_media",
        &|| user.map(|value| value.to_string()),
        30,
        1_800,
    );
    add(
        path.starts_with("/media_proxy"),
        "throttle_media_proxy",
        &|| Some(ip.clone()),
        30,
        600,
    );
    add(
        method == Method::POST && path == "/api/v1/accounts",
        "throttle_api_sign_up",
        &|| Some(ip.clone()),
        5,
        1_800,
    );
    let paging = paging(params);
    add(
        paging,
        "throttle_authenticated_paging",
        &|| user.map(|value| value.to_string()),
        300,
        900,
    );
    add(
        paging && unauthenticated,
        "throttle_unauthenticated_paging",
        &|| Some(ip.clone()),
        300,
        900,
    );
    add(
        (method == Method::POST && is_unreblog(path))
            || (method == Method::DELETE && is_status(path)),
        "throttle_api_delete",
        &|| user.map(|value| value.to_string()),
        30,
        1_800,
    );
    add(
        method == Method::POST && path == "/api/v1/apps",
        "throttle_oauth_application_registrations/ip",
        &|| Some(ip.clone()),
        5,
        600,
    );
    add(
        method == Method::POST && path_matches(path, "/auth"),
        "throttle_sign_up_attempts/ip",
        &|| Some(ip.clone()),
        25,
        300,
    );
    let password_reset = method == Method::POST && path_matches(path, "/auth/password");
    add(
        password_reset,
        "throttle_password_resets/ip",
        &|| Some(ip.clone()),
        25,
        300,
    );
    add(
        password_reset,
        "throttle_password_resets/email",
        &|| email(params),
        5,
        1_800,
    );
    let email_confirmation = (method == Method::POST
        && (path_matches(path, "/auth/confirmation") || path == "/api/v1/emails/confirmations"))
        || ((method == Method::PUT || method == Method::PATCH)
            && path_matches(path, "/auth/setup"));
    add(
        email_confirmation,
        "throttle_email_confirmations/ip",
        &|| Some(ip.clone()),
        25,
        300,
    );
    let confirmation_discriminator =
        if method == Method::POST && path_matches(path, "/auth/confirmation") {
            email(params)
        } else if method == Method::POST && path == "/api/v1/emails/confirmations" {
            user.map(|value| value.to_string())
        } else {
            None
        };
    add(
        confirmation_discriminator.is_some(),
        "throttle_email_confirmations/email",
        &|| confirmation_discriminator.clone(),
        5,
        1_800,
    );
    let auth_setup =
        (method == Method::PUT || method == Method::PATCH) && path_matches(path, "/auth/setup");
    add(
        auth_setup,
        "throttle_auth_setup/email",
        &|| email(params),
        5,
        600,
    );
    add(
        auth_setup,
        "throttle_auth_setup/account",
        &|| identity.warden_user_id.map(|value| value.to_string()),
        5,
        600,
    );
    let login = method == Method::POST && path_matches(path, "/auth/sign_in");
    add(
        login,
        "throttle_login_attempts/ip",
        &|| Some(ip.clone()),
        25,
        300,
    );
    add(
        login,
        "throttle_login_attempts/email",
        &|| {
            identity
                .attempt_user_id
                .map(|value| value.to_string())
                .or_else(|| email(params))
        },
        25,
        3_600,
    );
    add(
        (method == Method::PUT || method == Method::PATCH)
            && (path_matches(path, "/auth") || path_matches(path, "/auth/password")),
        "throttle_password_change/account",
        &|| identity.warden_user_id.map(|value| value.to_string()),
        10,
        600,
    );
    out
}

fn numeric_tail(path: &str, prefix: &str, suffix: Option<&str>) -> bool {
    let Some(tail) = path.strip_prefix(prefix) else {
        return false;
    };
    let tail = suffix
        .and_then(|suffix| tail.strip_suffix(suffix))
        .unwrap_or(tail);
    !tail.is_empty() && tail.bytes().all(|byte| byte.is_ascii_digit())
}

fn is_api_media(path: &str) -> bool {
    let Some(tail) = path.strip_prefix("/api/v") else {
        return false;
    };
    let Some((version, rest)) = tail.split_once('/') else {
        return false;
    };
    !version.is_empty()
        && version.bytes().all(|byte| byte.is_ascii_digit())
        && rest.eq_ignore_ascii_case("media")
}

fn is_unreblog(path: &str) -> bool {
    numeric_tail(path, "/api/v1/statuses/", Some("/unreblog"))
}

fn is_status(path: &str) -> bool {
    numeric_tail(path, "/api/v1/statuses/", None)
}

fn reads_session(method: &Method, path: &str) -> bool {
    if method == Method::POST {
        path_matches(path, "/auth/sign_in")
    } else if method == Method::PUT || method == Method::PATCH {
        ["/auth/setup", "/auth", "/auth/password"]
            .iter()
            .any(|pattern| path_matches(path, pattern))
    } else {
        false
    }
}

async fn identity(
    state: &AppState,
    parts: &axum::http::request::Parts,
    params: &Parameters,
    now: chrono::DateTime<Utc>,
) -> AppResult<Identity> {
    let headers = &parts.headers;
    let token = headers
        .get(AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| {
            value
                .get(..7)
                .filter(|prefix| prefix.eq_ignore_ascii_case("Bearer "))
                .map(|_| value[7..].to_owned())
        })
        .or_else(|| params.string("access_token"))
        .or_else(|| params.string("bearer_token"));
    let (token_id, user_id) = match token {
        Some(token) => sqlx::query_as::<_, (i64, Option<i64>)>(
            "SELECT id,resource_owner_id FROM oauth_access_tokens WHERE token=$1 \
             AND (revoked_at IS NULL OR revoked_at > $2) \
             AND (expires_in IS NULL OR created_at + expires_in * interval '1 second' >= $2)",
        )
        .bind(token)
        .bind(now.naive_utc())
        .fetch_optional(state.reading())
        .await?
        .map(|(token_id, user_id)| (Some(token_id), user_id))
        .unwrap_or((None, None)),
        None => (None, None),
    };
    let session = crate::config::env::presence(&state.env, "SECRET_KEY_BASE")
        .filter(|_| reads_session(&parts.method, parts.uri.path()))
        .map(|secret| {
            crate::support::action_dispatch::session::Session::load(
                headers.get("cookie").and_then(|value| value.to_str().ok()),
                secret,
                now,
            )
        });
    Ok(Identity {
        user_id,
        token_id,
        warden_user_id: session
            .as_ref()
            .and_then(crate::vendor::warden::user)
            .map(|(id, _)| id),
        attempt_user_id: session.as_ref().and_then(|session| {
            crate::app::controllers::concerns::auth::two_factor_authentication_concern::attempt_user_id(session)
        }),
    })
}

async fn increment(
    redis: &mut redis::aio::ConnectionManager,
    throttle: &Throttle,
    now: i64,
) -> redis::RedisResult<i64> {
    let epoch = now / throttle.period;
    let expires = throttle.period - now.rem_euclid(throttle.period) + 1;
    let key = crate::config::cache::normalize_key(&format!(
        "rack::attack:{epoch}:{}:{}",
        throttle.name, throttle.discriminator
    ));
    crate::vendor::redis_script!(COUNTER_SCRIPT)
        .key(key)
        .arg(expires)
        .invoke_async(redis)
        .await
}

/// When the throttle's current period ends, as `X-RateLimit-Reset` gives it.
fn reset_at(period: i64, now: chrono::DateTime<Utc>) -> String {
    (now + chrono::Duration::seconds(period - now.timestamp().rem_euclid(period)))
        .to_rfc3339_opts(SecondsFormat::Micros, true)
}

fn throttled(throttle: &Throttle, now: chrono::DateTime<Utc>) -> Response {
    let reset = reset_at(throttle.period, now);
    let mut response = crate::app::controllers::concerns::api::error_handling::json_error(
        StatusCode::TOO_MANY_REQUESTS,
        "Too many requests",
    );
    for (name, value) in [
        (CONTENT_TYPE.as_str(), "application/json".to_owned()),
        ("x-ratelimit-limit", throttle.limit.to_string()),
        ("x-ratelimit-remaining", "0".to_owned()),
        ("x-ratelimit-reset", reset),
    ] {
        if let Ok(value) = HeaderValue::from_str(&value) {
            response.headers_mut().insert(
                axum::http::HeaderName::from_bytes(name.as_bytes()).unwrap(),
                value,
            );
        }
    }
    response
}

/// `Api::RateLimitHeaders#set_rate_limit_headers`, a before_action of every API controller:
/// the response reports the throttle with the fewest requests left of those that counted it
/// (`rack.attack.throttle_data`). A controller's `override_rate_limit_headers` came after it in
/// Rails and kept its own headers unless they showed more requests left than these.
fn apply_rate_limit_headers(
    response: &mut Response,
    counted: &[(Throttle, i64)],
    now: chrono::DateTime<Utc>,
) {
    let Some((throttle, count)) = counted
        .iter()
        .min_by_key(|(throttle, count)| throttle.limit - count)
    else {
        return;
    };
    let remaining = throttle.limit - count;
    let overridden = response
        .headers()
        .get("x-ratelimit-remaining")
        .and_then(|value| value.to_str().ok())
        .map(crate::vendor::ruby_coerce::to_i);
    if overridden.is_some_and(|overridden| overridden <= remaining) {
        return;
    }
    for (name, value) in [
        ("x-ratelimit-limit", throttle.limit.to_string()),
        ("x-ratelimit-remaining", remaining.to_string()),
        ("x-ratelimit-reset", reset_at(throttle.period, now)),
    ] {
        if let Ok(value) = HeaderValue::from_str(&value) {
            response.headers_mut().insert(name, value);
        }
    }
}

pub fn wrap(router: Router, state: AppState) -> Router {
    router.layer(axum::middleware::from_fn_with_state(state, apply))
}

async fn apply(State(state): State<AppState>, mut request: Request, next: Next) -> Response {
    let media_type = crate::vendor::rack::media_type(request.headers());
    let form = if crate::vendor::rack::is_multipart(media_type.as_deref()) {
        Some(crate::vendor::rack::multipart_form(&mut request).await)
    } else {
        None
    };
    let (parts, body) = request.into_parts();
    // `req.params` is Rack's, which reads form bodies only: JSON and ActivityPub bodies pass
    // through unread.
    let (bytes, body) = if form.is_some() {
        (axum::body::Bytes::new(), Body::empty())
    } else if crate::vendor::rack::parses_body(media_type.as_deref()) {
        match to_bytes(body, crate::vendor::rack::MAX_BUFFERED_BODY).await {
            Ok(bytes) => (bytes.clone(), Body::from(bytes)),
            Err(error) => return AppError::InvalidParameter(error.to_string()).into_response(),
        }
    } else {
        (axum::body::Bytes::new(), body)
    };
    let peer = parts
        .extensions
        .get::<ConnectInfo<std::net::SocketAddr>>()
        .map(|info| info.0);
    let env = crate::support::action_dispatch::request::RequestEnv::build(&parts, Vec::new(), peer);
    let remote_ip = match env
        .remote_ip(&state.env)
        .and_then(|value| value.parse().map_err(|_| AppError::NotPermitted))
    {
        Ok(remote_ip) => remote_ip,
        Err(error) => return error.into_response(),
    };
    match crate::models::ip_block::IpBlock::is_blocked(
        state.reading(),
        &mut state.redis.clone(),
        remote_ip,
    )
    .await
    {
        Ok(true) => {
            tracing::info!(ip = %remote_ip, method = %parts.method, path = %parts.uri, "Rate limit hit (blocklist)");
            let mut response = (StatusCode::FORBIDDEN, "Forbidden\n").into_response();
            response
                .headers_mut()
                .insert(CONTENT_TYPE, HeaderValue::from_static("text/plain"));
            return response;
        }
        Ok(false) => {}
        Err(error) => return error.into_response(),
    }
    let query = parts.uri.query().unwrap_or_default();
    let params = match form.as_deref() {
        Some(Ok(form)) => Parameters::from_form(form, query),
        Some(Err(_)) => Parameters::from_body("", b"", query),
        None => Parameters::from_body(
            parts
                .headers
                .get(CONTENT_TYPE)
                .and_then(|value| value.to_str().ok())
                .unwrap_or_default(),
            &bytes,
            query,
        ),
    }
    .unwrap_or_default();
    let now = Utc::now();
    let identity = match identity(&state, &parts, &params, now).await {
        Ok(identity) => identity,
        Err(error) => return error.into_response(),
    };
    let throttles = throttles(
        &parts.method,
        parts.uri.path(),
        remote_ip,
        &params,
        &identity,
    );
    let mut redis = state.redis.clone();
    let mut counted = Vec::new();
    for throttle in throttles {
        match increment(&mut redis, &throttle, now.timestamp()).await {
            Ok(count) if count > throttle.limit => {
                tracing::info!(ip = %remote_ip, method = %parts.method, path = %parts.uri, "Rate limit hit (throttle)");
                return throttled(&throttle, now);
            }
            Ok(count) => counted.push((throttle, count)),
            Err(_) => {}
        }
    }
    // Api::BaseController's routes; the rest of the app does not include Api::RateLimitHeaders.
    let api = parts.uri.path().starts_with("/api/");
    let mut response = next.run(Request::from_parts(parts, body)).await;
    if api {
        apply_rate_limit_headers(&mut response, &counted, now);
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn params(query: &str) -> Parameters {
        Parameters::from_body("", &[], query).unwrap()
    }

    #[test]
    fn request_discriminators_follow_the_initializer() {
        let ip = "2001:db8:1:2:3:4:5:6".parse().unwrap();
        let identity = Identity {
            user_id: Some(7),
            token_id: Some(9),
            warden_user_id: Some(7),
            attempt_user_id: None,
        };
        let found = throttles(
            &Method::POST,
            "/api/v1/media",
            ip,
            &params("max_id=3"),
            &identity,
        );
        assert_eq!(
            found
                .iter()
                .map(|item| (
                    item.name,
                    item.discriminator.as_str(),
                    item.limit,
                    item.period
                ))
                .collect::<Vec<_>>(),
            vec![
                ("throttle_authenticated_api", "7", 1_500, 300),
                ("throttle_per_token_api", "9", 300, 300),
                ("throttle_api_media", "7", 30, 1_800),
                ("throttle_authenticated_paging", "7", 300, 900),
            ]
        );
        assert_eq!(throttleable_remote_ip(ip), "2001:db8:1:2::");
    }

    #[test]
    fn authentication_forms_use_email_session_and_ip_discriminators() {
        let identity = Identity {
            user_id: None,
            token_id: None,
            warden_user_id: Some(8),
            attempt_user_id: Some(7),
        };
        let params = Parameters::from_body(
            "application/x-www-form-urlencoded",
            b"user%5Bemail%5D=alice%40example.com",
            "",
        )
        .unwrap();
        let found = throttles(
            &Method::POST,
            "/auth/sign_in.json",
            "203.0.113.9".parse().unwrap(),
            &params,
            &identity,
        );
        assert_eq!(
            found
                .iter()
                .map(|item| (item.name, item.discriminator.as_str()))
                .collect::<Vec<_>>(),
            vec![
                ("throttle_login_attempts/ip", "203.0.113.9"),
                ("throttle_login_attempts/email", "7"),
            ]
        );
        let confirmation = Parameters::from_body(
            "application/x-www-form-urlencoded",
            b"user%5Bemail%5D=Foo.Bar%2Bx%40Example.com",
            "",
        )
        .unwrap();
        assert!(throttles(
            &Method::POST,
            "/auth/confirmation",
            "203.0.113.9".parse().unwrap(),
            &confirmation,
            &identity,
        )
        .iter()
        .any(|item| item.name == "throttle_email_confirmations/email"
            && item.discriminator == "foobar@example.com"));
        assert!(path_matches("/auth/password.json", "/auth/password"));
        assert!(!path_matches("/auth/password/reset", "/auth/password"));
    }

    #[test]
    fn api_responses_report_the_throttle_with_the_fewest_requests_left() {
        let now = Utc.with_ymd_and_hms(2026, 8, 9, 12, 1, 2).unwrap()
            + chrono::Duration::microseconds(345_678);
        let throttle = |name, limit, period| Throttle {
            name,
            discriminator: "1".to_owned(),
            limit,
            period,
        };
        let counted = [
            (throttle("throttle_authenticated_api", 1_500, 300), 12),
            (throttle("throttle_per_token_api", 300, 300), 12),
            (throttle("throttle_api_delete", 30, 1_800), 4),
        ];
        let headers = |response: &Response| {
            [
                "x-ratelimit-limit",
                "x-ratelimit-remaining",
                "x-ratelimit-reset",
            ]
            .map(|name| response.headers()[name].to_str().unwrap().to_owned())
        };

        let mut response = StatusCode::OK.into_response();
        apply_rate_limit_headers(&mut response, &counted, now);
        assert_eq!(
            headers(&response),
            ["30", "26", "2026-08-09T12:30:00.345678Z"]
        );

        // An action's own limit (override_rate_limit_headers) stands when it leaves fewer.
        let mut response = StatusCode::OK.into_response();
        for (name, value) in [
            ("x-ratelimit-limit", "300"),
            ("x-ratelimit-remaining", "3"),
            ("x-ratelimit-reset", "2026-08-09T15:00:00.000000Z"),
        ] {
            response
                .headers_mut()
                .insert(name, HeaderValue::from_static(value));
        }
        apply_rate_limit_headers(&mut response, &counted, now);
        assert_eq!(
            headers(&response),
            ["300", "3", "2026-08-09T15:00:00.000000Z"]
        );

        // ... and gives way when it leaves more.
        response
            .headers_mut()
            .insert("x-ratelimit-remaining", HeaderValue::from_static("250"));
        apply_rate_limit_headers(&mut response, &counted, now);
        assert_eq!(
            headers(&response),
            ["30", "26", "2026-08-09T12:30:00.345678Z"]
        );

        let mut response = StatusCode::OK.into_response();
        apply_rate_limit_headers(&mut response, &[], now);
        assert!(response.headers().get("x-ratelimit-limit").is_none());
    }

    #[tokio::test]
    async fn throttled_response_matches_the_initializer() {
        let now = Utc.with_ymd_and_hms(2026, 8, 9, 12, 1, 2).unwrap()
            + chrono::Duration::microseconds(345_678);
        let response = throttled(
            &Throttle {
                name: "x",
                discriminator: "y".to_owned(),
                limit: 25,
                period: 300,
            },
            now,
        );
        assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(response.headers()[CONTENT_TYPE], "application/json");
        assert_eq!(response.headers()["x-ratelimit-limit"], "25");
        assert_eq!(response.headers()["x-ratelimit-remaining"], "0");
        assert_eq!(
            response.headers()["x-ratelimit-reset"],
            "2026-08-09T12:05:00.345678Z"
        );
        let body = to_bytes(response.into_body(), 1024).await.unwrap();
        assert_eq!(body, r#"{"error":"Too many requests"}"#);
    }
}
