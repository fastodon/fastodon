use axum::extract::{ConnectInfo, OriginalUri, Path, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};

use crate::app::controllers::application_controller::{begin_web, Guards};
use crate::app::controllers::concerns::account_owned_concern::{self, Param};
use crate::app::views::wrapstodon::show;
use crate::error::AppError;
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new().route(
        "/@{username}/wrapstodon/{year}/{share_key}",
        get(show_action),
    )
}

fn guards(limited_federation_mode: bool) -> Guards {
    Guards {
        check_self_destruct: true,
        require_functional: limited_federation_mode,
        update_user_sign_in: true,
        store_referrer: false,
    }
}

fn apply_public_headers(response: &mut Response, anonymous: bool) {
    crate::app::controllers::concerns::web_app_controller_concern::vary_by(response);
    if anonymous {
        crate::vendor::action_controller::expires_in(response, 10 * 60, true);
    }
}

async fn show_action(
    state: State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    uri: OriginalUri,
    Path((username, year, share_key)): Path<(String, String, String)>,
) -> Response {
    if username.contains('@') {
        return crate::app::controllers::web_app_controllers::home(state, peer, headers, uri).await;
    }
    let State(state) = state;
    let mut web = match begin_web(
        &state,
        peer.map(|Extension(ConnectInfo(peer))| peer),
        &headers,
        guards(state.runtime.config.limited_federation_mode),
    )
    .await
    {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        if let Some(response) = crate::app::controllers::web_app_controllers::prepare_web_app(
            &state, &mut web, &headers, &uri, false,
        )
        .await? { return Ok(response) }
        let year = year.parse::<i32>().map_err(|_| AppError::NotFound)?;
        let account =
            match account_owned_concern::require_account(&state, Param::Username(&username), false)
                .await? {
                Ok(account) => account,
                Err(response) => return Ok(response),

            };
        let report = match crate::models::generated_annual_report::GeneratedAnnualReport::find_by_account_year_and_share_key(state.reading(), account.id, year, &share_key).await? {
            Some(report) => report,
            None => return Err(AppError::NotFound),

        };
        let locale = web.locale();
        Ok(match show::render(&state, &mut web, &locale, &account, &report).await {
                Ok(rendered) => {
                    let response = rendered.into_response();
                    let anonymous = web.current.is_none();
                    let response = web.finish(response);
                    let mut response = crate::app::controllers::web_app_controllers::apply_web_app_headers(
                        &state, &mut web, response,
                    )
                    .await;
                    apply_public_headers(&mut response, anonymous);
                    response
                }
                Err(error) => web.halt(error),
            })
    }
    .await;
    web.respond(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::{header, HeaderValue};

    #[test]
    fn source_callback_and_cache_policies_are_preserved() {
        assert!(!guards(false).require_functional);
        assert!(guards(true).require_functional);

        let mut anonymous = Response::new(axum::body::Body::empty());
        apply_public_headers(&mut anonymous, true);
        assert_eq!(
            anonymous.headers()[header::VARY],
            "Accept, Accept-Language, Cookie"
        );
        assert_eq!(
            anonymous.headers()[header::CACHE_CONTROL],
            "max-age=600, public"
        );

        let mut signed_in = Response::new(axum::body::Body::empty());
        signed_in.headers_mut().insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static("private, no-store"),
        );
        apply_public_headers(&mut signed_in, false);
        assert_eq!(
            signed_in.headers()[header::CACHE_CONTROL],
            "private, no-store"
        );
    }
}
