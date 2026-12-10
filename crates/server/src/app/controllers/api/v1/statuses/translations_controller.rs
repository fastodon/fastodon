use axum::extract::{Path, State};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};

use crate::app::controllers::api::v1::statuses::base_controller;
use crate::app::controllers::concerns::localized::LocaleRequest;
use crate::app::services::translate_status_service;
use crate::auth::CurrentUser;
use crate::error::{AppError, AppResult};
use crate::{app::serializers::ap_serializer, app::serializers::rest_serializer, AppState};

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/v1/statuses/{status_id}/translate", post(create))
}

pub async fn create(
    State(state): State<AppState>,
    user: CurrentUser,
    locale_request: LocaleRequest,
    Path(status_id): Path<String>,
) -> AppResult<Response> {
    let status_id = crate::auth::parse_id(&status_id)?;
    let status = base_controller::set_status(&state, status_id, Some(user.account_id)).await?;
    user.require_scope(&["read", "read:statuses"])?;
    let locale = locale_request.resolve(&state.env, user.locale.as_deref());

    let configuration = crate::app::lib::translation_service::Configuration::from_env();
    let service = configuration.service().map_err(AppError::from)?;

    let renderer = &state.runtime.renderer;
    let mut redis = state.redis.clone();

    let author = crate::models::account::find(state.reading(), status.account_id).await?;
    let content_html = crate::app::lib::inline_renderer::format_status_content(
        state.reading(),
        &mut redis,
        renderer,
        &status,
    )
    .await?;

    let poll_options = match status.poll_id {
        Some(poll_id) => crate::models::poll::PollRow::find_optional(state.reading(), poll_id)
            .await?
            .map(|poll| {
                poll.decision(false)
                    .loaded_options(chrono::Utc::now().timestamp() as f64)
            })
            .unwrap_or_default(),
        None => Vec::new(),
    };

    let media_attachments =
        crate::models::media_attachment::MediaAttachmentRow::for_status(state.reading(), status.id)
            .await?;

    let emoji_rows = crate::models::custom_emoji::CustomEmojiRow::from_text(
        state.reading(),
        &mut redis,
        &format!("{} {}", status.text, status.spoiler_text),
        author.domain.as_deref(),
    )
    .await?;
    let custom_emojis =
        crate::app::lib::emoji_formatter::CustomEmoji::from_records(&emoji_rows, renderer)?;

    let translation = translate_status_service::call(
        &mut redis,
        &service,
        &state.request,
        &status,
        &locale,
        &translate_status_service::Inputs {
            content_html: Some(content_html),
            spoiler_text: &status.spoiler_text,
            poll_options: &poll_options,
            media_attachments: &media_attachments,
            custom_emojis: &custom_emojis,
        },
    )
    .await
    .map_err(|error| error.localized(&locale))?;

    Ok(
        Json(ap_serializer::render_rest(&rest_serializer::translation(
            &translation.to_rest(),
        )))
        .into_response(),
    )
}
