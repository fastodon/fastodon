use crate::vendor::ruby_string::is_present;
use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;
use serde_json::{json, Value};

use crate::app::controllers::api::v1::instances::base_controller;
use crate::app::controllers::concerns::api::caching_concern;
use crate::app::controllers::concerns::cache_concern;
use crate::app::serializers::ap_serializer::Doc;
use crate::app::serializers::instance_i18n;
use crate::error::AppResult;
use crate::models::site_upload::{SiteUpload, ANDROID_ICON_SIZES};
use crate::vendor::psych;
use crate::{app::serializers::ap_serializer, app::serializers::rest_serializer, AppState};

pub const MODEL_NAME: &str = "instancepresenter";

pub const CACHE_KEY: &str = "api/v2/instances/show:instancepresenter/-19700101000000000000000";

pub const EXPIRES_IN: i64 = 3 * 60;

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/v2/instance", get(show))
}

pub async fn show(State(state): State<AppState>, headers: HeaderMap) -> AppResult<Response> {
    current_user(&headers, &state).await?;

    let mut redis = state.redis.clone();
    let body = cache_concern::render_with_cache(&mut redis, CACHE_KEY, EXPIRES_IN, || async {
        let doc = serialize(&state).await?;
        Ok(crate::vendor::active_support_json::encode(
            &ap_serializer::render_rest(&doc),
        ))
    })
    .await?;

    Ok(respond(body))
}

pub fn respond(body: String) -> Response {
    let mut response = (
        [(
            axum::http::header::CONTENT_TYPE,
            crate::support::action_dispatch::mime::JSON_UTF8,
        )],
        body,
    )
        .into_response();
    base_controller::vary_by_nothing(&mut response);
    caching_concern::cache_even_if_authenticated(&mut response);
    response
}

pub async fn current_user(
    headers: &HeaderMap,
    state: &AppState,
) -> AppResult<Option<crate::auth::CurrentUser>> {
    if !state.runtime.config.limited_federation_mode {
        return Ok(None);
    }
    base_controller::current_user(headers, state).await
}

pub struct Common {
    pub domain: String,
    pub title: String,
    pub short_description: String,
    pub site_description: String,
    pub contact_email: String,
    pub contact_account: Option<Doc>,
    pub locale: &'static str,
    pub rules: Vec<Doc>,
    pub thumbnail: Option<SiteUpload>,
    pub registrations_mode: String,
    pub single_user_mode: bool,
    pub streaming_api_base_url: String,
}

pub async fn load_common(state: &AppState) -> AppResult<Common> {
    let pool = state.reading();
    let mut redis = state.redis.clone();
    let renderer = &state.runtime.renderer;
    let settings = &state.runtime.settings;

    let contact_row = crate::app::presenters::instance_presenter::contact_account(
        pool,
        &mut redis,
        settings,
        &renderer.tag_manager,
    )
    .await?;
    let contact_account = match contact_row {
        Some(row) => Some(
            crate::app::lib::inline_renderer::account_doc(pool, &mut redis, renderer, &row, None)
                .await?,
        ),
        None => None,
    };

    let mut rules = Vec::new();
    for (rule, translations) in crate::app::presenters::instance_presenter::rules(pool).await? {
        rules.push(rest_serializer::rule(&rule.facts(&translations)));
    }

    let hosts = state.hosts();

    Ok(Common {
        domain: crate::app::presenters::instance_presenter::domain(&hosts),
        title: crate::app::presenters::instance_presenter::title(pool, &mut redis, settings)
            .await?,
        short_description: crate::app::presenters::instance_presenter::description(
            pool, &mut redis, settings,
        )
        .await?,
        site_description: state
            .runtime
            .settings
            .read_string(pool, &mut redis, "site_description")
            .await?,
        contact_email: crate::app::presenters::instance_presenter::contact_email(
            pool, &mut redis, settings,
        )
        .await?,
        contact_account,
        locale: crate::config::i18n::default_locale(&state.env),
        rules,
        thumbnail: crate::app::presenters::instance_presenter::thumbnail(pool, &mut redis).await?,
        registrations_mode: state
            .runtime
            .settings
            .read_string(pool, &mut redis, "registrations_mode")
            .await?,
        single_user_mode: crate::config::single_user_mode::single_user_mode(&state.env),
        streaming_api_base_url: hosts.streaming_api_base_url,
    })
}

pub async fn serialize(state: &AppState) -> AppResult<Doc> {
    let pool = state.reading();
    let mut redis = state.redis.clone();
    let renderer = &state.runtime.renderer;
    let common = load_common(state).await?;
    let limited_federation = state.runtime.config.limited_federation_mode;

    let active_month = if limited_federation {
        0
    } else {
        crate::app::presenters::instance_presenter::active_user_count(
            &mut redis,
            crate::app::presenters::instance_presenter::DEFAULT_ACTIVE_WEEKS,
            chrono::Utc::now(),
        )
        .await?
    };

    let thumbnail_description = state
        .runtime
        .settings
        .read_string(pool, &mut redis, "thumbnail_description")
        .await?;
    let thumbnail = match &common.thumbnail {
        Some(upload) => {
            let at_1x = renderer
                .ctx
                .full_asset_url(&upload.file_url(&renderer.paperclip, Some("@1x")));
            let at_2x = renderer
                .ctx
                .full_asset_url(&upload.file_url(&renderer.paperclip, Some("@2x")));
            json!({
                "url": at_1x,
                "blurhash": upload.blurhash,
                "versions": { "@1x": at_1x, "@2x": at_2x },
                "description": thumbnail_description,
            })
        }
        None => json!({
            "url": frontend_asset_url(state, "images/preview.png")?,
            "description": instance_i18n::default_thumbnail_description(common.locale),
        }),
    };

    let app_icon = crate::app::presenters::instance_presenter::app_icon(pool, &mut redis).await?;
    let root_url = renderer.ctx.routes.root_url();
    let mut icons = Vec::new();
    for size in ANDROID_ICON_SIZES {
        let src = match &app_icon {
            Some(upload) => {
                let path = upload.file_url(&renderer.paperclip, Some(&size.to_string()));
                if is_present(&path) {
                    crate::vendor::ruby_uri::join(&root_url, &path)
                        .map_err(|error| crate::error::AppError::Internal(format!("{error:?}")))?
                } else {
                    path
                }
            }
            None => frontend_asset_url(state, &format!("icons/android-chrome-{size}x{size}.png"))?,
        };
        icons.push(json!({ "src": src, "size": format!("{size}x{size}") }));
    }

    let terms_present = crate::models::terms_of_service::TermsOfService::current(pool)
        .await?
        .is_some();
    let routes = &renderer.ctx.routes;

    let configuration = json!({
        "urls": {
            "streaming": common.streaming_api_base_url,
            "status": crate::app::presenters::instance_presenter::status_page_url(pool, &mut redis, &state.runtime.settings).await?,
            "about": routes.about_url(),
            "privacy_policy": routes.privacy_policy_url(),
            "terms_of_service": if terms_present { Value::String(routes.terms_of_service_url()) } else { Value::Null },
        },
        "vapid": {
            "public_key": crate::config::env::get(&state.env, "VAPID_PUBLIC_KEY"),
        },
        "accounts": {
            "max_display_name_length": crate::models::account::DISPLAY_NAME_LENGTH_LIMIT,
            "max_note_length": crate::models::account::NOTE_LENGTH_LIMIT,
            "max_avatar_description_length": crate::models::account::AVATAR_MAX_DESCRIPTION_LENGTH,
            "max_header_description_length": crate::models::account::HEADER_MAX_DESCRIPTION_LENGTH,
            "max_featured_tags": crate::models::featured_tag::LIMIT,
            "max_pinned_statuses": crate::validators::status_pin::PIN_LIMIT,
            "max_profile_fields": crate::models::account::DEFAULT_FIELDS_SIZE,
            "profile_field_name_limit": crate::models::account::field::MAX_CHARACTERS_LOCAL,
            "profile_field_value_limit": crate::models::account::field::MAX_CHARACTERS_LOCAL,
        },
        "statuses": {
            "max_characters": crate::validators::status_length::MAX_CHARS,
            "max_media_attachments": crate::models::status::MEDIA_ATTACHMENTS_LIMIT,
            "characters_reserved_per_url": crate::validators::status_length::URL_PLACEHOLDER_CHARS,
        },
        "media_attachments": {
            "description_limit": crate::models::media_attachment::MAX_DESCRIPTION_LENGTH,
            "image_matrix_limit": crate::models::concerns::attachmentable::MAX_MATRIX_LIMIT,
            "image_size_limit": crate::models::media_attachment::IMAGE_LIMIT,
            "supported_mime_types": crate::models::media_attachment::supported_mime_types(),
            "video_frame_rate_limit": crate::models::media_attachment::MAX_VIDEO_FRAME_RATE,
            "video_matrix_limit": crate::models::media_attachment::MAX_VIDEO_MATRIX_LIMIT,
            "video_size_limit": crate::models::media_attachment::VIDEO_LIMIT,
        },
        "polls": {
            "max_options": crate::validators::poll_options::MAX_OPTIONS,
            "max_characters_per_option": crate::validators::poll_options::MAX_OPTION_CHARS,
            "min_expiration": crate::validators::poll_expiration::MIN_EXPIRATION,
            "max_expiration": crate::validators::poll_expiration::MAX_EXPIRATION,
        },
        "translation": {
            "enabled": crate::app::lib::translation_service::configured_p(),
        },
        "timelines_access": {
            "live_feeds": {
                "local": state.runtime.settings.read_string(pool, &mut redis, "local_live_feed_access").await?,
                "remote": state.runtime.settings.read_string(pool, &mut redis, "remote_live_feed_access").await?,
            },
            "hashtag_feeds": {
                "local": state.runtime.settings.read_string(pool, &mut redis, "local_topic_feed_access").await?,
                "remote": state.runtime.settings.read_string(pool, &mut redis, "remote_topic_feed_access").await?,
            },
            "trending_link_feeds": {
                "local": state.runtime.settings.read_string(pool, &mut redis, "local_topic_feed_access").await?,
                "remote": state.runtime.settings.read_string(pool, &mut redis, "remote_topic_feed_access").await?,
            },
        },
        "limited_federation": limited_federation,
        "collections": {
            "max_items": crate::models::collection::MAX_ITEMS,
            "max_name_length": crate::models::collection::LOCAL_NAME_LIMIT,
            "max_description_length": crate::models::collection::LOCAL_DESCRIPTION_LIMIT,
        },
    });

    let registrations_enabled =
        crate::app::helpers::registrations::registrations_open(&common.registrations_mode)
            && !common.single_user_mode;
    let closed_registrations_message = state
        .runtime
        .settings
        .read_string(pool, &mut redis, "closed_registrations_message")
        .await?;
    let message = if registrations_enabled || !is_present(&closed_registrations_message) {
        Value::Null
    } else {
        Value::String(crate::app::lib::markdown::render_without_images(
            &closed_registrations_message,
        ))
    };
    let min_age = state
        .runtime
        .settings
        .read(pool, &mut redis, "min_age")
        .await?;
    let require_invite_text = state
        .runtime
        .settings
        .read_bool(pool, &mut redis, "require_invite_text")
        .await?;

    let registrations = json!({
        "enabled": registrations_enabled,
        "approval_required": crate::app::helpers::registrations::approved_registrations(&common.registrations_mode),
        "reason_required": crate::app::helpers::registrations::approved_registrations(&common.registrations_mode)
            && require_invite_text,
        "message": message,
        "min_age": presence(&min_age),
        "url": crate::config::env::get(&state.env, "SSO_ACCOUNT_SIGN_UP"),
        "oauth": true,
    });

    let wrapstodon = crate::app::lib::annual_report::current_campaign(
        pool,
        &mut redis,
        &state.runtime.settings,
        chrono::Utc::now(),
    )
    .await?;

    Ok(rest_serializer::instance(&rest_serializer::Instance {
        domain: Value::String(common.domain),
        title: Value::String(common.title),
        version: Value::String(crate::app::presenters::instance_presenter::version(
            &state.env,
        )),
        source_url: Value::String(crate::app::presenters::instance_presenter::source_url(
            &state.env,
        )),
        description: Value::String(common.short_description),
        usage: json!({ "users": { "active_month": active_month } }),
        thumbnail,
        icon: Value::Array(icons),
        languages: json!([common.locale]),
        configuration,
        registrations,
        api_versions: json!({ "mastodon": crate::support::version::MASTODON_API_VERSION }),
        wrapstodon: wrapstodon.map_or(Value::Null, Value::from),
        contact_email: Value::String(common.contact_email),
        contact_account: common.contact_account,
        rules: common.rules,
    }))
}

fn frontend_asset_url(state: &AppState, source: &str) -> AppResult<String> {
    crate::app::helpers::routing_helper::frontend_asset_url(
        source,
        None,
        &state.vite.config,
        &state.vite.manifest,
        &state.runtime.renderer.ctx.assets,
        &state.runtime.renderer.ctx.routes,
    )
    .map_err(|error| crate::error::AppError::Internal(format!("{error:?}")))
}

pub fn presence(value: &psych::Value) -> Value {
    match value {
        psych::Value::Null | psych::Value::Bool(false) => Value::Null,
        psych::Value::Bool(true) => Value::Bool(true),
        psych::Value::Int(digits) => digits.parse::<i64>().map_or(Value::Null, Value::from),
        psych::Value::Float(number) => Value::from(*number),
        psych::Value::Str(text) | psych::Value::Symbol(text) => {
            if is_present(text) {
                Value::String(text.clone())
            } else {
                Value::Null
            }
        }
        psych::Value::Array(items) => {
            if items.is_empty() {
                Value::Null
            } else {
                Value::Array(items.iter().map(presence).collect())
            }
        }
        psych::Value::Hash(entries) | psych::Value::IndifferentHash(entries) => {
            if entries.is_empty() {
                Value::Null
            } else {
                Value::Object(
                    entries
                        .iter()
                        .map(|(key, value)| {
                            (key.as_str().unwrap_or_default().to_owned(), presence(value))
                        })
                        .collect(),
                )
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cache_key_pins_the_ams_model_stamp() {
        assert_eq!(
            CACHE_KEY,
            format!(
                "api/v2/instances/show:{MODEL_NAME}/-{}",
                crate::app::presenters::activitypub_presenter::collection_presenter::UPDATED_AT
            )
        );
    }

    #[test]
    fn a_blank_setting_reads_as_absent() {
        assert_eq!(presence(&psych::Value::Null), Value::Null);
        assert_eq!(presence(&psych::Value::Str(String::new())), Value::Null);
        assert_eq!(presence(&psych::Value::Str("  ".to_owned())), Value::Null);
        assert_eq!(presence(&psych::Value::Bool(false)), Value::Null);
        assert_eq!(
            presence(&psych::Value::Str("16".to_owned())),
            Value::String("16".to_owned())
        );
        assert_eq!(
            presence(&psych::Value::Int("16".to_owned())),
            Value::from(16)
        );
    }
}
