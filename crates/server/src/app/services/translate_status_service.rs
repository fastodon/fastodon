use crate::vendor::ruby_string::is_blank;
use indexmap::IndexMap;
use redis::aio::ConnectionManager;
use sha2::{Digest, Sha256};

use crate::app::lib::request::Environment;
use crate::app::lib::text_formatter::SafeHtml;
use crate::app::lib::translation_service::{Service, Translation as TranslationRecord};
use crate::error::{AppError, AppResult};
use crate::models::media_attachment::MediaAttachmentRow;
use crate::models::poll::LoadedOption;
use crate::models::status::StatusRow;
use crate::models::translation::{MediaAttachment, Option as TranslationOption, Translation};

pub const CACHE_TTL: i64 = 24 * 60 * 60;

pub const LANGUAGES_CACHE_TTL: i64 = 7 * 24 * 60 * 60;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum SourceKey {
    Content,
    SpoilerText,
    PollOption(String),
    MediaAttachment(i64),
}

impl SourceKey {
    fn cache_name(&self) -> String {
        match self {
            Self::Content => "content".to_owned(),
            Self::SpoilerText => "spoiler_text".to_owned(),
            Self::PollOption(id) => format!("Poll::Option-{id}"),
            Self::MediaAttachment(id) => format!("MediaAttachment-{id}"),
        }
    }
}

pub struct Inputs<'a> {
    pub content_html: Option<String>,
    pub spoiler_text: &'a str,
    pub poll_options: &'a [LoadedOption],
    pub media_attachments: &'a [MediaAttachmentRow],
    pub custom_emojis: &'a [crate::app::lib::emoji_formatter::CustomEmoji],
}

pub async fn call(
    redis: &mut ConnectionManager,
    service: &Service,
    environment: &Environment,
    status: &StatusRow,
    target_language: &str,
    inputs: &Inputs<'_>,
) -> AppResult<Translation> {
    let languages = languages(redis, service, environment, AppError::from).await?;
    let available = languages.get(&status.language).cloned().unwrap_or_default();

    let target_language = if available.iter().any(|value| value == target_language) {
        target_language.to_owned()
    } else {
        target_language
            .split(['_', '-'])
            .next()
            .unwrap_or(target_language)
            .to_owned()
    };

    if !status.is_distributable() || !available.contains(&target_language) {
        return Err(AppError::NotPermitted);
    }

    let source_texts = source_texts(inputs);
    let cache_key = format!(
        "v2:translations/{}/{target_language}/{}",
        status.language.clone().unwrap_or_default(),
        content_hash(&source_texts)
    );

    let cached = crate::config::cache::read(redis, &cache_key).await?;
    if let Some(cached) = cached.and_then(|cached| decode_cached(&cached, status)) {
        return Ok(cached);
    }

    let texts: Vec<String> = source_texts.values().cloned().collect();
    let translations = {
        let service = service.clone();
        let environment = environment.clone();
        let source_language = status.language.clone();
        let target_language = target_language.clone();
        crate::app::lib::request::detached(move || {
            service.translate(
                &environment,
                &texts,
                source_language.as_deref(),
                &target_language,
            )
        })
        .await
    }
    .map_err(AppError::from)?;

    let built = build_status_translation(&source_texts, &translations, &target_language, status);
    crate::config::cache::write_with_expiry(
        redis,
        &cache_key,
        &encode_cached(&built),
        Some(CACHE_TTL),
    )
    .await?;

    Ok(built)
}

/// `translation_service/languages`: the source languages, `nil` for any, and their targets.
/// `service_error` answers the service's errors as the caller's controller does.
pub async fn languages(
    redis: &mut ConnectionManager,
    service: &Service,
    environment: &Environment,
    service_error: fn(crate::app::lib::translation_service::Error) -> AppError,
) -> AppResult<IndexMap<Option<String>, Vec<String>>> {
    let key = "translation_service/languages";
    if let Some(cached) = crate::config::cache::read(redis, key).await? {
        if let Ok(parsed) = serde_json::from_value::<IndexMap<String, Vec<String>>>(cached) {
            return Ok(decode_languages(parsed));
        }
    }

    let fetched = {
        let service = service.clone();
        let environment = environment.clone();
        crate::app::lib::request::detached(move || service.languages(&environment)).await
    }
    .map_err(service_error)?;

    let encoded: IndexMap<String, Vec<String>> = fetched
        .iter()
        .map(|(key, value)| {
            (
                key.clone().unwrap_or_else(|| "\u{0}nil".to_owned()),
                value.clone(),
            )
        })
        .collect();
    crate::config::cache::write_with_expiry(
        redis,
        key,
        &serde_json::to_value(&encoded)?,
        Some(LANGUAGES_CACHE_TTL),
    )
    .await?;

    Ok(fetched)
}

fn decode_languages(
    parsed: IndexMap<String, Vec<String>>,
) -> IndexMap<Option<String>, Vec<String>> {
    parsed
        .into_iter()
        .map(|(key, value)| {
            if key == "\u{0}nil" {
                (None, value)
            } else {
                (Some(key), value)
            }
        })
        .collect()
}

fn source_texts(inputs: &Inputs<'_>) -> IndexMap<SourceKey, String> {
    let mut texts = IndexMap::new();

    if let Some(content) = &inputs.content_html {
        if !content.as_str().is_empty() {
            texts.insert(
                SourceKey::Content,
                wrap_emoji_shortcodes(content.as_str(), inputs.custom_emojis),
            );
        }
    }

    if !is_blank(inputs.spoiler_text) {
        texts.insert(
            SourceKey::SpoilerText,
            wrap_emoji_shortcodes(
                &crate::vendor::action_view::escape_once_html(inputs.spoiler_text),
                inputs.custom_emojis,
            ),
        );
    }

    for option in inputs.poll_options {
        texts.insert(
            SourceKey::PollOption(option.id.clone()),
            wrap_emoji_shortcodes(
                &crate::vendor::action_view::escape_once_html(&option.title),
                inputs.custom_emojis,
            ),
        );
    }

    for attachment in inputs.media_attachments {
        texts.insert(
            SourceKey::MediaAttachment(attachment.id),
            crate::vendor::action_view::escape_once_html(
                attachment.description.as_deref().unwrap_or_default(),
            ),
        );
    }

    texts
}

fn content_hash(source_texts: &IndexMap<SourceKey, String>) -> String {
    let mut map = serde_json::Map::new();
    for (key, value) in source_texts {
        map.insert(key.cache_name(), serde_json::Value::String(value.clone()));
    }
    let json = serde_json::Value::Object(map).to_string();
    crate::vendor::base64::strict_encode64(&Sha256::digest(json.as_bytes()))
}

fn wrap_emoji_shortcodes(
    html: &str,
    custom_emojis: &[crate::app::lib::emoji_formatter::CustomEmoji],
) -> String {
    crate::app::lib::emoji_formatter::format(
        &SafeHtml::from(html.to_owned()),
        custom_emojis,
        &crate::app::lib::emoji_formatter::Options {
            raw_shortcode: true,
            ..crate::app::lib::emoji_formatter::Options::default()
        },
    )
    .into_string()
}

fn unwrap_emoji_shortcodes(html: &str) -> String {
    use std::sync::OnceLock;

    static WRAPPED: OnceLock<regex::Regex> = OnceLock::new();
    let wrapped = WRAPPED.get_or_init(|| {
        regex::Regex::new(r#"<span translate="no">(.*?)</span>"#)
            .expect("raw shortcode span pattern compiles")
    });
    wrapped.replace_all(html, "$1").into_owned()
}

fn build_status_translation(
    source_texts: &IndexMap<SourceKey, String>,
    translations: &[TranslationRecord],
    target_language: &str,
    status: &StatusRow,
) -> Translation {
    let mut translation = Translation {
        status: status.clone(),
        detected_source_language: translations
            .first()
            .and_then(|record| record.detected_source_language().map(str::to_owned)),
        language: Some(target_language.to_owned()),
        provider: translations
            .first()
            .and_then(|record| record.provider().map(str::to_owned)),
        content: String::new(),
        spoiler_text: String::new(),
        poll_options: Vec::new(),
        media_attachments: Vec::new(),
    };

    for (index, key) in source_texts.keys().enumerate() {
        let Some(record) = translations.get(index) else {
            continue;
        };
        let unwrapped = unwrap_emoji_shortcodes(record.text().unwrap_or_default());

        match key {
            SourceKey::Content => {
                translation.content = crate::vendor::sanitize::sanitize_fragment(&unwrapped);
            }
            SourceKey::SpoilerText => {
                translation.spoiler_text =
                    crate::vendor::html_entities::decode(&strip_tags(&unwrapped));
            }
            SourceKey::PollOption(_) => {
                translation.poll_options.push(TranslationOption {
                    title: crate::vendor::html_entities::decode(&strip_tags(&unwrapped)),
                });
            }
            SourceKey::MediaAttachment(id) => {
                translation.media_attachments.push(MediaAttachment {
                    id: *id,
                    description: Some(crate::vendor::html_entities::decode(
                        record.text().unwrap_or_default(),
                    )),
                });
            }
        }
    }

    translation
}

fn strip_tags(html: &str) -> String {
    let document = crate::vendor::html_parse::parse_fragment(html);
    document
        .tree
        .nodes()
        .filter_map(|node| node.value().as_text().map(|text| text.to_string()))
        .collect()
}

fn encode_cached(translation: &Translation) -> serde_json::Value {
    serde_json::json!({
        "detected_source_language": translation.detected_source_language,
        "language": translation.language,
        "provider": translation.provider,
        "content": translation.content,
        "spoiler_text": translation.spoiler_text,
        "poll_options": translation
            .poll_options
            .iter()
            .map(|option| serde_json::json!({ "title": option.title }))
            .collect::<Vec<_>>(),
        "media_attachments": translation
            .media_attachments
            .iter()
            .map(|attachment| serde_json::json!({
                "id": attachment.id,
                "description": attachment.description,
            }))
            .collect::<Vec<_>>(),
    })
}

fn decode_cached(value: &serde_json::Value, status: &StatusRow) -> Option<Translation> {
    Some(Translation {
        status: status.clone(),
        detected_source_language: value
            .get("detected_source_language")
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned),
        language: value
            .get("language")
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned),
        provider: value
            .get("provider")
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned),
        content: value
            .get("content")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        spoiler_text: value
            .get("spoiler_text")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        poll_options: value
            .get("poll_options")
            .and_then(serde_json::Value::as_array)
            .map(|options| {
                options
                    .iter()
                    .map(|option| TranslationOption {
                        title: option
                            .get("title")
                            .and_then(serde_json::Value::as_str)
                            .unwrap_or_default()
                            .to_owned(),
                    })
                    .collect()
            })
            .unwrap_or_default(),
        media_attachments: value
            .get("media_attachments")
            .and_then(serde_json::Value::as_array)
            .map(|attachments| {
                attachments
                    .iter()
                    .map(|attachment| MediaAttachment {
                        id: attachment
                            .get("id")
                            .and_then(serde_json::Value::as_i64)
                            .unwrap_or_default(),
                        description: attachment
                            .get("description")
                            .and_then(serde_json::Value::as_str)
                            .map(str::to_owned),
                    })
                    .collect()
            })
            .unwrap_or_default(),
    })
}
