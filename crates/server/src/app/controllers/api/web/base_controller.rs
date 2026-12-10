use crate::app::controllers::application_controller::{self, CurrentUser as SessionUser};
use crate::error::{AppError, AppResult};
use crate::support::action_dispatch::request::RequestEnv;
use crate::AppState;

pub async fn current_session(state: &AppState, env: &RequestEnv) -> AppResult<Option<SessionUser>> {
    let Some(secret) = crate::config::env::presence(&state.env, "SECRET_KEY_BASE") else {
        return Ok(None);
    };
    let mut redis = state.redis.clone();
    application_controller::authenticate(
        state.writing(),
        &mut redis,
        env.header("cookie"),
        secret,
        chrono::Utc::now(),
    )
    .await
}

pub async fn require_session(state: &AppState, env: &RequestEnv) -> AppResult<SessionUser> {
    let Some(current) = current_session(state, env).await? else {
        return Err(AppError::Validation(
            crate::auth::UNAUTHENTICATED_MESSAGE.to_owned(),
        ));
    };

    if !current.user.is_confirmed() {
        return Err(AppError::Forbidden(
            "Your login is missing a confirmed e-mail address".to_owned(),
        ));
    }
    if !current.user.approved {
        return Err(AppError::Forbidden(
            "Your login is currently pending approval".to_owned(),
        ));
    }
    if current.user.disabled {
        return Err(AppError::Forbidden(
            "Your login is currently disabled".to_owned(),
        ));
    }

    Ok(current)
}

pub async fn require_web_user(state: &AppState, env: &RequestEnv) -> AppResult<i64> {
    if env.header("authorization").is_some() {
        let mut headers = axum::http::HeaderMap::new();
        if let Some(value) = env
            .header("authorization")
            .and_then(|value| axum::http::HeaderValue::from_str(value).ok())
        {
            headers.insert(axum::http::header::AUTHORIZATION, value);
        }
        let current = crate::auth::CurrentUser::authenticate(&headers, state).await?;
        current.require_user()?;
        return Ok(current.user_id);
    }

    Ok(require_session(state, env).await?.user.id)
}
