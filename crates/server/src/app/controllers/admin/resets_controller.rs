use axum::extract::{ConnectInfo, Path, State};
use axum::http::HeaderMap;
use axum::response::Response;
use axum::routing::post;
use axum::{Extension, Router};

use crate::app::controllers::admin::base_controller::{
    self, authorize, begin_page, finish_response,
};
use crate::models::admin_action_log::LogTarget;
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new().route("/admin/accounts/{account_id}/reset", post(create))
}

pub async fn create(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    Path(account_id): Path<String>,
    headers: HeaderMap,
) -> Response {
    let mut web = crate::or_respond!(begin_page(&state, peer, &headers).await);
    let result = async {
        let account_id = crate::auth::parse_id(&account_id)?;
        let target = base_controller::user_for_account(state.writing(), account_id).await?;
        let record = base_controller::user_record(state.writing(), &target).await?;
        let current_account_id = authorize(&web, |actor| {
            crate::policies::user::reset_password(actor, &record.as_record())
        })?;

        let mut user = crate::models::user::PersistedUser::find(state.writing(), target.id).await?;
        let mut redis = state.redis.clone();
        let secret = crate::config::env::presence(&state.env, "SECRET_KEY_BASE")
            .ok_or_else(|| crate::error::AppError::Internal("missing secret".to_owned()))?;
        user.reset_password_and_notify(
            state.writing(),
            &mut redis,
            secret,
            crate::vendor::devise::stretches(state.rails_env()),
            chrono::Utc::now().naive_utc(),
        )
        .await?;

        crate::app::controllers::concerns::accountable_concern::log_action(
            state.writing(),
            current_account_id,
            "reset_password",
            LogTarget::user(target.id, target.account_acct.clone(), target.account_id),
        )
        .await?;

        Ok(web.redirect_to(&crate::config::Routes::admin_account_path(account_id)))
    }
    .await;
    finish_response(&mut web, result)
}
