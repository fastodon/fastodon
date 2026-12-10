use std::collections::BTreeMap;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use axum::extract::{Request, State};
use axum::middleware::Next;
use axum::response::Response;
use axum::Router;

use crate::support::mastodon::prometheus_exporter::local_server::Runtime;

pub fn wrap(router: Router, runtime: Runtime) -> Router {
    if !runtime.enabled() {
        return router;
    }
    router.layer(axum::middleware::from_fn_with_state(runtime, measure))
}

async fn measure(State(runtime): State<Runtime>, request: Request, next: Next) -> Response {
    let queue_time = queue_time(&request);
    let labels = if runtime.detailed() {
        route_labels(&request)
    } else {
        BTreeMap::new()
    };
    let started = Instant::now();
    let response = next.run(request).await;
    runtime.record(
        queue_time,
        response.status().as_u16(),
        started.elapsed(),
        labels,
    );
    response
}

fn route_labels(request: &Request) -> BTreeMap<String, String> {
    let mut labels = BTreeMap::new();
    if request.method() == axum::http::Method::OPTIONS
        && request
            .headers()
            .contains_key("access-control-request-method")
    {
        labels.insert("action".to_owned(), "preflight".to_owned());
        labels.insert("controller".to_owned(), "preflight".to_owned());
        return labels;
    }
    let params = crate::config::recognize_path(request.uri().path(), request.method().as_str())
        .or_else(|| {
            (request.method() == axum::http::Method::HEAD)
                .then(|| crate::config::recognize_path(request.uri().path(), "GET"))
                .flatten()
        });
    labels.insert(
        "action".to_owned(),
        params
            .as_ref()
            .and_then(|params| params.get("action"))
            .cloned()
            .unwrap_or_else(|| "other".to_owned()),
    );
    labels.insert(
        "controller".to_owned(),
        params
            .as_ref()
            .and_then(|params| params.get("controller"))
            .cloned()
            .unwrap_or_else(|| "other".to_owned()),
    );
    labels
}

fn queue_time(request: &Request) -> Option<f64> {
    let start = request
        .headers()
        .get("x-request-start")
        .or_else(|| request.headers().get("x-queue-start"))
        .and_then(|value| value.to_str().ok())
        .filter(|value| !value.is_empty())
        .and_then(parse_queue_start)
        .or_else(|| {
            request
                .headers()
                .get("x-amzn-trace-id")
                .and_then(|value| value.to_str().ok())
                .and_then(parse_amazon_start)
        })?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_secs_f64();
    (now >= start).then_some(now - start)
}

fn parse_queue_start(value: &str) -> Option<f64> {
    let digits = value.replace("t=", "").replace('.', "");
    let mut characters = digits.chars();
    let whole: String = characters.by_ref().take(10).collect();
    let fraction: String = characters.take(13).collect();
    Some(crate::vendor::ruby_coerce::to_f(&format!(
        "{whole}.{fraction}"
    )))
}

fn parse_amazon_start(value: &str) -> Option<f64> {
    let root = value.split("Root=").last()?;
    let timestamp = root.split('-').nth(1)?;
    u64::from_str_radix(timestamp, 16)
        .ok()
        .map(|value| value as f64)
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::Request;

    use super::*;

    #[test]
    fn queue_headers_and_route_labels_follow_the_ruby_middleware() {
        assert_eq!(parse_queue_start("t=1723123456789"), Some(1723123456.789));
        assert_eq!(
            parse_queue_start("1723123456789123"),
            Some(1723123456.789123)
        );
        assert_eq!(parse_queue_start("1723123456.789"), Some(1723123456.789));
        assert_eq!(parse_queue_start("123"), Some(123.0));
        assert_eq!(parse_queue_start("not-a-number"), Some(0.0));
        assert_eq!(
            parse_amazon_start("Root=1-66b4be00-deadbeef"),
            Some(1723121152.0)
        );
        assert_eq!(parse_amazon_start("malformed"), None);

        let request = Request::post("/api/v1/statuses")
            .body(Body::empty())
            .unwrap();
        assert_eq!(
            route_labels(&request),
            BTreeMap::from([
                ("action".to_owned(), "create".to_owned()),
                ("controller".to_owned(), "api/v1/statuses".to_owned()),
            ])
        );

        let preflight = Request::options("/api/v1/statuses")
            .header("access-control-request-method", "POST")
            .body(Body::empty())
            .unwrap();
        assert_eq!(
            route_labels(&preflight),
            BTreeMap::from([
                ("action".to_owned(), "preflight".to_owned()),
                ("controller".to_owned(), "preflight".to_owned()),
            ])
        );
    }
}
