use axum::body::Body;
use axum::extract::Request;
use axum::http::header::{CONTENT_TYPE, HOST, LOCATION, SET_COOKIE};
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::Router;

use super::RailsEnv;

pub const HSTS: &str = "max-age=63072000; includeSubDomains";

pub fn wrap(router: Router, rails_env: RailsEnv) -> Router {
    if rails_env.is_production() {
        router.layer(axum::middleware::from_fn(apply))
    } else {
        router
    }
}

async fn apply(request: Request, next: Next) -> Response {
    let excluded = redirect_excluded(&request);
    let (parts, body) = request.into_parts();
    let request_env =
        crate::support::action_dispatch::request::RequestEnv::build(&parts, Vec::new(), None);
    let rack_request = request_env.rack_request();
    let ssl = matches!(rack_request.scheme().as_deref(), Some("https" | "wss"));
    let method = parts.method.clone();
    let request = Request::from_parts(parts, body);
    if !ssl && !excluded {
        return redirect(&rack_request, &method);
    }
    let mut response = next.run(request).await;
    let frameable = response.extensions().get::<Frameable>().is_some();
    apply_default_headers(response.headers_mut(), frameable);
    if ssl {
        response
            .headers_mut()
            .entry("strict-transport-security")
            .or_insert(HeaderValue::from_static(HSTS));
        if !excluded {
            secure_cookies(response.headers_mut());
        }
    }
    response
}

fn redirect_excluded(request: &Request) -> bool {
    request.uri().path().starts_with("/health")
        || request
            .headers()
            .get(HOST)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|host| host.ends_with(".onion") || host.ends_with(".i2p"))
}

fn redirect(request: &crate::vendor::linzer::RackRequest, method: &Method) -> Response {
    let status = if matches!(*method, Method::GET | Method::HEAD) {
        StatusCode::MOVED_PERMANENTLY
    } else {
        StatusCode::TEMPORARY_REDIRECT
    };
    let port = request.port();
    let host = request.host().unwrap_or_default();
    let location = if matches!(port, 80 | 443) {
        format!("https://{host}{}", request.fullpath())
    } else {
        format!("https://{host}:{port}{}", request.fullpath())
    };
    let mut response = (status, Body::empty()).into_response();
    response.headers_mut().insert(
        CONTENT_TYPE,
        HeaderValue::from_static("text/html; charset=utf-8"),
    );
    if let Ok(value) = HeaderValue::from_str(&location) {
        response.headers_mut().insert(LOCATION, value);
    }
    response
}

/// Marks a response that deletes X-Frame-Options from the defaults, as Rails' embeds do.
#[derive(Clone, Copy)]
pub struct Frameable;

fn apply_default_headers(headers: &mut HeaderMap, frameable: bool) {
    for (name, value) in [
        ("server", "Mastodon"),
        ("x-frame-options", "DENY"),
        ("x-content-type-options", "nosniff"),
        ("x-xss-protection", "0"),
        ("referrer-policy", "same-origin"),
    ] {
        if frameable && name == "x-frame-options" {
            continue;
        }
        headers
            .entry(HeaderName::from_static(name))
            .or_insert(HeaderValue::from_static(value));
    }
}

fn secure_cookies(headers: &mut HeaderMap) {
    let cookies = headers
        .get_all(SET_COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .map(|cookie| {
            if cookie
                .split(';')
                .any(|part| part.trim().eq_ignore_ascii_case("secure"))
            {
                cookie.to_owned()
            } else {
                format!("{cookie}; secure")
            }
        })
        .collect::<Vec<_>>();
    if cookies.is_empty() {
        return;
    }
    headers.remove(SET_COOKIE);
    for cookie in cookies {
        if let Ok(value) = HeaderValue::from_str(&cookie) {
            headers.append(SET_COOKIE, value);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::routing::any;
    use tower::ServiceExt;

    #[tokio::test]
    async fn production_ssl_contract_matches_rails() {
        let app = wrap(
            Router::new().fallback(any(|| async {
                let mut response = "ok".into_response();
                response
                    .headers_mut()
                    .append(SET_COOKIE, HeaderValue::from_static("a=1; Path=/"));
                response
                    .headers_mut()
                    .append(SET_COOKIE, HeaderValue::from_static("b=2; Secure"));
                response
            })),
            RailsEnv::Production,
        );
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/path?q=1")
                    .header(HOST, "example.com")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::MOVED_PERMANENTLY);
        assert_eq!(response.headers()[LOCATION], "https://example.com/path?q=1");
        assert_eq!(response.headers()[CONTENT_TYPE], "text/html; charset=utf-8");
        assert!(!response.headers().contains_key("server"));

        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri("/path")
                    .header(HOST, "example.com:3000")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::TEMPORARY_REDIRECT);
        assert_eq!(
            response.headers()[LOCATION],
            "https://example.com:3000/path"
        );

        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/path")
                    .header(HOST, "example.com")
                    .header("x-forwarded-proto", "https")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()["strict-transport-security"], HSTS);
        assert_eq!(response.headers()["server"], "Mastodon");
        assert_eq!(response.headers()["x-frame-options"], "DENY");
        let cookies = response
            .headers()
            .get_all(SET_COOKIE)
            .iter()
            .map(|value| value.to_str().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(cookies, ["a=1; Path=/; secure", "b=2; Secure"]);

        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/health/deep")
                    .header(HOST, "example.com")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert!(!response.headers().contains_key("strict-transport-security"));

        let response = app
            .oneshot(
                Request::builder()
                    .uri("/path")
                    .header(HOST, "hidden.onion")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
    }
}
