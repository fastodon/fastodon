use crate::app::serializers::seo::profile_page_serializer::{self, ProfilePage};
use crate::app::serializers::seo::social_media_posting_serializer::{self, SocialMediaPosting};
use crate::error::AppResult;
use crate::models::status::Visibility;
use crate::vendor::ruby_string::is_blank;
use serde_json::Value;
use sqlx::PgPool;

pub fn visibility_icon(visibility: Visibility) -> Option<&'static str> {
    match visibility {
        Visibility::Public => Some("globe"),
        Visibility::Unlisted => Some("lock_open"),
        Visibility::Private => Some("lock"),
        Visibility::Direct => Some("alternate_email"),
        Visibility::Limited => None,
    }
}

pub fn status_classnames(is_quote: bool, quote_present: bool) -> Option<&'static str> {
    if is_quote {
        Some("status--is-quote")
    } else if quote_present {
        Some("status--has-quote")
    } else {
        None
    }
}

pub fn preview_card_aspect_ratio_classname(
    card_type: &str,
    image_present: bool,
    width: i64,
    height: i64,
) -> &'static str {
    let interactive = card_type == "video";
    let large_image = (image_present && width > height) || interactive;

    if large_image && interactive {
        "status-card__image--video"
    } else if large_image {
        "status-card__image--large"
    } else {
        "status-card__image--normal"
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MediaCategory {
    Image,
    Video,
    Audio,
}

pub fn media_category(media_type: &str) -> MediaCategory {
    match media_type {
        "video" => MediaCategory::Video,
        "audio" => MediaCategory::Audio,
        _ => MediaCategory::Image,
    }
}

pub fn media_counts(media_types: &[&str]) -> Option<Vec<(MediaCategory, u32)>> {
    let mut image = 0u32;
    let mut video = 0u32;
    let mut audio = 0u32;

    for media_type in media_types {
        match media_category(media_type) {
            MediaCategory::Image => image += 1,
            MediaCategory::Video => video += 1,
            MediaCategory::Audio => audio += 1,
        }
    }

    let nonzero: Vec<(MediaCategory, u32)> = [
        (MediaCategory::Image, image),
        (MediaCategory::Video, video),
        (MediaCategory::Audio, audio),
    ]
    .into_iter()
    .filter(|(_, count)| *count != 0)
    .collect();

    if nonzero.is_empty() {
        None
    } else {
        Some(nonzero)
    }
}

fn translations(
    locale: &str,
) -> &'static crate::app::helpers::statuses_i18n_data::StatusTranslations {
    crate::app::helpers::statuses_i18n_data::STATUS_TRANSLATIONS
        .iter()
        .find(|row| row.0 == locale)
        .or_else(|| {
            locale.split_once(['-', '_']).and_then(|(base, _)| {
                crate::app::helpers::statuses_i18n_data::STATUS_TRANSLATIONS
                    .iter()
                    .find(|row| row.0 == base)
            })
        })
        .or_else(|| {
            crate::app::helpers::statuses_i18n_data::STATUS_TRANSLATIONS
                .iter()
                .find(|row| row.0 == "en")
        })
        .expect("generated translations include en")
}

fn localized_bucket(locale: &str, category: MediaCategory, count: u32) -> &'static str {
    let row = translations(locale);
    let offset = match category {
        MediaCategory::Image => 4,
        MediaCategory::Video => 8,
        MediaCategory::Audio => 12,
    };
    let index = offset + count.clamp(1, 4) as usize - 1;
    match index {
        4 => row.4,
        5 => row.5,
        6 => row.6,
        7 => row.7,
        8 => row.8,
        9 => row.9,
        10 => row.10,
        11 => row.11,
        12 => row.12,
        13 => row.13,
        14 => row.14,
        15 => row.15,
        _ => unreachable!(),
    }
}

pub fn media_summary(locale: &str, media_types: &[&str]) -> Option<String> {
    let attached = media_counts(media_types)?
        .into_iter()
        .map(|(category, count)| localized_bucket(locale, category, count))
        .collect::<Vec<_>>()
        .join(" · ");
    Some(translations(locale).2.replace("__ATTACHED__", &attached))
}

pub fn status_text_summary(locale: &str, spoiler_text: &str) -> Option<String> {
    has_text_summary(spoiler_text)
        .then(|| translations(locale).3.replace("__WARNING__", spoiler_text))
}

pub fn localized_nothing_here(locale: &str, extra_classes: Option<&str>) -> String {
    nothing_here(extra_classes, translations(locale).1)
}

pub async fn status_description_from_db(
    pool: &PgPool,
    status_id: i64,
    locale: &str,
) -> AppResult<String> {
    let (text, spoiler): (String, String) =
        sqlx::query_as("SELECT text, spoiler_text FROM statuses WHERE id=$1")
            .bind(status_id)
            .fetch_one(pool)
            .await?;
    let media_values: Vec<i32> =
        sqlx::query_scalar("SELECT type FROM media_attachments WHERE status_id=$1 ORDER BY id")
            .bind(status_id)
            .fetch_all(pool)
            .await?;
    let media_names: Vec<&str> = media_values
        .iter()
        .map(|kind| match kind {
            2 => "video",
            4 => "audio",
            0 => "image",
            1 => "gifv",
            _ => "unknown",
        })
        .collect();
    let poll: Option<Value> =
        sqlx::query_scalar("SELECT options FROM polls WHERE status_id=$1 LIMIT 1")
            .bind(status_id)
            .fetch_optional(pool)
            .await?;
    let options = poll.as_ref().and_then(Value::as_array).map(|values| {
        values
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect::<Vec<_>>()
    });
    let media = media_summary(locale, &media_names);
    let warning = status_text_summary(locale, &spoiler);
    let poll = poll_summary(options.as_deref());
    Ok(status_description(
        media.as_deref(),
        warning.as_deref(),
        is_blank(&spoiler),
        &text,
        poll.as_deref(),
    ))
}

pub fn nothing_here(extra_classes: Option<&str>, body: &str) -> String {
    let mut classes = vec!["nothing-here"];
    if let Some(extra) = extra_classes {
        if !is_blank(extra) {
            classes.push(extra);
        }
    }
    let escaped = body
        .replace('&', "&amp;")
        .replace('\'', "&#39;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    format!("<div class=\"{}\">{escaped}</div>", classes.join(" "))
}

pub fn prefers_autoplay(autoplay_param: Option<&str>, setting_auto_play_gif: Option<bool>) -> bool {
    crate::vendor::active_model::truthy(autoplay_param) || setting_auto_play_gif.unwrap_or(false)
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Autoplay {
    pub setting: bool,
    pub preferred: bool,
}

pub async fn viewer_autoplay(
    pool: &sqlx::PgPool,
    user_id: Option<i64>,
    locale: &str,
    autoplay_param: Option<&str>,
) -> crate::error::AppResult<Autoplay> {
    let setting = match user_id {
        Some(user_id) => Some(
            crate::models::concerns::user::has_settings::HasSettings::load(pool, user_id, locale)
                .await
                .map_err(|error| crate::error::AppError::Internal(error.to_string()))?
                .setting_auto_play_gif(),
        ),
        None => None,
    };
    Ok(Autoplay {
        setting: setting.unwrap_or(false),
        preferred: prefers_autoplay(autoplay_param, setting),
    })
}

pub fn poll_summary(options: Option<&[String]>) -> Option<String> {
    options.map(|opts| {
        opts.iter()
            .map(|option| format!("[ ] {option}"))
            .collect::<Vec<_>>()
            .join("\n")
    })
}

pub fn has_text_summary(spoiler_text: &str) -> bool {
    !is_blank(spoiler_text)
}

pub fn status_description(
    media_summary: Option<&str>,
    text_summary: Option<&str>,
    spoiler_blank: bool,
    text: &str,
    poll_summary: Option<&str>,
) -> String {
    let first = [media_summary, text_summary]
        .into_iter()
        .flatten()
        .filter(|fragment| !is_blank(fragment))
        .collect::<Vec<_>>()
        .join(" · ");

    let mut components: Vec<String> = vec![first];

    if spoiler_blank {
        components.push(text.to_string());
        if let Some(poll) = poll_summary {
            components.push(poll.to_string());
        }
    }

    components
        .into_iter()
        .filter(|component| !is_blank(component))
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// The object `#render_seo_schema` describes; anything else raises `ArgumentError`.
pub enum SeoObject<'a> {
    Status(&'a SocialMediaPosting),
    Account(&'a ProfilePage),
}

pub fn render_seo_schema(object: SeoObject<'_>) -> AppResult<String> {
    let hash = match object {
        SeoObject::Status(status) => social_media_posting_serializer::serializable_hash(status)?,
        SeoObject::Account(page) => profile_page_serializer::serializable_hash(page),
    };
    // `adapter: SEO::Adapter` camelizes the keys.
    let json = serde_json::to_string(&crate::app::lib::seo_case_transform::camel_lower(&hash))
        .expect("the SEO document contains only serializable JSON values");
    let escaped = crate::vendor::active_support_json::escape_generated(&json);
    Ok(format!(
        "<script type=\"application/ld+json\">{escaped}</script>"
    ))
}
