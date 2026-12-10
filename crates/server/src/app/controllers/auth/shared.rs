use crate::app::controllers::application_controller::Web;
use crate::app::views::auth::shared::links::{self, Links};
use crate::app::views::views_i18n::t;
use crate::error::AppResult;
use crate::vendor::ruby_string::is_blank;
use crate::AppState;

pub async fn registrations_mode(state: &AppState) -> AppResult<String> {
    let mut redis = state.redis.clone();
    state
        .runtime
        .settings
        .read_string(state.reading(), &mut redis, "registrations_mode")
        .await
}

pub async fn contact_email(state: &AppState) -> AppResult<String> {
    let mut redis = state.redis.clone();
    state
        .runtime
        .settings
        .read_string(state.reading(), &mut redis, "site_contact_email")
        .await
}

pub async fn available_sign_up_url(state: &AppState, web: &Web) -> AppResult<String> {
    let mode = registrations_mode(state).await?;
    Ok(
        match crate::app::helpers::registrations::available_sign_up_url(
            &mode,
            crate::config::env::is_true(&state.env, "OMNIAUTH_ONLY"),
        ) {
            crate::app::helpers::registrations::AvailableSignUpUrl::ExternalJoinMastodon => {
                "https://joinmastodon.org/".to_owned()
            }
            crate::app::helpers::registrations::AvailableSignUpUrl::Internal => {
                web.routes.new_user_registration_url()
            }
        },
    )
}

pub fn omniauth_provider_names(state: &AppState) -> Vec<String> {
    crate::app::lib::content_security_policy::omniauth_providers(&state.env)
        .iter()
        .map(|provider| provider.name().to_owned())
        .collect()
}

pub fn omniauth_authorize_path(provider: &str) -> String {
    format!(
        "/auth/auth/{}",
        crate::config::routes::escape_segment(provider)
    )
}

pub fn login_link(state: &AppState, web: &Web, locale: &str) -> String {
    login_link_labelled(state, web, t(locale, "auth.login"))
}

pub fn login_link_labelled(state: &AppState, web: &Web, label: &str) -> String {
    let providers = omniauth_provider_names(state);
    let target = crate::app::helpers::application_helper::link_to_login_target(
        crate::config::env::is_true(&state.env, "OMNIAUTH_ONLY"),
        !providers.is_empty(),
        &providers,
        &web.routes.new_user_session_path(),
        omniauth_authorize_path,
    );
    let mut options = vec![];
    if target.post {
        options.push((
            "method".to_owned(),
            crate::vendor::action_view::AttrValue::str("post"),
        ));
    }
    crate::vendor::action_view::link_to(
        Some(&crate::vendor::action_view::Content::text(label)),
        &target.path,
        &options,
    )
}

pub struct Footer<'a> {
    pub locale: &'a str,
    pub controller_name: &'a str,
}

pub async fn footer(state: &AppState, web: &mut Web, footer: &Footer<'_>) -> AppResult<String> {
    let sign_up_url = available_sign_up_url(state, web).await?;
    let login = login_link(state, web, footer.locale);
    let (user_signed_in, confirmed, unconfirmed_email) = match web.current.as_ref() {
        Some(current) => {
            let pending: Option<String> =
                sqlx::query_scalar("SELECT unconfirmed_email FROM users WHERE id=$1")
                    .bind(current.user.id)
                    .fetch_one(state.reading())
                    .await?;
            (
                true,
                current.user.is_confirmed(),
                pending.is_some_and(|value| !is_blank(&value)),
            )
        }
        None => (false, true, false),
    };

    Ok(links::render(&Links {
        locale: footer.locale,
        user_signed_in,
        confirmed,
        unconfirmed_email,
        controller_name: footer.controller_name,
        login_link: &login,
        edit_user_registration_path: &web.routes.edit_user_registration_path(),
        available_sign_up_url: &sign_up_url,
        new_user_password_path: &web.routes.new_user_password_path(),
        new_user_confirmation_path: &web.routes.new_user_confirmation_path(),
        destroy_user_session_path: &web.routes.destroy_user_session_path(),
    }))
}

/// `config.responder.error_status = :unprocessable_content` (config/initializers/devise.rb):
/// a Devise form re-rendered with errors answers 422. A response that is not the rendered
/// page (a redirect or an error) keeps its status.
pub fn devise_error_status(mut response: axum::response::Response) -> axum::response::Response {
    if response.status() == axum::http::StatusCode::OK {
        *response.status_mut() = axum::http::StatusCode::UNPROCESSABLE_ENTITY;
    }
    response
}
