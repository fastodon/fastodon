use axum::extract::FromRequestParts;
use axum::http::header::ACCEPT_LANGUAGE;
use axum::http::request::Parts;
use axum::http::{HeaderMap, Uri};

use crate::config::env::{self, Env};
use crate::config::i18n::{default_locale, AVAILABLE_LOCALES};
use crate::error::AppError;
use crate::vendor::linzer::ParamValue;

fn strip_whitespace(header: &str) -> String {
    header
        .chars()
        .filter(|c| !matches!(c, ' ' | '\t' | '\r' | '\n' | '\u{0B}' | '\u{0C}'))
        .collect()
}

fn ruby_split(value: &str, separator: &str) -> Vec<String> {
    if value.is_empty() {
        return Vec::new();
    }
    let mut parts: Vec<String> = value.split(separator).map(str::to_owned).collect();
    while matches!(parts.last(), Some(part) if part.is_empty()) {
        parts.pop();
    }
    parts
}

fn to_f(value: &str) -> f64 {
    let bytes = value.as_bytes();
    let mut end = 0;
    let mut index = 0;
    if index < bytes.len() && (bytes[index] == b'+' || bytes[index] == b'-') {
        index += 1;
    }
    let mut digits = 0;
    while index < bytes.len() && bytes[index].is_ascii_digit() {
        index += 1;
        digits += 1;
    }
    if digits > 0 {
        end = index;
    }
    if index < bytes.len() && bytes[index] == b'.' {
        let mut fraction = index + 1;
        let mut fraction_digits = 0;
        while fraction < bytes.len() && bytes[fraction].is_ascii_digit() {
            fraction += 1;
            fraction_digits += 1;
        }
        if fraction_digits > 0 && digits > 0 {
            index = fraction;
            end = index;
        }
    }
    if end == 0 {
        return 0.0;
    }
    if index < bytes.len() && (bytes[index] == b'e' || bytes[index] == b'E') {
        let mut exponent = index + 1;
        if exponent < bytes.len() && (bytes[exponent] == b'+' || bytes[exponent] == b'-') {
            exponent += 1;
        }
        let mut exponent_digits = 0;
        while exponent < bytes.len() && bytes[exponent].is_ascii_digit() {
            exponent += 1;
            exponent_digits += 1;
        }
        if exponent_digits > 0 {
            end = exponent;
        }
    }
    value[..end].parse::<f64>().unwrap_or(0.0)
}

fn well_formed(locale: &str) -> bool {
    let leading = locale
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphanumeric() || c == '-');
    leading || locale.ends_with('*')
}

fn uppercase_territory(locale: &str) -> String {
    let lowered = locale.to_lowercase();
    let bytes = lowered.as_bytes();
    let mut cut = None;
    for (index, byte) in bytes.iter().enumerate().rev() {
        if *byte == b'-' {
            if index + 1 < bytes.len() {
                cut = Some(index);
            }
            break;
        }
        if !byte.is_ascii_alphanumeric() {
            break;
        }
    }
    match cut {
        Some(index) => {
            let mut result = String::with_capacity(lowered.len());
            result.push_str(&lowered[..index]);
            result.push_str(&lowered[index..].to_uppercase());
            result
        }
        None => lowered,
    }
}

pub fn user_preferred_languages(header: &str) -> Vec<String> {
    let mut entries: Vec<(Option<String>, f64)> = Vec::new();
    for language in ruby_split(&strip_whitespace(header), ",") {
        let pieces = ruby_split(&language, ";q=");
        let Some(locale) = pieces.first() else {
            return Vec::new();
        };
        if !well_formed(locale) {
            return Vec::new();
        }
        let locale = uppercase_territory(locale);
        let quality = match pieces.get(1) {
            Some(quality) => to_f(quality),
            None => 1.0,
        };
        entries.push((if locale == "*" { None } else { Some(locale) }, quality));
    }
    entries.sort_by(|left, right| right.1.total_cmp(&left.1));
    entries
        .into_iter()
        .filter_map(|(locale, _)| locale)
        .collect()
}

fn sanitized_available_locales() -> &'static [(String, String)] {
    static SANITIZED: std::sync::LazyLock<Vec<(String, String)>> = std::sync::LazyLock::new(|| {
        AVAILABLE_LOCALES
            .iter()
            .map(|locale| {
                let sanitized = locale
                    .split(['_', '-'])
                    .filter(|part| !part.starts_with('x'))
                    .collect::<Vec<_>>()
                    .join("-");
                let lowercase = sanitized.to_lowercase();
                (sanitized, lowercase)
            })
            .collect()
    });
    &SANITIZED
}

pub fn language_region_compatible_from(header: &str) -> Option<String> {
    let available = sanitized_available_locales();
    for preferred in user_preferred_languages(header) {
        let preferred = preferred.to_lowercase();
        let preferred_language = preferred.split('-').next();
        let group = || {
            available
                .iter()
                .filter(|(_, lowercase)| lowercase.split('-').next() == preferred_language)
        };
        if let Some((locale, _)) = group()
            .find(|(_, lowercase)| *lowercase == preferred)
            .or_else(|| group().next())
        {
            return Some(locale.clone());
        }
    }
    None
}

pub fn available_locale_or_nil(locale_name: Option<&str>) -> Option<String> {
    let locale_name = locale_name?;
    AVAILABLE_LOCALES
        .iter()
        .find(|locale| **locale == locale_name)
        .map(|locale| (*locale).to_owned())
}

pub fn http_accept_language(accept_language: Option<&str>) -> Option<String> {
    language_region_compatible_from(accept_language?)
}

pub fn requested_locale(
    env: &Env,
    lang_param: Option<&str>,
    user_locale: Option<&str>,
    accept_language: Option<&str>,
) -> Option<String> {
    let mut requested = available_locale_or_nil(lang_param);
    if requested.is_none() {
        if let Some(user_locale) = user_locale {
            requested = available_locale_or_nil(Some(user_locale));
        }
    }
    if requested.is_none() && !env::is_true(env, "FORCE_DEFAULT_LOCALE") {
        requested = http_accept_language(accept_language);
    }
    requested
}

pub fn set_locale(
    env: &Env,
    lang_param: Option<&str>,
    user_locale: Option<&str>,
    accept_language: Option<&str>,
) -> String {
    requested_locale(env, lang_param, user_locale, accept_language)
        .unwrap_or_else(|| default_locale(env).to_owned())
}

#[derive(Clone, Debug, Default)]
pub struct LocaleRequest {
    pub lang: Option<String>,
    pub accept_language: Option<String>,
}

impl LocaleRequest {
    pub fn from_parts(parts: &Parts) -> Self {
        Self::from_uri_headers(&parts.uri, &parts.headers)
    }

    pub fn from_uri_headers(uri: &Uri, headers: &HeaderMap) -> Self {
        let lang =
            match crate::support::action_dispatch::request::parse_query(uri.query().unwrap_or(""))
                .swap_remove("lang")
            {
                Some(ParamValue::Flat(value)) => Some(value),
                _ => None,
            };
        let mut accept_language: Option<String> = None;
        for value in headers.get_all(ACCEPT_LANGUAGE) {
            let Ok(value) = value.to_str() else {
                continue;
            };
            match accept_language.as_mut() {
                Some(existing) => {
                    existing.push_str(", ");
                    existing.push_str(value);
                }
                None => accept_language = Some(value.to_owned()),
            }
        }
        Self {
            lang,
            accept_language,
        }
    }

    pub fn resolve(&self, env: &Env, user_locale: Option<&str>) -> String {
        set_locale(
            env,
            self.lang.as_deref(),
            user_locale,
            self.accept_language.as_deref(),
        )
    }
}

impl<S: Send + Sync> FromRequestParts<S> for LocaleRequest {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        Ok(Self::from_parts(parts))
    }
}

#[derive(Clone, Debug, Default)]
pub struct RequestLocale {
    pub request: LocaleRequest,
    pub user_locale: Option<String>,
}

tokio::task_local! {
    static REQUEST_LOCALE: std::cell::RefCell<RequestLocale>;
}

pub async fn scope_request<F>(request: LocaleRequest, future: F) -> F::Output
where
    F: std::future::Future,
{
    REQUEST_LOCALE
        .scope(
            std::cell::RefCell::new(RequestLocale {
                request,
                user_locale: None,
            }),
            future,
        )
        .await
}

pub fn set_current_user_locale(user_locale: Option<&str>) {
    let _ = REQUEST_LOCALE.try_with(|current| {
        current.borrow_mut().user_locale = user_locale.map(str::to_owned);
    });
}

pub fn current_request_locale() -> RequestLocale {
    REQUEST_LOCALE
        .try_with(|current| current.borrow().clone())
        .unwrap_or_default()
}

pub fn current_locale(env: &Env) -> String {
    let current = current_request_locale();
    current.request.resolve(env, current.user_locale.as_deref())
}

pub fn current_locale_from_process() -> String {
    current_locale(env::process())
}

pub async fn wrap_request(
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    let locale = LocaleRequest::from_uri_headers(request.uri(), request.headers());
    scope_request(locale, next.run(request)).await
}

pub fn content_locale(locale: &str) -> String {
    locale.split(['_', '-']).next().unwrap_or(locale).to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quality_ordering_and_territory_casing() {
        assert_eq!(
            user_preferred_languages("en-us,nl;q=0.8, fr-CA ;q=0.9"),
            vec!["en-US", "fr-CA", "nl"]
        );
        assert_eq!(user_preferred_languages("*"), Vec::<String>::new());
        assert_eq!(user_preferred_languages(",en"), Vec::<String>::new());
        assert_eq!(user_preferred_languages("en;q="), vec!["en"]);
        assert_eq!(user_preferred_languages("en;q=bogus"), vec!["en"]);
        assert_eq!(user_preferred_languages("zh-hans-cn"), vec!["zh-hans-CN"]);
    }

    #[test]
    fn region_falls_back_to_the_first_of_its_language_group() {
        assert_eq!(
            language_region_compatible_from("pt").as_deref(),
            Some("pt-BR")
        );
        assert_eq!(
            language_region_compatible_from("pt-PT").as_deref(),
            Some("pt-PT")
        );
        assert_eq!(
            language_region_compatible_from("de-AT").as_deref(),
            Some("de")
        );
        assert_eq!(language_region_compatible_from("xx"), None);
    }

    #[test]
    fn the_lang_param_outranks_the_user_and_the_header() {
        let env = Env::new();
        assert_eq!(
            requested_locale(&env, Some("fr"), Some("de"), Some("ja")).as_deref(),
            Some("fr")
        );
        assert_eq!(
            requested_locale(&env, Some("xx"), Some("de"), Some("ja")).as_deref(),
            Some("de")
        );
        assert_eq!(
            requested_locale(&env, None, None, Some("ja")).as_deref(),
            Some("ja")
        );
        assert_eq!(set_locale(&env, None, None, None), "en");
        let mut forced = Env::new();
        forced.insert("FORCE_DEFAULT_LOCALE".to_owned(), "true".to_owned());
        assert_eq!(requested_locale(&forced, None, None, Some("ja")), None);
    }

    #[tokio::test]
    async fn the_request_scope_carries_the_lang_param_and_the_header() {
        let env = Env::new();
        let request = LocaleRequest::from_uri_headers(
            &"/settings/profile?lang=fr".parse::<Uri>().unwrap(),
            &HeaderMap::new(),
        );
        scope_request(request, async {
            assert_eq!(current_locale(&env), "fr");
            set_current_user_locale(Some("de"));
            assert_eq!(current_locale(&env), "fr");
        })
        .await;

        let mut headers = HeaderMap::new();
        headers.insert(ACCEPT_LANGUAGE, "ja".parse().unwrap());
        let request =
            LocaleRequest::from_uri_headers(&"/settings/profile".parse::<Uri>().unwrap(), &headers);
        scope_request(request, async {
            assert_eq!(current_locale(&env), "ja");
            set_current_user_locale(Some("de"));
            assert_eq!(current_locale(&env), "de");
        })
        .await;
    }

    #[test]
    fn an_unscoped_call_falls_back_to_the_default_locale() {
        assert_eq!(current_locale(&Env::new()), "en");
    }
}
