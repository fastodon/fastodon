use axum::http::{HeaderMap, HeaderValue};
use axum::response::{IntoResponse, Response};

pub const DEFAULT_SEND_FILE_DISPOSITION: &str = "attachment";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Csv,
    Json,
}

impl Format {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Csv => "csv",
            Self::Json => "json",
        }
    }

    pub fn media_type(self) -> &'static str {
        match self {
            Self::Csv => "text/csv",
            Self::Json => "application/json",
        }
    }
}

pub fn accepts(env: &crate::support::action_dispatch::request::RequestEnv, format: Format) -> bool {
    let supported = crate::support::action_dispatch::mime::by_extension(format.extension())
        .cloned()
        .expect("export format is registered");
    crate::support::action_dispatch::mime::respond_to(&env.mime_negotiation(), &[supported])
        .is_some()
}

fn percent_escape(value: &str, allowed: fn(char) -> bool) -> String {
    let mut out = String::with_capacity(value.len());
    for character in value.chars() {
        if allowed(character) {
            out.push(character);
            continue;
        }
        let mut buffer = [0u8; 4];
        for byte in character.encode_utf8(&mut buffer).as_bytes() {
            crate::vendor::hex::push_percent_upper(&mut out, *byte);
        }
    }
    out
}

fn traditional(character: char) -> bool {
    matches!(character, ' ' | 'A'..='Z' | 'a'..='z' | '0'..='9')
        || matches!(
            character,
            '!' | '#' | '$' | '+' | '.' | '^' | '_' | '`' | '|' | '~' | '-'
        )
}

fn rfc_5987(character: char) -> bool {
    matches!(character, 'A'..='Z' | 'a'..='z' | '0'..='9')
        || matches!(
            character,
            '!' | '#' | '$' | '&' | '+' | '.' | '^' | '_' | '`' | '|' | '~' | '-'
        )
}

pub fn content_disposition(disposition: &str, filename: &str) -> String {
    format!(
        "{disposition}; filename=\"{}\"; filename*=UTF-8''{}",
        percent_escape(filename, traditional),
        percent_escape(filename, rfc_5987)
    )
}

pub fn send_data(data: String, filename: &str, media_type: &str) -> Response {
    let mut headers = HeaderMap::new();
    if let Ok(value) = HeaderValue::from_str(&format!("{media_type}; charset=utf-8")) {
        headers.insert(axum::http::header::CONTENT_TYPE, value);
    }
    if let Ok(value) = HeaderValue::from_str(&content_disposition(
        DEFAULT_SEND_FILE_DISPOSITION,
        filename,
    )) {
        headers.insert(axum::http::header::CONTENT_DISPOSITION, value);
    }
    headers.insert(
        "content-transfer-encoding",
        HeaderValue::from_static("binary"),
    );
    (headers, data).into_response()
}

pub fn send_export_file(
    data: String,
    controller_name: &str,
    format: Format,
    cookie: &str,
) -> Response {
    let filename = format!("{controller_name}.{}", format.extension());
    let response = send_data(data, &filename, format.media_type());
    crate::app::controllers::settings::base_controller::finish(response, Some(cookie))
}

pub async fn index<F, Fut>(
    state: &crate::AppState,
    peer: Option<std::net::SocketAddr>,
    headers: &HeaderMap,
    env: &crate::support::action_dispatch::request::RequestEnv,
    controller_name: &str,
    format: Format,
    export_data: F,
) -> Response
where
    F: FnOnce(crate::models::export::Export) -> Fut,
    Fut: std::future::Future<Output = crate::error::AppResult<String>>,
{
    use crate::app::controllers::settings::base_controller::{begin, halt, Begin, Guards};

    let session = match begin(
        state,
        peer,
        headers,
        Guards::SKIP_SELF_DESTRUCT_AND_FUNCTIONAL,
    )
    .await
    {
        Begin::Ready(session) => session,
        Begin::Halt(response) => return response,
    };

    let export = crate::models::export::Export::new(
        session.current.user.account_id,
        state.runtime.renderer.tag_manager.local_domain.clone(),
    );

    if !accepts(env, format) {
        return halt(
            state,
            crate::error::AppError::Status(406),
            Some(&session.cookie),
        );
    }

    match export_data(export).await {
        Ok(data) => send_export_file(data, controller_name, format, &session.cookie),
        Err(error) => halt(state, error, Some(&session.cookie)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_disposition_carries_both_filename_forms() {
        assert_eq!(
            content_disposition("attachment", "blocked_accounts.csv"),
            "attachment; filename=\"blocked_accounts.csv\"; filename*=UTF-8''blocked_accounts.csv"
        );
        assert_eq!(
            content_disposition("attachment", "a b.csv"),
            "attachment; filename=\"a b.csv\"; filename*=UTF-8''a%20b.csv"
        );
        let mut env = crate::support::action_dispatch::request::RequestEnv {
            path: "/settings/exports/follows".to_owned(),
            ..Default::default()
        };
        assert!(!accepts(&env, Format::Csv));
        env.path = "/settings/exports/follows.csv".to_owned();
        assert!(accepts(&env, Format::Csv));
        env.path = "/settings/exports/follows".to_owned();
        env.rack_env
            .insert("HTTP_ACCEPT".to_owned(), "text/csv".to_owned());
        assert!(accepts(&env, Format::Csv));
        env.rack_env
            .insert("HTTP_ACCEPT".to_owned(), "application/json".to_owned());
        assert!(!accepts(&env, Format::Csv));
    }
}
