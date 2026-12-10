use axum::extract::{ConnectInfo, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Extension, Router};

use crate::app::controllers::application_controller::{begin_web, halt, Guards, Web};
use crate::app::controllers::concerns::challengable_concern as challengable;
use crate::app::views::auth::challenges::new::{self, New};
use crate::app::views::auth::shared::links::{self, Links};
use crate::app::views::page::{self, AuthPage, ModalPage, Request as PageRequest, UserChrome};
use crate::app::views::views_i18n::t;
use crate::error::AppResult;
use crate::vendor::action_controller::Parameters;
use crate::AppState;

pub const CONTROLLER_NAME: &str = "challenges";

pub fn routes() -> Router<AppState> {
    Router::new().route("/auth/challenge", post(create))
}

pub fn challenge_params(params: &Parameters) -> (Option<String>, Option<String>) {
    let field = |name: &str| {
        params
            .dig(&["form_challenge", name])
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned)
    };
    (field("return_to"), field("current_password"))
}

pub async fn create(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    request: axum::extract::Request,
) -> Response {
    let oauth = request
        .uri()
        .query()
        .map(|query| Parameters::from_query(Some(query)))
        .and_then(Result::ok)
        .and_then(|query| query.bool("oauth"))
        .unwrap_or(false);

    let params = match Parameters::from_request(request).await {
        Ok(params) => params,
        Err(error) => return halt(&state, error, None),
    };

    let mut web = match begin_web(
        &state,
        peer.map(|Extension(ConnectInfo(peer))| peer),
        &headers,
        Guards::SKIP_SELF_DESTRUCT_AND_FUNCTIONAL,
    )
    .await
    {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };

    if web.current.is_none() {
        let path = web.routes.new_user_session_path();
        return web.redirect_to(&path);
    }

    let (return_to, current_password) = challenge_params(&params);
    let encrypted_password = web
        .current
        .as_ref()
        .map(|current| current.user.encrypted_password.clone())
        .unwrap_or_default();
    let passed = match current_password.as_deref() {
        Some(password) => {
            crate::vendor::devise::compare_detached(&encrypted_password, password, None).await
        }
        None => false,
    };

    if passed {
        challengable::record_pass(&mut web.rails_session, chrono::Utc::now());
        return web.redirect_to(return_to.as_deref().unwrap_or_default());
    }

    let locale = web.locale();
    web.flash.set_now(
        crate::support::action_dispatch::flash::ALERT,
        serde_json::Value::String(t(&locale, "challenge.invalid_password").to_owned()),
    );

    match render_challenge(
        &state,
        &mut web,
        &locale,
        return_to.as_deref(),
        oauth,
        "post",
    )
    .await
    {
        Ok(rendered) => web.finish(rendered.into_response()),
        Err(error) => web.halt(error),
    }
}

/// `ChallengableConcern#render_challenge`. `request_method` is the lowercase method of the
/// request being challenged, which the form re-submits to unless it was a GET.
pub async fn render_challenge(
    state: &AppState,
    web: &mut Web,
    locale: &str,
    return_to: Option<&str>,
    oauth: bool,
    request_method: &str,
) -> AppResult<page::Rendered> {
    let user = match web.current.as_ref() {
        Some(current) => Some(UserChrome::load(state.reading(), current.user.id).await?),
        None => None,
    };
    let token = web.csrf_token();
    let hosts = state.hosts();

    let footer = links::render(&Links {
        locale,
        user_signed_in: web.signed_in(),
        confirmed: web
            .current
            .as_ref()
            .is_some_and(|current| current.user.is_confirmed()),
        unconfirmed_email: false,
        controller_name: CONTROLLER_NAME,
        login_link: "",
        edit_user_registration_path: &web.routes.edit_user_registration_path(),
        available_sign_up_url: "",
        new_user_password_path: &web.routes.new_user_password_path(),
        new_user_confirmation_path: &web.routes.new_user_confirmation_path(),
        destroy_user_session_path: &web.routes.destroy_user_session_path(),
    });

    let body = new::render(&New {
        locale,
        request_method,
        auth_challenge_path: &web.routes.auth_challenge_path(),
        authenticity_token: Some(&token),
        return_to,
        current_password_errors: &[],
        links: &footer,
    });

    let flashes = crate::app::views::application::flashes::render(&flash_map(web));
    let page_title = new::page_title(locale);
    let request = PageRequest {
        locale,
        user: user.as_ref(),
        csrf_token: Some(&token),
        skip_csrf_meta_tags: false,
        force_color_scheme: None,
        html_classes: None,
        host: &hosts.web_domain,
        web_app: false,
        admin: false,
    };

    if oauth {
        let mascot = page::mascot_url(state).await?;
        let owned = match web.current.as_ref() {
            Some(current) => {
                Some(account_header(state, current.user.account_id, &web.routes).await?)
            }
            None => None,
        };
        let header = owned.as_ref().map(OwnedAccountHeader::borrow);
        return page::render_modal(
            state,
            &request,
            &ModalPage {
                page_title: Some(&page_title),
                body: &body,
                account_header: header.as_ref(),
                mascot_url: &mascot,
            },
        )
        .await;
    }

    page::render_auth(
        state,
        &request,
        &AuthPage {
            page_title: Some(&page_title),
            body: &body,
            flashes: &flashes,
            within_authorization_flow: web.within_authorization_flow(),
            open_graph: None,
        },
    )
    .await
}

pub struct OwnedAccountHeader {
    pub avatar_url: String,
    pub local_username_and_domain: String,
    pub destroy_user_session_path: String,
}

impl OwnedAccountHeader {
    pub fn borrow(&self) -> crate::app::views::layouts::modal::AccountHeader<'_> {
        crate::app::views::layouts::modal::AccountHeader {
            avatar_url: &self.avatar_url,
            local_username_and_domain: &self.local_username_and_domain,
            destroy_user_session_path: &self.destroy_user_session_path,
        }
    }
}

pub async fn account_header(
    state: &AppState,
    account_id: i64,
    routes: &crate::config::Routes,
) -> AppResult<OwnedAccountHeader> {
    let account = crate::models::account::find(state.reading(), account_id).await?;
    let hosts = state.hosts();
    Ok(OwnedAccountHeader {
        avatar_url: account.avatar_original_url(&state.runtime.renderer.paperclip),
        local_username_and_domain: format!("{}@{}", account.username, hosts.local_domain),
        destroy_user_session_path: crate::config::routes::with_query(
            &routes.destroy_user_session_path(),
            &[("continue", Some("true".to_owned()))],
        ),
    })
}

fn flash_map(web: &Web) -> serde_json::Map<String, serde_json::Value> {
    web.flash
        .iter()
        .map(|(key, value)| (key.to_owned(), value.clone()))
        .collect()
}
