use std::collections::HashMap;

use axum::extract::{ConnectInfo, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::{Extension, Router};

use crate::app::controllers::application_controller::Web;
use crate::app::controllers::settings::base_controller::{begin_page, finish_html};
use crate::app::controllers::settings::two_factor_authentication_methods_controller as methods;
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::page;
use crate::app::views::settings::two_factor_authentication::recovery_codes::index::{
    self as index_view, Index,
};
use crate::app::views::views_i18n::t;
use crate::error::{AppError, AppResult};
use crate::vendor::action_controller::Parameters;
use crate::AppState;

pub const RECOVERY_CODES_PATH: &str = "/settings/two_factor_authentication/recovery_codes";

pub fn routes() -> Router<AppState> {
    Router::new().route(RECOVERY_CODES_PATH, axum::routing::post(create))
}

pub async fn create(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    request: axum::extract::Request,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers, methods::GUARDS).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let params = Parameters::from_request(request).await?;
        let query = params.strings();
        if let Some(response) = methods::challenge(
            &state,
            &mut web,
            &params,
            &query,
            RECOVERY_CODES_PATH,
            "post",
        )
        .await?
        {
            return Ok(response);
        }

        let Some(current) = web.current.clone() else {
            return Err(AppError::Internal("missing user".to_owned()));
        };
        let user =
            crate::models::user::PersistedUser::find(state.reading(), current.user.id).await?;
        let rails_env = state.rails_env();
        let codes = user
            .generate_otp_backup_codes(
                state.writing(),
                None,
                crate::vendor::devise::stretches(rails_env),
            )
            .await?;

        let locale = web.locale();
        let mut redis = state.redis.clone();
        crate::app::workers::user_mail_delivery::enqueue(
            &mut redis,
            current.user.id,
            crate::app::workers::user_mail_delivery::Action::TwoFactorRecoveryCodesChanged,
            &locale,
            None,
        )
        .await?;

        web.flash.set_now(
            "notice",
            serde_json::Value::String(
                t(
                    &locale,
                    "two_factor_authentication.recovery_codes_regenerated",
                )
                .to_owned(),
            ),
        );
        let rendered = render_index(&state, &mut web, &codes, &query).await?;
        Ok(finish_html(&mut web, rendered))
    }
    .await;
    web.respond(result)
}

pub async fn render_index(
    state: &AppState,
    web: &mut Web,
    codes: &[String],
    query: &HashMap<String, String>,
) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let return_to = query
        .contains_key("oauth")
        .then(|| stored_location(web))
        .flatten();

    let body = index_view::render(&Index {
        locale: &locale,
        codes,
        return_to_app_url: return_to.as_deref(),
    });
    let title = index_view::page_title(&locale);

    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: &title,
            heading: None,
            heading_actions: None,
            body: &body,
            current_path: RECOVERY_CODES_PATH.to_owned(),
        },
    )
    .await
}

pub fn stored_location(web: &Web) -> Option<String> {
    web.rails_session
        .get_str("user_return_to")
        .map(str::to_owned)
}
