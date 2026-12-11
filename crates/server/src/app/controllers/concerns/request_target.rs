use std::borrow::Cow;
use std::sync::Arc;

use axum::http::HeaderMap;

use crate::support::action_dispatch::mime::Negotiation;

#[derive(Debug, Clone, Default)]
pub struct RequestTarget {
    pub path: String,
    pub route_format: Option<String>,
    pub accept: Option<String>,
    pub content_type: Option<String>,
    pub xhr: bool,
    /// Propshaft's `_secure_subresource_integrity_context?`: `request.local? || request.ssl?`.
    pub secure: bool,
}

impl RequestTarget {
    pub fn from_request(request: &axum::extract::Request, env: &crate::config::Env) -> Self {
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
            secure: ssl(request) || local(request, env),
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

/// The request's `secure` alone, without copying the rest; outside a request, not secure.
pub fn secure() -> bool {
    REQUEST_TARGET
        .try_with(|target| target.secure)
        .unwrap_or(false)
}

pub async fn wrap_request(
    axum::extract::State(env): axum::extract::State<Arc<crate::config::Env>>,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    let target = RequestTarget::from_request(&request, &env);
    scope_request(target, next.run(request)).await
}

/// A header as Rack's env holds it: its values joined by `, `.
fn joined<'a>(headers: &'a HeaderMap, name: &str) -> Option<Cow<'a, str>> {
    let mut values = headers
        .get_all(name)
        .iter()
        .filter_map(|value| value.to_str().ok());
    let first = values.next()?;
    Some(match values.next() {
        None => Cow::Borrowed(first),
        Some(second) => {
            let mut all = format!("{first}, {second}");
            for value in values {
                all.push_str(", ");
                all.push_str(value);
            }
            Cow::Owned(all)
        }
    })
}

/// `Rack::Request#ssl?`, with the scheme `RequestEnv` gives the request.
fn ssl(request: &axum::extract::Request) -> bool {
    let headers = request.headers();
    let forwarded = [
        ("HTTP_X_FORWARDED_SSL", joined(headers, "x-forwarded-ssl")),
        (
            "HTTP_X_FORWARDED_PROTO",
            joined(headers, "x-forwarded-proto"),
        ),
        (
            "HTTP_X_FORWARDED_SCHEME",
            joined(headers, "x-forwarded-scheme"),
        ),
        ("HTTP_FORWARDED", joined(headers, "forwarded")),
    ];
    let scheme = crate::vendor::rack_request::scheme(|key| {
        forwarded
            .iter()
            .find(|(name, _)| *name == key)
            .and_then(|(_, value)| value.as_deref())
    })
    .or_else(|| request.uri().scheme_str().map(str::to_owned));
    matches!(scheme.as_deref(), Some("https" | "wss"))
}

/// `ActionDispatch::Request#local?`: both the peer and the client it names are this host.
fn local(request: &axum::extract::Request, env: &crate::config::Env) -> bool {
    use crate::support::action_dispatch::remote_ip;

    let Some(peer) = request
        .extensions()
        .get::<axum::extract::ConnectInfo<std::net::SocketAddr>>()
        .map(|info| info.0.ip().to_string())
    else {
        return false;
    };
    if !localhost(&peer) {
        return false;
    }
    let headers = request.headers();
    let (client_ip, x_forwarded_for, forwarded) = (
        joined(headers, "client-ip"),
        joined(headers, "x-forwarded-for"),
        joined(headers, "forwarded"),
    );
    remote_ip::trusted_proxies_for_env(env)
        .and_then(|proxies| {
            remote_ip::calculate_ip(
                &peer,
                &remote_ip::Headers {
                    client_ip: client_ip.as_deref(),
                    x_forwarded_for: x_forwarded_for.as_deref(),
                    forwarded: forwarded.as_deref(),
                },
                true,
                &proxies,
            )
        })
        .is_ok_and(|ip| localhost(&ip))
}

/// `ActionDispatch::Request::LOCALHOST`.
fn localhost(ip: &str) -> bool {
    let digits =
        |part: &str| (1..=3).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_digit());
    ip == "::1"
        || ip
            .strip_prefix("0:0:0:0:0:0:0:1")
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('%'))
        || ip.strip_prefix("127.").is_some_and(|rest| {
            let parts: Vec<&str> = rest.split('.').collect();
            parts.len() == 3 && parts.iter().all(|part| digits(part))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secure(peer: &str, headers: &[(&str, &str)]) -> bool {
        let mut request = axum::extract::Request::builder().uri("/about");
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let mut request = request.body(axum::body::Body::empty()).unwrap();
        request
            .extensions_mut()
            .insert(axum::extract::ConnectInfo(std::net::SocketAddr::new(
                peer.parse().unwrap(),
                443,
            )));
        RequestTarget::from_request(&request, &crate::config::Env::new()).secure
    }

    #[test]
    fn a_request_is_secure_over_https_or_from_this_host() {
        assert!(secure("203.0.113.9", &[("x-forwarded-proto", "https")]));
        assert!(secure("203.0.113.9", &[("forwarded", "proto=https")]));
        assert!(secure("203.0.113.9", &[("x-forwarded-ssl", "on")]));
        assert!(!secure("203.0.113.9", &[]));
        assert!(!secure("203.0.113.9", &[("x-forwarded-proto", "http")]));
        assert!(secure("127.0.0.1", &[]));
        assert!(secure("::1", &[("x-forwarded-for", "127.0.0.1")]));
        assert!(!secure("127.0.0.1", &[("x-forwarded-for", "203.0.113.9")]));
    }

    #[test]
    fn localhost_is_rails_pattern() {
        for ip in [
            "127.0.0.1",
            "127.255.1.10",
            "::1",
            "0:0:0:0:0:0:0:1",
            "0:0:0:0:0:0:0:1%lo0",
        ] {
            assert!(localhost(ip), "{ip}");
        }
        for ip in [
            "127.0.0.1.5",
            "127.0.0",
            "127.0.0.1000",
            "::ffff:127.0.0.1",
            "10.0.0.1",
            "",
        ] {
            assert!(!localhost(ip), "{ip}");
        }
    }
}
