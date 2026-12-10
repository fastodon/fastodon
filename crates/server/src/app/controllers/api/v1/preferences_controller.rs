use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};
use serde_json::Value;

use crate::auth::CurrentUser;
use crate::error::{AppError, AppResult};
use crate::models::concerns::user::has_settings::HasSettings;
use crate::{app::serializers::ap_serializer, app::serializers::rest_serializer, AppState};

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/v1/preferences", get(index))
}

pub async fn index(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<Value>> {
    user.require_scope(&["read", "read:accounts"])?;

    let locale = crate::app::controllers::concerns::localized::current_locale(&state.env);
    let settings = HasSettings::load(state.reading(), user.user_id, &locale)
        .await
        .map_err(|error| AppError::Internal(error.to_string()))?;

    Ok(Json(ap_serializer::render_rest(
        &rest_serializer::preferences(&rest_serializer::Preferences {
            posting_default_privacy: Some(settings.setting_default_privacy()),
            posting_default_sensitive: settings.setting_default_sensitive(),
            posting_default_language: settings.preferred_posting_language(),
            posting_default_quote_policy: Some(settings.setting_default_quote_policy()),
            reading_default_sensitive_media: settings.setting_display_media(),
            reading_default_sensitive_text: settings.setting_expand_spoilers(),
            reading_autoplay_gifs: settings.setting_auto_play_gif(),
            displaying_own_boosts: settings.setting_display_own_boosts(),
            displaying_own_posts: settings.setting_display_own_posts(),
        }),
    )))
}
