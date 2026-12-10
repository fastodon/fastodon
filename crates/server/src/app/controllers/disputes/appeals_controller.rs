use axum::extract::{ConnectInfo, Path, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Extension, Router};

use crate::app::controllers::disputes::base_controller::begin;
use crate::app::views::views_i18n::t;
use crate::error::AppError;
use crate::support::action_dispatch::flash::NOTICE;
use crate::vendor::action_controller::Parameters;
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new().route("/disputes/strikes/{strike_id}/appeal", post(create))
}

pub async fn create(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(strike_id): Path<String>,
    request: axum::extract::Request,
) -> Response {
    let mut web = match begin(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let Some(current) = web.current.clone() else {
            let path = web.routes.new_user_session_path();
            return Ok(web.redirect_to(&path));
        };
        let strike_id = strike_id.parse::<i64>().map_err(|_| AppError::NotFound)?;
        let params = Parameters::from_request(request).await?;

        let strike =
            match crate::models::account_warning::AccountWarning::find(state.reading(), strike_id)
                .await?
            {
                Some(strike) if strike.target_account_id == Some(current.user.account_id) => strike,
                _ => return Err(AppError::NotFound),
            };

        let now = chrono::Utc::now().timestamp();
        let record = crate::policies::Record {
            target_account_id: strike.target_account_id,
            appeal_eligible: strike.is_appeal_eligible(now),
            ..crate::policies::Record::default()
        };
        if !crate::policies::account_warning::appeal(&current.actor(), &record) {
            return Err(AppError::NotPermitted);
        }

        let text = params
            .dig(&["appeal", "text"])
            .and_then(crate::vendor::action_controller::to_param_string)
            .unwrap_or_default();

        let mut redis = state.redis.clone();
        Ok(
            match crate::app::services::appeal_service::call(
                state.writing(),
                &mut redis,
                &strike,
                &text,
            )
            .await
            {
                Ok(_) => {
                    let locale = web.locale();
                    web.flash.set(
                        NOTICE,
                        serde_json::Value::String(
                            t(&locale, "disputes.strikes.appealed_msg").to_owned(),
                        ),
                    );
                    let path = web.routes.disputes_strike_path(strike.id);
                    web.redirect_to(&path)
                }
                Err(AppError::Validation(message)) => {
                    crate::app::controllers::disputes::strikes_controller::render_show_with_errors(
                        &state,
                        &mut web,
                        strike.id,
                        &text,
                        &[message],
                    )
                    .await
                }
                Err(AppError::RecordInvalid(validation)) => {
                    let locale = web.locale();
                    let messages: Vec<String> = validation
                        .details(&locale)
                        .iter()
                        .flat_map(|group| group.messages.iter().cloned())
                        .collect();
                    crate::app::controllers::disputes::strikes_controller::render_show_with_errors(
                        &state, &mut web, strike.id, &text, &messages,
                    )
                    .await
                }
                Err(error) => web.halt(error),
            },
        )
    }
    .await;
    web.respond(result)
}
