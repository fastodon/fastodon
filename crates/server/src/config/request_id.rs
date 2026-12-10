use crate::vendor::ruby_string::is_blank;
use std::time::Instant;

use axum::extract::Request;
use axum::http::HeaderValue;
use axum::middleware::Next;
use axum::response::Response;
use axum::Router;
use tracing::Instrument;
use tracing_opentelemetry::OpenTelemetrySpanExt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestId(pub String);

pub fn wrap(router: Router, rails_env: super::RailsEnv) -> Router {
    router.layer(axum::middleware::from_fn(move |request, next| {
        apply(request, next, rails_env)
    }))
}

async fn apply(mut request: Request, next: Next, rails_env: super::RailsEnv) -> Response {
    let request_id = make_request_id(
        request
            .headers()
            .get("x-request-id")
            .and_then(|value| value.to_str().ok()),
    );
    let method = request.method().clone();
    let path = request.uri().path().to_owned();
    request
        .extensions_mut()
        .insert(RequestId(request_id.clone()));
    let started = Instant::now();
    let mut response = if path == "/health" {
        next.run(request).await
    } else {
        let parent = opentelemetry::global::get_text_map_propagator(|propagator| {
            propagator.extract(&HeaderExtractor(request.headers()))
        });
        let span = tracing::info_span!(
            "request",
            otel.kind = "server",
            otel.name = format!("{} {}", method.as_str(), path),
            request_id = request_id,
            http.request.method = method.as_str(),
            url.path = path,
            activitypub.activity.id = tracing::field::Empty,
            activitypub.activity.type = tracing::field::Empty,
            app.endpoint.deprecated = tracing::field::Empty
        );
        let _ = span.set_parent(parent);
        next.run(request).instrument(span).await
    };
    if let Ok(value) = HeaderValue::from_str(&request_id) {
        response.headers_mut().insert("x-request-id", value);
    }
    if !(rails_env.is_production() && path == "/health") {
        tracing::info!(
            request_id = request_id,
            method = method.as_str(),
            path,
            status = response.status().as_u16(),
            duration_ms = started.elapsed().as_secs_f64() * 1000.0,
            "request"
        );
    }
    response
}

struct HeaderExtractor<'a>(&'a axum::http::HeaderMap);

impl opentelemetry::propagation::Extractor for HeaderExtractor<'_> {
    fn get(&self, key: &str) -> Option<&str> {
        self.0.get(key).and_then(|value| value.to_str().ok())
    }

    fn keys(&self) -> Vec<&str> {
        self.0.keys().map(axum::http::HeaderName::as_str).collect()
    }
}

fn make_request_id(value: Option<&str>) -> String {
    match value.filter(|value| !is_blank(value)) {
        Some(value) => value
            .chars()
            .filter(|character| {
                character.is_ascii_alphanumeric() || matches!(character, '_' | '-' | '@')
            })
            .take(255)
            .collect(),
        None => crate::vendor::secure_random::uuid(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::routing::get;
    use tower::ServiceExt;

    #[tokio::test]
    async fn request_id_matches_action_dispatch() {
        let app = wrap(
            Router::new().route("/", get(|| async { "ok" })),
            super::super::RailsEnv::Test,
        );
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/")
                    .header("x-request-id", " a/b_c-1@x! ")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.headers()["x-request-id"], "ab_c-1@x");
        let response = app
            .oneshot(Request::builder().uri("/").body(Body::empty()).unwrap())
            .await
            .unwrap();
        let generated = response.headers()["x-request-id"].to_str().unwrap();
        assert_eq!(generated.len(), 36);
        assert_eq!(generated.matches('-').count(), 4);
    }
}
