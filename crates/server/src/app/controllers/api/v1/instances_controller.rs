use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::Response;
use axum::routing::get;
use axum::Router;
use serde_json::{json, Value};

use crate::app::controllers::api::v2::instances_controller as v2;
use crate::app::controllers::concerns::cache_concern;
use crate::app::controllers::concerns::deprecation_concern;
use crate::app::serializers::ap_serializer::Doc;
use crate::error::AppResult;
use crate::{app::serializers::ap_serializer, app::serializers::rest_serializer, AppState};

pub const CACHE_KEY: &str = "api/v1/instances/show:instancepresenter/-19700101000000000000000";

pub const EXPIRES_IN: i64 = 3 * 60;

pub fn deprecated_on() -> chrono::NaiveDate {
    chrono::NaiveDate::from_ymd_opt(2022, 11, 14).expect("2022-11-14 is a date")
}

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/v1/instance", get(show))
}

pub async fn show(State(state): State<AppState>, headers: HeaderMap) -> AppResult<Response> {
    v2::current_user(&headers, &state).await?;

    let mut redis = state.redis.clone();
    let body = cache_concern::render_with_cache(&mut redis, CACHE_KEY, EXPIRES_IN, || async {
        let doc = serialize(&state).await?;
        Ok(crate::vendor::active_support_json::encode(
            &ap_serializer::render_rest(&doc),
        ))
    })
    .await?;

    let mut response = v2::respond(body);
    deprecation_concern::deprecate_api(&mut response, deprecated_on(), None);
    Ok(response)
}

pub async fn serialize(state: &AppState) -> AppResult<Doc> {
    let pool = state.reading();
    let mut redis = state.redis.clone();
    let renderer = &state.runtime.renderer;
    let common = v2::load_common(state).await?;

    let thumbnail = match &common.thumbnail {
        Some(upload) => renderer
            .ctx
            .full_asset_url(&upload.file_url(&renderer.paperclip, Some("@1x"))),
        None => crate::app::helpers::routing_helper::frontend_asset_url(
            "images/preview.png",
            None,
            &state.vite.config,
            &state.vite.manifest,
            &renderer.ctx.assets,
            &renderer.ctx.routes,
        )
        .map_err(|error| crate::error::AppError::Internal(format!("{error:?}")))?,
    };

    let stats = json!({
        "user_count": crate::app::presenters::instance_presenter::user_count(pool, &mut redis).await?,
        "status_count": crate::app::presenters::instance_presenter::status_count(pool, &mut redis).await?,
        "domain_count": crate::app::presenters::instance_presenter::domain_count(pool, &mut redis).await?,
    });

    let configuration = json!({
        "accounts": {
            "max_featured_tags": crate::models::featured_tag::LIMIT,
        },
        "statuses": {
            "max_characters": crate::validators::status_length::MAX_CHARS,
            "max_media_attachments": crate::models::status::MEDIA_ATTACHMENTS_LIMIT,
            "characters_reserved_per_url": crate::validators::status_length::URL_PLACEHOLDER_CHARS,
        },
        "media_attachments": {
            "supported_mime_types": crate::models::media_attachment::supported_mime_types(),
            "image_size_limit": crate::models::media_attachment::IMAGE_LIMIT,
            "image_matrix_limit": crate::models::concerns::attachmentable::MAX_MATRIX_LIMIT,
            "video_size_limit": crate::models::media_attachment::VIDEO_LIMIT,
            "video_frame_rate_limit": crate::models::media_attachment::MAX_VIDEO_FRAME_RATE,
            "video_matrix_limit": crate::models::media_attachment::MAX_VIDEO_MATRIX_LIMIT,
        },
        "polls": {
            "max_options": crate::validators::poll_options::MAX_OPTIONS,
            "max_characters_per_option": crate::validators::poll_options::MAX_OPTION_CHARS,
            "min_expiration": crate::validators::poll_expiration::MIN_EXPIRATION,
            "max_expiration": crate::validators::poll_expiration::MAX_EXPIRATION,
        },
    });

    let everyone = crate::models::user_role::UserRoleRow::everyone(state.writing()).await?;
    let invites_enabled = everyone.as_role().can(
        &[crate::models::user_role::Privilege::InviteUsers],
        everyone.permissions,
    );

    Ok(rest_serializer::v1_instance(&rest_serializer::V1Instance {
        domain: Value::String(common.domain),
        title: Value::String(common.title),
        description: Value::String(common.short_description),
        site_description: Value::String(common.site_description),
        contact_email: Value::String(common.contact_email),
        version: Value::String(crate::app::presenters::instance_presenter::version(
            &state.env,
        )),
        urls: json!({ "streaming_api": common.streaming_api_base_url }),
        stats,
        thumbnail: Value::String(thumbnail),
        languages: json!([common.locale]),
        registrations: Value::Bool(
            crate::app::helpers::registrations::registrations_open(&common.registrations_mode)
                && !common.single_user_mode,
        ),
        approval_required: Value::Bool(crate::app::helpers::registrations::approved_registrations(
            &common.registrations_mode,
        )),
        invites_enabled: Value::Bool(invites_enabled),
        configuration,
        contact_account: common.contact_account,
        rules: common.rules,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_deprecation_header_is_the_documented_date() {
        assert_eq!(
            deprecation_concern::deprecation_timestamp(deprecated_on()),
            "@1668384000"
        );
    }
}
