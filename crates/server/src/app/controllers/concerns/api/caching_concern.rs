use axum::extract::Request;
use axum::http::header::{AUTHORIZATION, CACHE_CONTROL, COOKIE, VARY};
use axum::http::HeaderValue;
use axum::middleware::Next;
use axum::response::Response;

pub const VARY_BY: &str = "Authorization";

pub const NO_STORE: &str = crate::app::controllers::application_controller::CACHE_CONTROL;

pub const UNAUTHENTICATED_MAX_AGE: u64 = 15;
pub const AUTHENTICATED_MAX_AGE: u64 = 5 * 60;
pub const STALE_WHILE_REVALIDATE: u64 = 30;
pub const STALE_IF_ERROR: u64 = 24 * 60 * 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CachePolicy {
    IfUnauthenticated,
    EvenIfAuthenticated,
}

pub fn public_cache_control(max_age: u64) -> String {
    format!(
        "max-age={max_age}, public, stale-while-revalidate={STALE_WHILE_REVALIDATE}, stale-if-error={STALE_IF_ERROR}"
    )
}

/// `cache_if_unauthenticated!`: public for a short while `unless user_signed_in?`.
pub fn cache_if_unauthenticated<T>(response: &mut Response, current_user: Option<T>) {
    if current_user.is_none() {
        response
            .extensions_mut()
            .insert(CachePolicy::IfUnauthenticated);
    }
}

pub fn cache_even_if_authenticated(response: &mut Response) {
    response
        .extensions_mut()
        .insert(CachePolicy::EvenIfAuthenticated);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RequestCredentials {
    pub authorization: bool,
    pub cookie: bool,
    pub signature: bool,
}

impl RequestCredentials {
    fn read(request: &Request) -> Self {
        let headers = request.headers();
        Self {
            authorization: headers.contains_key(AUTHORIZATION),
            cookie: headers.contains_key(COOKIE),
            signature: headers.contains_key("signature"),
        }
    }

    pub fn sent(self, header: &str) -> bool {
        match header {
            "authorization" => self.authorization,
            "cookie" => self.cookie,
            "signature" => self.signature,
            _ => false,
        }
    }
}

pub fn enforced(vary: Option<&str>, credentials: RequestCredentials) -> bool {
    let Some(vary) = vary else {
        return false;
    };
    vary.split(',')
        .map(|name| name.trim().to_ascii_lowercase())
        .filter(|name| !name.is_empty())
        .any(|name| {
            matches!(name.as_str(), "cookie" | "authorization" | "signature")
                && credentials.sent(&name)
        })
}

pub fn merged_vary(vary: Option<&str>) -> String {
    let Some(vary) = vary else {
        return VARY_BY.to_owned();
    };
    if vary.is_empty()
        || vary == "*"
        || vary
            .split(',')
            .any(|name| name.trim().eq_ignore_ascii_case(VARY_BY))
    {
        return vary.to_owned();
    }
    format!("{vary}, {VARY_BY}")
}

pub fn resolve(
    policy: Option<CachePolicy>,
    credentials: RequestCredentials,
    limited_federation_mode: bool,
) -> Option<String> {
    match policy {
        Some(CachePolicy::IfUnauthenticated) if !credentials.authorization => {
            Some(public_cache_control(UNAUTHENTICATED_MAX_AGE))
        }
        Some(CachePolicy::EvenIfAuthenticated) if !limited_federation_mode => {
            Some(public_cache_control(AUTHENTICATED_MAX_AGE))
        }
        _ => Some(NO_STORE.to_owned()),
    }
}

pub async fn layer(limited_federation_mode: bool, request: Request, next: Next) -> Response {
    let credentials = RequestCredentials::read(&request);
    let mut response = next.run(request).await;

    let vary = response
        .headers()
        .get(VARY)
        .and_then(|value| value.to_str().ok());
    let merged = merged_vary(vary);
    if let Ok(value) = HeaderValue::from_str(&merged) {
        response.headers_mut().insert(VARY, value);
    }

    let policy = response.extensions().get::<CachePolicy>().copied();
    let vary = response
        .headers()
        .get(VARY)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);

    let control = if enforced(vary.as_deref(), credentials) {
        Some(NO_STORE.to_owned())
    } else {
        resolve(policy, credentials, limited_federation_mode)
    };

    if let Some(control) = control {
        if let Ok(value) = HeaderValue::from_str(&control) {
            response.headers_mut().insert(CACHE_CONTROL, value);
        }
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: RequestCredentials = RequestCredentials {
        authorization: false,
        cookie: false,
        signature: false,
    };

    const BEARER: RequestCredentials = RequestCredentials {
        authorization: true,
        cookie: false,
        signature: false,
    };

    #[test]
    fn an_uncached_action_keeps_the_application_default() {
        assert_eq!(resolve(None, NONE, false).as_deref(), Some(NO_STORE));
    }

    #[test]
    fn an_anonymous_request_gets_the_public_window() {
        assert_eq!(
            resolve(Some(CachePolicy::IfUnauthenticated), NONE, false).as_deref(),
            Some("max-age=15, public, stale-while-revalidate=30, stale-if-error=86400")
        );
    }

    #[test]
    fn an_authenticated_request_declines_the_unauthenticated_window() {
        assert_eq!(
            resolve(Some(CachePolicy::IfUnauthenticated), BEARER, false),
            Some(NO_STORE.to_owned())
        );
    }

    #[test]
    fn the_authenticated_window_is_off_in_limited_federation_mode() {
        assert_eq!(
            resolve(Some(CachePolicy::EvenIfAuthenticated), NONE, false).as_deref(),
            Some("max-age=300, public, stale-while-revalidate=30, stale-if-error=86400")
        );
        assert_eq!(
            resolve(Some(CachePolicy::EvenIfAuthenticated), NONE, true),
            Some(NO_STORE.to_owned())
        );
    }

    #[test]
    fn a_varied_header_the_request_sent_forces_no_store() {
        assert!(enforced(Some("Authorization"), BEARER));
        assert!(enforced(Some("Cookie, Authorization"), BEARER));
        assert!(!enforced(Some("Authorization"), NONE));
        assert!(!enforced(Some("Accept-Encoding"), BEARER));
        assert!(!enforced(None, BEARER));
    }

    #[test]
    fn the_vary_match_is_case_insensitive() {
        assert!(enforced(Some("authorization"), BEARER));
        assert!(enforced(Some("  AUTHORIZATION  "), BEARER));
        assert_eq!(merged_vary(None), "Authorization");
        assert_eq!(merged_vary(Some("Signature")), "Signature, Authorization");
        assert_eq!(merged_vary(Some("authorization")), "authorization");
        assert_eq!(merged_vary(Some("")), "");
        assert_eq!(merged_vary(Some("*")), "*");
    }
}
