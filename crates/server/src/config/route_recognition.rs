use std::collections::BTreeMap;
use std::sync::OnceLock;

use regex::{Regex, RegexSet, RegexSetBuilder};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouteFormat(pub String);

pub type Params = BTreeMap<String, String>;

struct GeneratedRoute {
    spec: &'static str,
    verb: &'static str,
    controller: Option<&'static str>,
    action: Option<&'static str>,
    defaults: &'static [(&'static str, &'static str)],
    constraints: &'static [GeneratedConstraint],
    dispatcher: bool,
    lambda_by_format: Option<&'static [(&'static str, bool)]>,
}

struct GeneratedConstraint {
    name: &'static str,
    kind: &'static str,
    source: &'static str,
}

include!("route_table.rs");

pub const fn route_count() -> usize {
    GENERATED_ROUTES.len()
}

struct Compiled {
    route: &'static GeneratedRoute,
    pattern: String,
    /// The route's own regex, for its captures. The set finds the candidate routes, so
    /// this is built on the route's first match: compiling all ~800 up front held
    /// ~40 MB, mostly one-pass DFAs, for routes a server may never see.
    regex: OnceLock<Option<Regex>>,
}

impl Compiled {
    fn regex(&self) -> Option<&Regex> {
        self.regex
            .get_or_init(|| Regex::new(&self.pattern).ok())
            .as_ref()
    }
}

fn route_set(routes: &[Compiled]) -> Result<RegexSet, regex::Error> {
    RegexSetBuilder::new(routes.iter().map(|entry| entry.pattern.as_str()))
        .size_limit(usize::MAX)
        // The lazy DFA cache, one per thread matching at once: every request is matched,
        // so its cap bounds memory under load. Replaying the Rails route corpus 8-way, 2 MiB
        // (the regex default) cost no CPU against 64 MiB.
        .dfa_size_limit(2 << 20)
        .build()
}

fn compiled() -> &'static (Vec<Compiled>, RegexSet) {
    static COMPILED: OnceLock<(Vec<Compiled>, RegexSet)> = OnceLock::new();
    COMPILED.get_or_init(|| {
        let mut routes: Vec<Compiled> = GENERATED_ROUTES
            .iter()
            .filter_map(|route| {
                spec_to_regex(route.spec, route.constraints).map(|pattern| Compiled {
                    route,
                    pattern,
                    regex: OnceLock::new(),
                })
            })
            .collect();
        let set = route_set(&routes).unwrap_or_else(|_| {
            // A pattern the regex crate refuses is left out, as an uncompilable route was.
            routes.retain(|entry| entry.regex().is_some());
            route_set(&routes).expect("compiled route patterns form a set")
        });
        (routes, set)
    })
}

pub fn uncompilable_route_count() -> usize {
    let compilable = compiled()
        .0
        .iter()
        .filter(|entry| entry.regex().is_some())
        .count();
    GENERATED_ROUTES.len() - compilable
}

pub fn normalize_path(path: &str) -> String {
    let mut out = String::with_capacity(path.len() + 1);
    out.push('/');
    for ch in path.chars() {
        if ch == '/' && out.ends_with('/') {
            continue;
        }
        out.push(ch);
    }
    while out.len() > 1 && out.ends_with('/') {
        out.pop();
    }
    uppercase_escapes(&out)
}

fn uppercase_escapes(path: &str) -> String {
    let bytes = path.as_bytes();
    let mut out = String::with_capacity(path.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && bytes[i + 1].is_ascii_hexdigit()
            && bytes[i + 2].is_ascii_hexdigit()
            && (bytes[i + 1].is_ascii_lowercase() || bytes[i + 2].is_ascii_lowercase())
        {
            out.push('%');
            out.push(bytes[i + 1].to_ascii_uppercase() as char);
            out.push(bytes[i + 2].to_ascii_uppercase() as char);
            i += 3;
        } else {
            out.push(bytes[i] as char);
            i += 1;
        }
    }
    out
}

fn path_info(input: &str) -> String {
    if !input.contains("://") {
        return normalize_path(input);
    }
    let after_scheme = match input.find("://") {
        Some(at) => &input[at + 3..],
        None => input,
    };
    let path = match after_scheme.find('/') {
        Some(at) => &after_scheme[at..],
        None => "/",
    };
    let path = path.split(['?', '#']).next().unwrap_or("/");
    if path.is_empty() {
        "/".to_owned()
    } else {
        path.to_owned()
    }
}

const DEFAULT_SEGMENT: &str = "[^\\./\\?]+";
const DEFAULT_GLOB: &str = ".+";

fn spec_to_regex(spec: &str, constraints: &[GeneratedConstraint]) -> Option<String> {
    let chars: Vec<char> = spec.chars().collect();
    let mut out = String::from("\\A");
    let mut i = 0;

    while i < chars.len() {
        match chars[i] {
            '(' => {
                out.push_str("(?:");
                i += 1;
            }
            ')' => {
                out.push_str(")?");
                i += 1;
            }
            ':' | '*' => {
                let glob = chars[i] == '*';
                i += 1;
                let start = i;
                while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                    i += 1;
                }
                if start == i {
                    out.push_str(&regex::escape(&chars[start - 1].to_string()));
                    continue;
                }
                let name: String = chars[start..i].iter().collect();
                let requirement = match constraints.iter().find(|c| c.name == name) {
                    Some(c) if c.kind == "regexp" => c.source.to_owned(),
                    Some(c) if c.kind == "string" => regex::escape(c.source),
                    Some(_) => return None,
                    None if glob => DEFAULT_GLOB.to_owned(),
                    None => DEFAULT_SEGMENT.to_owned(),
                };
                out.push_str(&format!("(?<{name}>{requirement})"));
            }
            ch => {
                out.push_str(&regex::escape(&ch.to_string()));
                i += 1;
            }
        }
    }

    out.push_str("\\z");
    Some(out)
}

fn verb_matches(verb: &str, method: &str) -> bool {
    verb.is_empty()
        || verb
            .split('|')
            .any(|allowed| allowed == method || method == "HEAD" && allowed == "GET")
}

pub fn recognize_path(input: &str, method: &str) -> Option<Params> {
    crate::vendor::ruby_uri::parse(input).ok()?;

    let path = path_info(input);
    let method = method.to_ascii_uppercase();

    let (routes, set) = compiled();
    for index in set.matches(&path).iter() {
        let entry = &routes[index];
        let route = entry.route;
        if !route.dispatcher || !verb_matches(route.verb, &method) {
            continue;
        }
        let Some(regex) = entry.regex() else {
            continue;
        };
        let Some(captures) = regex.captures(&path) else {
            continue;
        };

        let mut params: Params = route
            .defaults
            .iter()
            .map(|&(key, value)| (key.to_owned(), value.to_owned()))
            .collect();
        let mut format = String::new();
        for name in regex.capture_names().flatten() {
            if let Some(m) = captures.name(name) {
                let value = crate::vendor::rack::unescape_path(m.as_str());
                if name == "format" {
                    format = value.clone();
                }
                params.insert(name.to_owned(), value);
            }
        }

        if let Some(probe) = route.lambda_by_format {
            if !probe.iter().any(|&(key, allowed)| key == format && allowed) {
                continue;
            }
        }

        if let Some(controller) = route.controller {
            params.insert("controller".to_owned(), controller.to_owned());
        }
        if let Some(action) = route.action {
            params.insert("action".to_owned(), action.to_owned());
        }
        return Some(params);
    }

    None
}

pub async fn strip_optional_format(
    mut request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    let format = recognize_path(request.uri().path(), request.method().as_str())
        .and_then(|params| params.get("format").cloned());
    let Some(format) = format else {
        return next.run(request).await;
    };
    let suffix = format!(".{format}");
    if let Some(path) = request.uri().path().strip_suffix(&suffix) {
        let mut parts = request.uri().clone().into_parts();
        let path_and_query = match request.uri().query() {
            Some(query) => format!("{path}?{query}"),
            None => path.to_owned(),
        };
        let Ok(path_and_query) = path_and_query.parse() else {
            return next.run(request).await;
        };
        parts.path_and_query = Some(path_and_query);
        let Ok(uri) = axum::http::Uri::from_parts(parts) else {
            return next.run(request).await;
        };
        *request.uri_mut() = uri;
    }
    request.extensions_mut().insert(RouteFormat(format));
    next.run(request).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn get(path: &str) -> Params {
        recognize_path(path, "GET").expect("the catch-all always matches")
    }

    #[test]
    fn normalize_path_squeezes_and_strips() {
        assert_eq!(normalize_path("users//alice//"), "/users/alice");
        assert_eq!(normalize_path(""), "/");
        assert_eq!(normalize_path("/"), "/");
        assert_eq!(normalize_path("/a%2fb"), "/a%2Fb");
    }

    #[test]
    fn a_redirect_route_is_stepped_over() {
        let params = get("/users/alice");
        assert_eq!(params["controller"], "accounts");
        assert_eq!(params["action"], "show");
        assert_eq!(params["username"], "alice");
    }

    #[test]
    fn the_verb_decides_whether_an_inbox_exists() {
        assert_eq!(get("/users/alice/inbox")["action"], "raise_not_found");
        let posted = recognize_path("/users/alice/inbox", "POST").unwrap();
        assert_eq!(posted["controller"], "activitypub/inboxes");
    }

    #[test]
    fn params_are_percent_decoded() {
        assert_eq!(get("/users/has%20space")["username"], "has space");
        assert_eq!(
            get("/users/unicode_%C3%BCn%C3%AF")["username"],
            "unicode_ünï"
        );
    }

    #[test]
    fn a_constraint_can_make_a_path_unrecognized() {
        assert_eq!(get("/ap/users/5")["controller"], "accounts");
        assert_eq!(get("/ap/users/notanumber")["action"], "raise_not_found");
    }

    #[test]
    fn every_route_compiles() {
        assert_eq!(uncompilable_route_count(), 0);
    }

    #[tokio::test]
    async fn optional_format_is_removed_before_axum_routing() {
        use axum::body::{to_bytes, Body};
        use axum::http::Request;
        use axum::routing::get;
        use tower::ServiceExt;

        async fn observed(request: axum::extract::Request) -> String {
            let routed = request.uri().to_string();
            let target = crate::app::controllers::concerns::request_target::current();
            let (parts, _) = request.into_parts();
            let env = crate::support::action_dispatch::request::RequestEnv::build(
                &parts,
                Vec::new(),
                None,
            );
            format!(
                "{routed}|{}|{}|{}|{}",
                target.path,
                target.route_format.unwrap_or_default(),
                env.path,
                env.route_format.unwrap_or_default()
            )
        }

        let inner = axum::Router::new()
            .route("/oauth/authorized_applications", get(observed))
            .route("/api/v1/accounts/{id}", get(observed))
            .route("/api/fasp/registration", get(observed))
            .route("/.well-known/nodeinfo", get(observed))
            .layer(axum::middleware::from_fn_with_state(
                std::sync::Arc::new(crate::config::Env::new()),
                crate::app::controllers::concerns::request_target::wrap_request,
            ));
        let router = axum::Router::new().fallback_service(tower::Layer::layer(
            &axum::middleware::from_fn(strip_optional_format),
            inner,
        ));
        let response = router
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/oauth/authorized_applications.json?x=1")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), axum::http::StatusCode::OK);
        assert_eq!(
            to_bytes(response.into_body(), 1024).await.unwrap(),
            "/oauth/authorized_applications?x=1|/oauth/authorized_applications.json|json|/oauth/authorized_applications.json|json"
        );

        let response = router
            .clone()
            .oneshot(
                Request::head("/oauth/authorized_applications.json")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), axum::http::StatusCode::OK);

        let response = router
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/v1/accounts/42.json")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), axum::http::StatusCode::OK);
        assert_eq!(
            to_bytes(response.into_body(), 1024).await.unwrap(),
            "/api/v1/accounts/42.json|/api/v1/accounts/42.json||/api/v1/accounts/42.json|"
        );

        let response = router
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/fasp/registration.json")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), axum::http::StatusCode::NOT_FOUND);

        let response = router
            .oneshot(
                Request::builder()
                    .uri("/.well-known/nodeinfo")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), axum::http::StatusCode::OK);
        assert_eq!(
            to_bytes(response.into_body(), 1024).await.unwrap(),
            "/.well-known/nodeinfo|/.well-known/nodeinfo|json|/.well-known/nodeinfo|json"
        );
    }
}
