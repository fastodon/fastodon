use axum::extract::Request;
use axum::http::header::{CONTENT_LENGTH, CONTENT_TYPE};
use axum::http::{HeaderValue, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::Router;
use regex::Regex;

pub const RESPONSE_STATUS: StatusCode = StatusCode::FORBIDDEN;

pub const EXCLUDED_PATH: &str = "/health";

#[derive(Debug, Clone)]
enum Rule {
    Pattern(Regex),
}

#[derive(Debug, Clone, Default)]
pub struct Permissions {
    rules: Vec<Rule>,
}

impl Permissions {
    pub fn resolve(env: &crate::config::Env, rails_env: crate::config::RailsEnv) -> Self {
        if rails_env.is_test() {
            return Self::default();
        }

        let mut rules = Vec::new();

        let hosts = crate::config::hosts::Hosts::resolve(env, rails_env);
        let mut names = vec![hosts.local_domain, hosts.web_domain];
        names.extend(hosts.alternate_domains);
        for name in names {
            if !name.is_empty() {
                rules.push(Rule::Pattern(string_rule(&name)));
            }
        }

        Self { rules }
    }

    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }

    pub fn allows(&self, host: &str) -> bool {
        self.rules.iter().any(|rule| match rule {
            Rule::Pattern(pattern) => pattern.is_match(host),
        })
    }
}

fn string_rule(host: &str) -> Regex {
    let body = match host.strip_prefix('.') {
        Some(rest) => format!("(?:[a-z0-9-]+\\.)?{}", regex::escape(rest)),
        None => regex::escape(host),
    };
    Regex::new(&format!("(?i-u)\\A{body}(?::[0-9]+)?\\z"))
        .expect("host authorization pattern is valid")
}

fn forwarded_host(headers: &axum::http::HeaderMap) -> Option<&str> {
    let raw = headers.get("x-forwarded-host")?.to_str().ok()?;
    let last = raw.rsplit(',').next()?.trim_start_matches(' ');
    (!last.is_empty()).then_some(last)
}

fn blocked(permissions: &Permissions, request: &Request) -> bool {
    let host = request
        .headers()
        .get(axum::http::header::HOST)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    if !permissions.allows(host) {
        return true;
    }
    forwarded_host(request.headers()).is_some_and(|host| !permissions.allows(host))
}

fn refusal(request: &Request) -> Response {
    let xhr = request
        .headers()
        .get("x-requested-with")
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value == "XMLHttpRequest");
    let format = if xhr { "text/plain" } else { "text/html" };
    let mut response = RESPONSE_STATUS.into_response();
    if let Ok(value) = HeaderValue::from_str(&format!("{format}; charset=utf-8")) {
        response.headers_mut().insert(CONTENT_TYPE, value);
    }
    response
        .headers_mut()
        .insert(CONTENT_LENGTH, HeaderValue::from_static("0"));
    response
}

pub fn wrap(router: Router, permissions: Permissions) -> Router {
    if permissions.is_empty() {
        return router;
    }
    let permissions = std::sync::Arc::new(permissions);
    router.layer(axum::middleware::from_fn(move |request, next| {
        apply(request, next, permissions.clone())
    }))
}

async fn apply(request: Request, next: Next, permissions: std::sync::Arc<Permissions>) -> Response {
    if request.uri().path() == EXCLUDED_PATH || !blocked(&permissions, &request) {
        return next.run(request).await;
    }
    refusal(&request)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::RailsEnv;

    use crate::config::env::from_pairs as env;

    #[test]
    fn the_test_environment_leaves_every_host_allowed() {
        let permissions =
            Permissions::resolve(&env(&[("LOCAL_DOMAIN", "a.example")]), RailsEnv::Test);
        assert!(permissions.is_empty());
    }

    #[test]
    fn a_configured_domain_matches_case_insensitively_and_with_any_port() {
        let permissions = Permissions::resolve(
            &env(&[
                ("LOCAL_DOMAIN", "a.example"),
                ("WEB_DOMAIN", "w.example"),
                ("ALTERNATE_DOMAINS", "alt.example"),
            ]),
            RailsEnv::Production,
        );
        assert!(permissions.allows("a.example"));
        assert!(permissions.allows("A.EXAMPLE"));
        assert!(permissions.allows("a.example:8080"));
        assert!(permissions.allows("w.example"));
        assert!(permissions.allows("alt.example"));
        assert!(!permissions.allows("evil.example"));
        assert!(!permissions.allows("a.example.evil"));
        assert!(!permissions.allows("sub.a.example"));
    }

    #[test]
    fn only_the_last_forwarded_host_is_checked() {
        let mut headers = axum::http::HeaderMap::new();
        headers.insert(
            "x-forwarded-host",
            HeaderValue::from_static("a.example, b.example"),
        );
        assert_eq!(forwarded_host(&headers), Some("b.example"));
        headers.insert("x-forwarded-host", HeaderValue::from_static("a.example"));
        assert_eq!(forwarded_host(&headers), Some("a.example"));
    }
}
