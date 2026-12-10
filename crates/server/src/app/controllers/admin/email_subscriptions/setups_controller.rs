use axum::extract::{ConnectInfo, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};

use crate::app::controllers::admin::base_controller::{
    begin_page, finish_page, finish_redirect, finish_response,
};
use crate::app::controllers::admin::email_subscriptions_controller::{
    authorize, set_feature, EMAIL_SUBSCRIPTIONS_PATH, SETUP_PATH,
};
use crate::app::controllers::application_controller::Web;
use crate::app::lib::validation_error_formatter::ToEntry;
use crate::app::views::admin::email_subscriptions::setups::show::{self as show_view, Show};
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::page;
use crate::app::views::shared::error_messages;
use crate::error::{AppError, AppResult};
use crate::models::form::email_subscriptions_confirmation::EmailSubscriptionsConfirmation;
use crate::vendor::action_controller::{self, Parameters};
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new().route(SETUP_PATH, get(show).post(create))
}

async fn require_enabled(state: &AppState) -> AppResult<()> {
    if crate::config::email_subscriptions::enabled(&state.env) {
        Ok(())
    } else {
        Err(AppError::NotFound)
    }
}

pub async fn show(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        require_enabled(&state).await?;
        authorize(&web, crate::policies::email_subscription::enable)?;
        render_show(
            &state,
            &mut web,
            &EmailSubscriptionsConfirmation::default(),
            &[],
        )
        .await
    }
    .await;
    finish_page(&mut web, result)
}

pub async fn create(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    request: axum::extract::Request,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        require_enabled(&state).await?;
        authorize(&web, crate::policies::email_subscription::enable)?;
        let params = Parameters::from_request(request).await?;
        params.require("form_email_subscriptions_confirmation")?;

        let field = |name: &str| {
            params
                .dig(&["form_email_subscriptions_confirmation", name])
                .and_then(action_controller::to_param_string)
                .map(|value| crate::vendor::active_model::truthy(Some(value.as_str())))
        };
        let form = EmailSubscriptionsConfirmation {
            agreement_email_volume: field("agreement_email_volume"),
            agreement_privacy_and_terms: field("agreement_privacy_and_terms"),
        };

        let errors = form.validate();
        if errors.is_empty() {
            set_feature(&state, true).await?;
            return Ok(finish_redirect(&mut web, EMAIL_SUBSCRIPTIONS_PATH));
        }
        let messages: Vec<String> = errors
            .iter()
            .map(|error| error.message().to_owned())
            .collect();
        let rendered = render_show(&state, &mut web, &form, &messages).await;
        Ok(finish_page(&mut web, rendered))
    }
    .await;
    finish_response(&mut web, result)
}

async fn render_show(
    state: &AppState,
    web: &mut Web,
    form: &EmailSubscriptionsConfirmation,
    errors: &[String],
) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let token = web.csrf_token();
    let messages = error_messages::render(&locale, errors.len(), &[]);

    let body = show_view::render(&Show {
        locale: &locale,
        url: SETUP_PATH,
        authenticity_token: Some(&token),
        error_messages: &messages,
        agreement_email_volume: form.agreement_email_volume.unwrap_or(false),
        agreement_privacy_and_terms: form.agreement_privacy_and_terms.unwrap_or(false),
    });
    let title = show_view::page_title(&locale);
    let heading = show_view::heading(&locale);

    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: &title,
            heading: Some(&heading),
            heading_actions: None,
            body: &body,
            current_path: SETUP_PATH.to_owned(),
        },
    )
    .await
}
