use axum::extract::{ConnectInfo, RawQuery, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};

use crate::app::controllers::application_controller::{begin_web, Guards};
use crate::AppState;

pub const EXPECTED_SCHEME: &str = "web+mastodon";

pub const FOLLOW_HOST: &str = "follow";
pub const SHARE_HOST: &str = "share";

pub fn routes() -> Router<AppState> {
    Router::new().route("/intent", get(show))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Intent {
    Follow(String),
    Share(Option<String>),
    Invalid,
}

pub fn resolve(uri: Option<&str>) -> Intent {
    let Some(uri) = uri.filter(|value| !value.is_empty()) else {
        return Intent::Invalid;
    };
    let Ok(parsed) = crate::vendor::addressable_uri::Uri::parse_str(uri) else {
        return Intent::Invalid;
    };
    if parsed.scheme() != Some(EXPECTED_SCHEME) {
        return Intent::Invalid;
    }

    let values = crate::vendor::rack::parse_nested_query(parsed.query().unwrap_or_default())
        .unwrap_or(serde_json::Value::Null);
    let value = |key: &str| {
        values
            .get(key)
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned)
    };

    match parsed.host() {
        Some(FOLLOW_HOST) => match value("uri") {
            Some(target) => {
                Intent::Follow(target.strip_prefix("acct:").unwrap_or(&target).to_owned())
            }
            None => Intent::Invalid,
        },
        Some(SHARE_HOST) => Intent::Share(value("text")),
        _ => Intent::Invalid,
    }
}

pub async fn show(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    RawQuery(raw): RawQuery,
) -> Response {
    let mut web = match begin_web(
        &state,
        peer.map(|Extension(ConnectInfo(peer))| peer),
        &headers,
        Guards::default(),
    )
    .await
    {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let params = crate::vendor::action_controller::Parameters::query_strings(raw.as_deref())?;
        Ok(match resolve(params.get("uri").map(String::as_str)) {
            Intent::Follow(target) => {
                let path = crate::config::routes::with_query(
                    &web.routes.authorize_interaction_path(),
                    &[("uri", Some(target))],
                );
                web.redirect_to(&path)
            }
            Intent::Share(text) => {
                let path =
                    crate::config::routes::with_query(&web.routes.share_path(), &[("text", text)]);
                web.redirect_to(&path)
            }
            Intent::Invalid => web.halt(crate::error::AppError::NotFound),
        })
    }
    .await;
    web.respond(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_two_web_mastodon_hosts_resolve() {
        assert_eq!(
            resolve(Some(
                "web+mastodon://follow?uri=acct%3Aalice%40example.test"
            )),
            Intent::Follow("alice@example.test".to_owned())
        );
        assert_eq!(
            resolve(Some("web+mastodon://follow?uri=alice%40example.test")),
            Intent::Follow("alice@example.test".to_owned())
        );
        assert_eq!(
            resolve(Some("web+mastodon://share?text=hello")),
            Intent::Share(Some("hello".to_owned()))
        );
        assert_eq!(resolve(Some("web+mastodon://share")), Intent::Share(None));
        assert_eq!(resolve(Some("web+mastodon://other")), Intent::Invalid);
        assert_eq!(resolve(Some("https://follow?uri=x")), Intent::Invalid);
        assert_eq!(resolve(Some("")), Intent::Invalid);
        assert_eq!(resolve(None), Intent::Invalid);
    }
}
