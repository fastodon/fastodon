use axum::http::HeaderValue;
use axum::response::Response;

use crate::app::lib::content_security_policy::omniauth_providers;
use crate::config::env::{self, Env};

pub const VARY: &str = "Accept, Accept-Language, Cookie";

pub const SIGNED_VARY: &str = "Accept, Accept-Language, Cookie, Signature";

pub const STRICT_ORIGIN: &str = "strict-origin-when-cross-origin";
pub const SAME_ORIGIN: &str = "same-origin";

pub const PERMALINK_MAX_AGE: i64 = 15;
pub const PERMALINK_STALE_WHILE_REVALIDATE: i64 = 30;
pub const PERMALINK_STALE_IF_ERROR: i64 = 86_400;

pub fn vary_by(response: &mut Response) {
    response
        .headers_mut()
        .insert(axum::http::header::VARY, HeaderValue::from_static(VARY));
}

pub fn vary_by_signature(response: &mut Response, authorized_fetch_mode: bool) {
    let value = if authorized_fetch_mode {
        SIGNED_VARY
    } else {
        VARY
    };
    response
        .headers_mut()
        .insert(axum::http::header::VARY, HeaderValue::from_static(value));
}

pub fn referrer_policy(allow_referrer_origin: bool) -> &'static str {
    if allow_referrer_origin {
        STRICT_ORIGIN
    } else {
        SAME_ORIGIN
    }
}

pub fn set_referer_header(response: &mut Response, allow_referrer_origin: bool) {
    response.headers_mut().insert(
        "referrer-policy",
        HeaderValue::from_static(referrer_policy(allow_referrer_origin)),
    );
}

pub fn single_sign_on_login(env: &Env) -> bool {
    env::is_true(env, "ONE_CLICK_SSO_LOGIN")
        && env::is_true(env, "OMNIAUTH_ONLY")
        && omniauth_providers(env).len() == 1
}

pub fn skip_csrf_meta_tags(env: &Env, signed_in: bool) -> bool {
    !single_sign_on_login(env) && !signed_in
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PermalinkRedirect {
    Html(String),
    Json(String),
}

pub async fn permalink_redirect<R>(
    original_fullpath: &str,
    records: &R,
    signed_in: bool,
    moved: bool,
    wants_json: Option<bool>,
) -> crate::error::AppResult<Option<PermalinkRedirect>>
where
    R: crate::app::lib::permalink_redirector::Records,
{
    if signed_in && !moved {
        return Ok(None);
    }
    let Some(redirector) =
        crate::app::lib::permalink_redirector::PermalinkRedirector::new(original_fullpath, records)
    else {
        return Ok(None);
    };
    if redirector.redirect_path().await?.is_none() {
        return Ok(None);
    }
    let wants_json = wants_json.ok_or(crate::error::AppError::NotAcceptable)?;
    let (redirect, allow_other_host) = if wants_json {
        (
            redirector
                .redirect_uri()
                .await?
                .map(PermalinkRedirect::Json),
            redirector.object().await?.is_some(),
        )
    } else {
        (
            redirector
                .redirect_confirmation_path()
                .await?
                .map(PermalinkRedirect::Html),
            false,
        )
    };
    // `allow_other_host: false`: Rails raises `OpenRedirectError` for a location that may leave
    // this host.
    if let Some(PermalinkRedirect::Html(path) | PermalinkRedirect::Json(path)) = &redirect {
        if !allow_other_host
            && !path.is_empty()
            && !(path.starts_with('/') && !path.starts_with("//"))
        {
            return Err(crate::error::AppError::Internal(format!(
                "Unsafe redirect to {path:?}"
            )));
        }
    }
    Ok(redirect)
}

pub fn permalink_cache_control(signed_in: bool, no_store: bool) -> Option<String> {
    if signed_in {
        return None;
    }
    if no_store {
        return Some("private, no-store".to_owned());
    }
    Some(format!(
        "max-age={PERMALINK_MAX_AGE}, public, \
         stale-while-revalidate={PERMALINK_STALE_WHILE_REVALIDATE}, \
         stale-if-error={PERMALINK_STALE_IF_ERROR}"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_application_no_store_default_survives_the_permalink_expires_in() {
        assert_eq!(
            permalink_cache_control(false, true).as_deref(),
            Some("private, no-store")
        );
        assert_eq!(permalink_cache_control(true, true), None);
        assert_eq!(
            permalink_cache_control(false, false).as_deref(),
            Some("max-age=15, public, stale-while-revalidate=30, stale-if-error=86400")
        );
    }
}
