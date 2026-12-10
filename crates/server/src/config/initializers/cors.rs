use axum::extract::Request;
use axum::http::header::{HeaderName, HeaderValue, ORIGIN, VARY};
use axum::http::{Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::Router;

pub const API_METHODS: &str = "POST, PUT, DELETE, GET, PATCH, OPTIONS";
pub const GET_METHODS: &str = "GET";
pub const API_EXPOSE: &str = "Link, Mastodon-Async-Refresh, X-RateLimit-Reset, X-RateLimit-Limit, X-RateLimit-Remaining, X-Request-Id";
pub const MAX_AGE: &str = "7200";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rule {
    pub methods: &'static str,
    pub expose: &'static str,
}

pub fn rule(path: &str) -> Option<Rule> {
    let public_get = path.starts_with("/.well-known/")
        || path.starts_with("/nodeinfo/")
        || path
            .strip_prefix("/@")
            .is_some_and(|username| !username.is_empty() && !username.contains('/'))
        || path
            .strip_prefix("/users/")
            .is_some_and(|username| !username.is_empty() && !username.contains('/'));
    if public_get {
        return Some(Rule {
            methods: GET_METHODS,
            expose: "",
        });
    }
    if path.starts_with("/api/") {
        return Some(Rule {
            methods: API_METHODS,
            expose: API_EXPOSE,
        });
    }
    match path {
        "/oauth/token" | "/oauth/revoke" => Some(Rule {
            methods: "POST",
            expose: "",
        }),
        "/oauth/userinfo" => Some(Rule {
            methods: "GET, POST",
            expose: "",
        }),
        _ => None,
    }
}

pub fn wrap(router: Router) -> Router {
    router.layer(axum::middleware::from_fn(apply))
}

async fn apply(request: Request, next: Next) -> Response {
    if !request.headers().contains_key(ORIGIN) {
        return next.run(request).await;
    }
    let requested_method = request
        .headers()
        .get("access-control-request-method")
        .and_then(|value| value.to_str().ok());
    let preflight_request = request.method() == Method::OPTIONS && requested_method.is_some();
    let Some(rule) = rule(request.uri().path()) else {
        return if preflight_request {
            StatusCode::OK.into_response()
        } else {
            next.run(request).await
        };
    };
    let preflight = preflight_request
        && requested_method.is_some_and(|method| {
            rule.methods
                .split(", ")
                .any(|allowed| allowed.eq_ignore_ascii_case(method))
        });
    if preflight_request && !preflight {
        return StatusCode::OK.into_response();
    }
    let requested_headers = request
        .headers()
        .get("access-control-request-headers")
        .cloned();
    let mut response = if preflight {
        StatusCode::OK.into_response()
    } else {
        next.run(request).await
    };
    let headers = response.headers_mut();
    headers.insert(
        HeaderName::from_static("access-control-allow-origin"),
        HeaderValue::from_static("*"),
    );
    headers.insert(
        HeaderName::from_static("access-control-allow-methods"),
        HeaderValue::from_static(rule.methods),
    );
    headers.insert(
        HeaderName::from_static("access-control-expose-headers"),
        HeaderValue::from_static(rule.expose),
    );
    headers.insert(
        HeaderName::from_static("access-control-max-age"),
        HeaderValue::from_static(MAX_AGE),
    );
    if preflight {
        if let Some(value) = requested_headers {
            headers.insert(
                HeaderName::from_static("access-control-allow-headers"),
                value,
            );
        }
    } else {
        match headers.get(VARY).and_then(|value| value.to_str().ok()) {
            Some(value) if value.split(',').any(|part| part.trim() == "Origin") => {}
            Some(value) => {
                if let Ok(value) = HeaderValue::from_str(&format!("{value}, Origin")) {
                    headers.insert(VARY, value);
                }
            }
            None => {
                headers.insert(VARY, HeaderValue::from_static("Origin"));
            }
        }
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::routing::get;
    use tower::ServiceExt;

    #[test]
    fn route_rules_match_the_initializer() {
        assert_eq!(rule("/.well-known/nodeinfo").unwrap().methods, GET_METHODS);
        assert_eq!(rule("/nodeinfo/2.0").unwrap().methods, GET_METHODS);
        assert_eq!(rule("/@alice").unwrap().methods, GET_METHODS);
        assert_eq!(rule("/users/alice").unwrap().methods, GET_METHODS);
        assert_eq!(rule("/api/v1/statuses").unwrap().expose, API_EXPOSE);
        assert_eq!(rule("/oauth/token").unwrap().methods, "POST");
        assert_eq!(rule("/oauth/userinfo").unwrap().methods, "GET, POST");
        assert_eq!(rule("/users/alice/followers"), None);
    }

    #[tokio::test]
    async fn api_preflight_has_the_rack_cors_headers() {
        let app = wrap(Router::new().route("/api/v1/statuses", get(|| async { "ok" })));
        let response = app
            .oneshot(
                Request::builder()
                    .method(Method::OPTIONS)
                    .uri("/api/v1/statuses")
                    .header(ORIGIN, "https://client.example")
                    .header("access-control-request-method", "POST")
                    .header(
                        "access-control-request-headers",
                        "authorization,content-type",
                    )
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()["access-control-allow-origin"], "*");
        assert_eq!(
            response.headers()["access-control-allow-methods"],
            API_METHODS
        );
        assert_eq!(
            response.headers()["access-control-expose-headers"],
            API_EXPOSE
        );
        assert_eq!(response.headers()["access-control-max-age"], MAX_AGE);
        assert_eq!(
            response.headers()["access-control-allow-headers"],
            "authorization,content-type"
        );
        assert!(!response.headers().contains_key(VARY));
    }

    #[tokio::test]
    async fn invalid_and_unmatched_preflights_are_empty_successes() {
        let app = wrap(Router::new());
        for (path, method) in [("/api/v1/statuses", "TRACE"), ("/other", "GET")] {
            let response = app
                .clone()
                .oneshot(
                    Request::builder()
                        .method(Method::OPTIONS)
                        .uri(path)
                        .header(ORIGIN, "https://client.example")
                        .header("access-control-request-method", method)
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            assert!(!response
                .headers()
                .contains_key("access-control-allow-origin"));
        }
    }
}
