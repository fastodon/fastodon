use crate::support::action_dispatch::mime::Negotiation;

#[derive(Debug, Clone, Default)]
pub struct RequestTarget {
    pub path: String,
    pub route_format: Option<String>,
    pub accept: Option<String>,
    pub content_type: Option<String>,
    pub xhr: bool,
}

impl RequestTarget {
    pub fn from_request(request: &axum::extract::Request) -> Self {
        let uri = request
            .extensions()
            .get::<axum::extract::OriginalUri>()
            .map(|uri| &uri.0)
            .unwrap_or_else(|| request.uri());
        let headers = request.headers();
        let header = |name: &str| {
            headers
                .get(name)
                .and_then(|value| value.to_str().ok())
                .map(str::to_owned)
        };
        Self {
            path: uri.path().to_owned(),
            route_format: request
                .extensions()
                .get::<crate::config::route_recognition::RouteFormat>()
                .map(|format| format.0.clone()),
            accept: header("accept"),
            content_type: header("content-type"),
            xhr: crate::support::action_dispatch::mime::is_xhr(
                header("x-requested-with").as_deref(),
            ),
        }
    }

    pub fn negotiation(&self) -> Negotiation<'_> {
        Negotiation {
            route_format: self.route_format.as_deref(),
            accept: self.accept.as_deref(),
            content_type: self.content_type.as_deref(),
            xhr: self.xhr,
            path: &self.path,
        }
    }
}

tokio::task_local! {
    static REQUEST_TARGET: RequestTarget;
}

pub async fn scope_request<F>(target: RequestTarget, future: F) -> F::Output
where
    F: std::future::Future,
{
    REQUEST_TARGET.scope(target, future).await
}

pub fn current() -> RequestTarget {
    REQUEST_TARGET
        .try_with(Clone::clone)
        .unwrap_or_else(|_| RequestTarget::default())
}

pub async fn wrap_request(
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    let target = RequestTarget::from_request(&request);
    scope_request(target, next.run(request)).await
}
