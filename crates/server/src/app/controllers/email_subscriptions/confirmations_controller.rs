use axum::extract::{ConnectInfo, RawQuery, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};

use crate::app::controllers::application_controller::{begin_web, Guards, Web};
use crate::app::controllers::concerns::localized::LocaleRequest;
use crate::app::helpers::accounts_helper;
use crate::app::mailers::delivery::DeliveryConfig;
use crate::app::views::email_subscriptions::confirmations::show::{self, Show};
use crate::app::views::page::{self, AuthPage, Request as PageRequest};
use crate::error::{AppError, AppResult};
use crate::models::email_subscription::EmailSubscription;
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new().route("/email_subscriptions/confirmation", get(show))
}

pub async fn show(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    locale_request: LocaleRequest,
    RawQuery(raw): RawQuery,
) -> Response {
    let mut web = crate::or_respond!(
        begin_web(
            &state,
            peer.map(|Extension(ConnectInfo(peer))| peer),
            &headers,
            Guards::default(),
        )
        .await
    );
    let result = async {
        let params = crate::vendor::action_controller::Parameters::from_query(raw.as_deref())?;
        let Some(token) = params.string("confirmation_token") else {
            return Err(AppError::NotFound);
        };
        let subscription =
            EmailSubscription::find_by_confirmation_token(state.reading(), &token).await?;
        let subscription = if subscription.is_confirmed() {
            subscription
        } else {
            subscription.confirm(state.writing()).await?
        };
        let user_locale = web
            .current
            .as_ref()
            .and_then(|current| current.locale.as_deref());
        let locale = locale_request.resolve(&state.env, user_locale);
        Ok(
            match render_show(&state, &mut web, &subscription, &locale).await {
                Ok(rendered) => web.finish(rendered.into_response()),
                Err(error) => web.halt(error),
            },
        )
    }
    .await;
    web.respond(result)
}

async fn render_show(
    state: &AppState,
    web: &mut Web,
    subscription: &EmailSubscription,
    locale: &str,
) -> AppResult<page::Rendered> {
    let account = subscription.account(state.reading()).await?;
    let display_name = accounts_helper::display_name(
        Some(&account.display_name),
        &account.username,
        false,
        |value| value.to_owned(),
    );
    let hosts = state.hosts();
    let sender = DeliveryConfig::from_env(&state.env, &hosts.local_domain).from_address;
    let signed = crate::vendor::signed_global_id::generate(
        &web.secret_key_base,
        "EmailSubscription",
        subscription.id,
        "unsubscribe",
        chrono::Utc::now(),
    );
    let unsubscribe_url = web.routes.unsubscribe_url(&signed, None);
    let user = crate::app::views::page::UserChrome::for_web(state, web).await?;
    let csrf_token = web.csrf_token();
    let body = show::render(&Show {
        locale,
        display_name: &display_name.text,
        sender: &sender,
        unsubscribe_url: &unsubscribe_url,
    });
    let flashes = crate::app::views::application::flashes::render(&web.flash.to_map());
    let page_title = show::page_title(locale);
    page::render_auth(
        state,
        &PageRequest::new(locale, user.as_ref(), &csrf_token, &hosts.web_domain),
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
