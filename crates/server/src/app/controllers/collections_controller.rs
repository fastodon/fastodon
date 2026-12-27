use axum::extract::{ConnectInfo, OriginalUri, Path, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};

use crate::app::controllers::activitypub::base_controller;
use crate::app::controllers::application_controller::{begin_web, Guards, Web};
use crate::app::controllers::concerns::account_owned_concern::Param;
use crate::app::views::collections::show::{self as show_view, Show};
use crate::app::views::web_app_page::{self, WebAppPage};
use crate::error::{AppError, AppResult};
use crate::policies::status_policy::CollectionPolicy;
use crate::support::action_dispatch::request::RequestEnv;
use crate::AppState;

pub const RECENT_EXPIRES_IN: i64 = 30;
pub const EXPIRES_IN: i64 = 5 * 60;

pub fn routes() -> Router<AppState> {
    Router::new().route("/collections/{id}", get(show_canonical))
}

pub fn parse_id(segment: &str) -> AppResult<i64> {
    segment
        .split_once('.')
        .map_or(segment, |(raw, _)| raw)
        .parse()
        .map_err(|_| AppError::NotFound)
}

pub fn wants_json(env: &RequestEnv, json_only: bool) -> AppResult<bool> {
    let formats = if json_only {
        vec![crate::support::action_dispatch::mime::json()]
    } else {
        vec![
            crate::support::action_dispatch::mime::html(),
            crate::support::action_dispatch::mime::json(),
        ]
    };
    crate::support::action_dispatch::mime::respond_to(&env.mime_negotiation(), &formats)
        .map(|format| format.symbol.as_deref() == Some("json"))
        .ok_or(AppError::Status(406))
}

async fn show_canonical(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    uri: OriginalUri,
    Path(segment): Path<String>,
    env: RequestEnv,
) -> Response {
    show(&state, peer, &headers, &uri, &env, segment, None).await
}

pub async fn show_ap(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    uri: OriginalUri,
    Path((account_id, segment)): Path<(String, String)>,
    env: RequestEnv,
) -> Response {
    show(
        &state,
        peer,
        &headers,
        &uri,
        &env,
        segment,
        Some(account_id),
    )
    .await
}

async fn show(
    state: &AppState,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: &HeaderMap,
    uri: &axum::http::Uri,
    env: &RequestEnv,
    collection_segment: String,
    expected_account_id: Option<String>,
) -> Response {
    let ap_path = expected_account_id.is_some();
    let wants_json = wants_json(env, false);
    let guards = Guards::skip_functional_unless(state.runtime.config.limited_federation_mode);
    let peer = peer.map(|Extension(ConnectInfo(peer))| peer);
    let negotiated_json = wants_json.as_ref().is_ok_and(|value| *value);
    let begun = if negotiated_json {
        crate::app::controllers::application_controller::begin_web_json(
            state, peer, headers, guards,
        )
        .await
    } else {
        begin_web(state, peer, headers, guards).await
    };
    let mut web = crate::or_respond!(begun);
    let result = async {
        if state.runtime.config.limited_federation_mode && !negotiated_json && web.current.is_none()
        {
            let path = web.routes.new_user_session_path();
            return Ok(web.redirect_to(&path));
        }
        if let Some(response) = crate::app::controllers::web_app_controllers::prepare_web_app(
            state, &mut web, headers, uri, false,
        )
        .await?
        {
            return Ok(response);
        }
        let collection_id = parse_id(&collection_segment)?;
        let expected_account_id = match expected_account_id {
            Some(account_id) => match account_id.parse::<i64>() {
                Ok(account_id) => Some(account_id),
                Err(_) => return Err(AppError::NotFound),
            },
            None => None,
        };
        let collection =
            match crate::models::collection::Collection::find(state.reading(), collection_id).await
            {
                Ok(collection)
                    if expected_account_id
                        .is_none_or(|account_id| account_id == collection.account_id) =>
                {
                    collection
                }
                Ok(_) => return Err(AppError::NotFound),
                Err(error) => return Err(error),
            };
        let wants_json = wants_json?;
        let account_param = expected_account_id
            .map(Param::Id)
            .unwrap_or(Param::AnyId(collection.account_id));
        let resolved = match base_controller::resolve(
            state,
            env,
            Some(account_param),
            &base_controller::Options {
                require_account_signature: wants_json,
                ..base_controller::Options::default()
            },
        )
        .await?
        {
            Ok(resolved) => resolved,
            Err(response) => {
                let authorized_fetch_mode = state.authorized_fetch_mode().await?;
                let response = web.finish(response);
                let mut response =
                    crate::app::controllers::web_app_controllers::apply_web_app_headers(
                        state, &mut web, response,
                    )
                    .await;
                crate::app::controllers::concerns::web_app_controller_concern::vary_by_signature(
                    &mut response,
                    authorized_fetch_mode,
                );
                return Ok(response);
            }
        };
        let viewer = web
            .current
            .as_ref()
            .map(|current| current.user.account_id)
            .or_else(|| resolved.signed_request_account().map(|account| account.id));
        if !CollectionPolicy::load(
            state.reading(),
            collection.id,
            viewer,
            web.current.is_some(),
        )
        .await?
        .show()
        {
            return Err(AppError::NotFound);
        }

        if ap_path && !wants_json {
            let path = web.routes.collection_url(collection.id);
            let response = web.redirect_to(&path);
            let mut response = crate::app::controllers::web_app_controllers::apply_web_app_headers(
                state, &mut web, response,
            )
            .await;
            crate::app::controllers::concerns::web_app_controller_concern::vary_by_signature(
                &mut response,
                resolved.authorized_fetch_mode,
            );
            return Ok(response);
        }
        if wants_json {
            return render_json(state, &mut web, &resolved, &collection).await;
        }
        render_html(state, &mut web, &collection, resolved.authorized_fetch_mode).await
    }
    .await;
    web.respond(result)
}

async fn render_json(
    state: &AppState,
    web: &mut Web,
    resolved: &base_controller::Resolved,
    collection: &crate::models::collection::Collection,
) -> AppResult<Response> {
    let json = crate::app::services::collection_payload::featured_json(
        state.reading(),
        &state.runtime.renderer.ctx,
        collection,
    )
    .await?;
    let response = web.finish(base_controller::render(&json));
    let mut response =
        crate::app::controllers::web_app_controllers::apply_web_app_headers(state, web, response)
            .await;
    if resolved.public_fetch_mode() {
        base_controller::expires_in(&mut response, expiration_duration(collection), true);
    }
    crate::app::controllers::concerns::web_app_controller_concern::vary_by_signature(
        &mut response,
        resolved.authorized_fetch_mode,
    );
    Ok(response)
}

async fn render_html(
    state: &AppState,
    web: &mut Web,
    collection: &crate::models::collection::Collection,
    authorized_fetch_mode: bool,
) -> AppResult<Response> {
    let locale = web.locale();
    let mut redis = state.redis.clone();
    let settings = &state.runtime.settings;
    let site_title =
        crate::app::presenters::instance_presenter::title(state.reading(), &mut redis, settings)
            .await?;
    let show = Show {
        id: collection.id,
        account_id: collection.account_id,
        name: &collection.name,
        description: collection.description.as_deref(),
        language: collection.language.as_deref(),
        sensitive: collection.sensitive,
        site_title: &site_title,
        collection_url: &web.routes.collection_url(collection.id),
        ap_url: &web
            .routes
            .ap_account_collection_url(collection.account_id, collection.id),
    };
    let title = show_view::page_title(&show);
    let custom_og = show_view::header_tags(&show);
    let rendered = web_app_page::render(
        state,
        web,
        &locale,
        &WebAppPage {
            page_title: Some(&title),
            path: &format!("/collections/{}", collection.id),
            url: &web.routes.collection_url(collection.id),
            extra_header_tags: "",
            description: None,
            custom_og_tags: Some(&custom_og),
        },
    )
    .await?;
    let response = rendered.into_response();
    let signed_in = web.current.is_some();
    let response = web.finish(response);
    let mut response =
        crate::app::controllers::web_app_controllers::apply_web_app_headers(state, web, response)
            .await;
    crate::app::controllers::concerns::web_app_controller_concern::vary_by_signature(
        &mut response,
        authorized_fetch_mode,
    );
    if !signed_in {
        crate::vendor::action_controller::expires_in(
            &mut response,
            expiration_duration(collection),
            true,
        );
    }
    Ok(response)
}

fn expiration_duration(collection: &crate::models::collection::Collection) -> i64 {
    if collection.updated_at > chrono::Utc::now().naive_utc() - chrono::Duration::minutes(15) {
        RECENT_EXPIRES_IN
    } else {
        EXPIRES_IN
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collection_route_format_and_vary_match_rails() {
        assert_eq!(parse_id("41").unwrap(), 41);
        assert_eq!(parse_id("41.json").unwrap(), 41);
        assert!(parse_id("nope").is_err());
        let mut env = RequestEnv {
            path: "/collections/41".to_owned(),
            ..RequestEnv::default()
        };
        assert!(!wants_json(&env, false).unwrap());
        env.rack_env
            .insert("HTTP_ACCEPT".to_owned(), "application/jrd+json".to_owned());
        assert!(wants_json(&env, false).unwrap());
        env.rack_env
            .insert("HTTP_ACCEPT".to_owned(), "*/*".to_owned());
        assert!(!wants_json(&env, false).unwrap());
        assert!(wants_json(&env, true).unwrap());
        env.rack_env
            .insert("HTTP_ACCEPT".to_owned(), "application/xml".to_owned());
        assert!(wants_json(&env, false).is_err());
        // `strip_optional_format` takes `.json` off before the handler sees the id.
        assert_eq!(
            crate::config::route_recognition::recognize_path(
                "/users/alice/collections/featured.json",
                "GET"
            )
            .and_then(|params| params.get("format").cloned())
            .as_deref(),
            Some("json")
        );
        assert_eq!(
            crate::app::controllers::activitypub::collections_controller::actor_collection_id(
                "featured"
            ),
            Some("featured")
        );
        assert_eq!(
            crate::app::controllers::activitypub::collections_controller::actor_collection_id("41"),
            None
        );
        let mut response = ().into_response();
        crate::app::controllers::concerns::web_app_controller_concern::vary_by_signature(
            &mut response,
            false,
        );
        assert_eq!(
            response.headers()[axum::http::header::VARY],
            "Accept, Accept-Language, Cookie"
        );
        crate::app::controllers::concerns::web_app_controller_concern::vary_by_signature(
            &mut response,
            true,
        );
        assert_eq!(
            response.headers()[axum::http::header::VARY],
            "Accept, Accept-Language, Cookie, Signature"
        );
        let _: Router<AppState> = Router::new()
            .merge(crate::app::controllers::activitypub::routes(false))
            .merge(routes())
            .merge(crate::app::controllers::collection_items_controller::routes());
    }
}
