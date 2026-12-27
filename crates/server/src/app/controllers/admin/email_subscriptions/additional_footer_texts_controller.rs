use axum::extract::{ConnectInfo, State};
use axum::http::HeaderMap;
use axum::response::Response;
use axum::routing::get;
use axum::{Extension, Router};

use crate::app::controllers::admin::base_controller::{begin_page, finish_page, finish_response};
use crate::app::controllers::admin::email_subscriptions_controller::authorize;
use crate::app::controllers::admin::email_subscriptions_controller::{
    EMAIL_SUBSCRIPTIONS_PATH, FOOTER_TEXT_PATH,
};
use crate::app::controllers::application_controller::Web;
use crate::app::views::admin::email_subscriptions::additional_footer_texts::show::{
    self as show_view, Show,
};
use crate::app::views::admin_page;
use crate::app::views::page;
use crate::app::views::shared::error_messages;
use crate::app::views::views_i18n::t;
use crate::error::AppResult;
use crate::models::form::admin_settings as form_model;
use crate::vendor::action_controller::Parameters;
use crate::AppState;

pub const KEY: &str = "email_footer_text";

pub fn routes() -> Router<AppState> {
    Router::new().route(FOOTER_TEXT_PATH, get(show).patch(update).put(update))
}

pub async fn show(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
) -> Response {
    let mut web = crate::or_respond!(begin_page(&state, peer, &headers).await);
    let result = async {
        authorize(&web, crate::policies::settings::show)?;
        let mut redis = state.redis.clone();
        let value = state
            .runtime
            .settings
            .read_string(state.reading(), &mut redis, KEY)
            .await?;
        render_show(&state, &mut web, Some(&value), &[]).await
    }
    .await;
    finish_page(&mut web, result)
}

pub async fn update(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    request: axum::extract::Request,
) -> Response {
    let mut web = crate::or_respond!(begin_page(&state, peer, &headers).await);
    let result = async {
        authorize(&web, crate::policies::settings::update)?;
        let params = Parameters::from_request(request).await?;
        params.require(form_model::OBJECT_PARAM)?;

        let value = params
            .dig_string(&[form_model::OBJECT_PARAM, KEY])
            .unwrap_or_default();

        let mut redis = state.redis.clone();
        crate::models::setting::write(
            state.writing(),
            &mut redis,
            &state.runtime.settings.prefix,
            KEY,
            &crate::vendor::psych::Value::Str(value.clone()),
        )
        .await?;

        let locale = web.locale();
        web.flash.set(
            "notice",
            serde_json::Value::String(t(&locale, "generic.changes_saved_msg").to_owned()),
        );
        Ok(web.redirect_to(EMAIL_SUBSCRIPTIONS_PATH))
    }
    .await;
    finish_response(&mut web, result)
}

async fn render_show(
    state: &AppState,
    web: &mut Web,
    value: Option<&str>,
    errors: &[String],
) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let token = web.csrf_token();
    let messages = error_messages::render(&locale, errors.len(), &[]);

    let body = show_view::render(&Show {
        locale: &locale,
        url: FOOTER_TEXT_PATH,
        authenticity_token: Some(&token),
        error_messages: &messages,
        email_footer_text: value,
    });
    let title = show_view::page_title(&locale);

    admin_page::render_plain(state, web, &locale, &title, &body, FOOTER_TEXT_PATH).await
}
