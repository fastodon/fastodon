use serde_json::{Map, Value};
use sqlx::PgPool;

use crate::app::helpers::react_component_helper::react_component;
use crate::app::serializers::ap_serializer::{render_rest, Ctx};
use crate::app::serializers::rest_serializer;
use crate::error::AppResult;
use crate::models::media_attachment::MediaAttachmentRow;
use crate::models::status::{self, StatusRow};
use crate::support::paperclip::attachment::Options as PaperclipOptions;

#[derive(Debug, Clone, PartialEq)]
pub struct Attachment {
    pub original_url: String,
    pub small_url: String,
    pub thumbnail_url: Option<String>,
    pub description: Option<String>,
    pub blurhash: Option<String>,
    pub meta: Value,
    pub serialized: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MediaStatus {
    pub account_id: i64,
    pub sensitive: bool,
    pub account_sensitized: bool,
    pub language: Option<String>,
    pub account_avatar_static_url: String,
    pub attachments: Vec<Attachment>,
}

impl MediaStatus {
    pub async fn load(
        pool: &PgPool,
        status_id: i64,
        paperclip: &PaperclipOptions,
        serializer: &Ctx,
    ) -> AppResult<Self> {
        let status = StatusRow::find(pool, status_id).await?;
        let account = crate::models::account::find(pool, status.account_id).await?;
        let rows = MediaAttachmentRow::for_status(pool, status.id).await?;
        let all_ids = rows.iter().map(|row| row.id).collect::<Vec<_>>();
        let ordered_ids = status::ordered_media_attachments(
            &all_ids,
            status.ordered_media_attachment_ids.as_deref(),
        );
        let mut attachments = Vec::with_capacity(ordered_ids.len());
        for id in ordered_ids {
            let Some(row) = rows.iter().find(|row| row.id == id) else {
                continue;
            };
            let facts = row.facts(paperclip, false);
            let original_url = serializer.full_asset_url(&facts.file_url_original);
            let small_url = serializer.full_asset_url(&facts.file_url_small);
            let thumbnail_url = row
                .has_thumbnail()
                .then(|| serializer.full_asset_url(&facts.thumbnail_url_original));
            let serialized = render_rest(&rest_serializer::media_attachment(serializer, &facts));
            attachments.push(Attachment {
                original_url,
                small_url,
                thumbnail_url,
                description: row.description.clone(),
                blurhash: row.blurhash.clone(),
                meta: row
                    .file_meta
                    .clone()
                    .unwrap_or_else(|| Value::Object(Map::new())),
                serialized,
            });
        }
        Ok(Self {
            account_id: status.account_id,
            sensitive: status.sensitive,
            account_sensitized: account.sensitized_at.is_some(),
            language: status.language,
            account_avatar_static_url: serializer
                .full_asset_url(&account.avatar_static_url(paperclip)),
            attachments,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("status has no media attachment")]
pub struct MissingAttachment;

fn sensitive_viewer(status: &MediaStatus, current_account_id: Option<i64>) -> bool {
    if current_account_id == Some(status.account_id) {
        status.sensitive
    } else {
        status.account_sensitized || status.sensitive
    }
}

fn dig<'a>(value: &'a Value, first: &str, second: &str) -> Option<&'a Value> {
    value.as_object()?.get(first)?.as_object()?.get(second)
}

fn value_or_null(value: Option<&Value>) -> Value {
    value.cloned().unwrap_or(Value::Null)
}

fn interpolation(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(value)) => value.clone(),
        Some(value) => value.to_string(),
    }
}

fn merge(mut defaults: Map<String, Value>, extra: &Map<String, Value>) -> Value {
    for (key, value) in extra {
        defaults.insert(key.clone(), value.clone());
    }
    Value::Object(defaults)
}

pub fn render_video_component(
    status: &MediaStatus,
    current_account_id: Option<i64>,
    extra: &Map<String, Value>,
    attachment_list_html: &str,
) -> Result<String, MissingAttachment> {
    let video = status.attachments.first().ok_or(MissingAttachment)?;
    let mut params = Map::new();
    params.insert(
        "sensitive".to_owned(),
        Value::Bool(sensitive_viewer(status, current_account_id)),
    );
    params.insert("src".to_owned(), Value::String(video.original_url.clone()));
    params.insert(
        "preview".to_owned(),
        Value::String(
            video
                .thumbnail_url
                .clone()
                .unwrap_or_else(|| video.small_url.clone()),
        ),
    );
    params.insert(
        "alt".to_owned(),
        video.description.clone().map_or(Value::Null, Value::String),
    );
    params.insert(
        "lang".to_owned(),
        status.language.clone().map_or(Value::Null, Value::String),
    );
    params.insert(
        "blurhash".to_owned(),
        video.blurhash.clone().map_or(Value::Null, Value::String),
    );
    params.insert(
        "frameRate".to_owned(),
        value_or_null(dig(&video.meta, "original", "frame_rate")),
    );
    params.insert(
        "aspectRatio".to_owned(),
        Value::String(format!(
            "{} / {}",
            interpolation(dig(&video.meta, "original", "width")),
            interpolation(dig(&video.meta, "original", "height"))
        )),
    );
    params.insert(
        "media".to_owned(),
        Value::Array(vec![video.serialized.clone()]),
    );
    Ok(react_component(
        "video",
        &merge(params, extra),
        Some(attachment_list_html),
    ))
}

pub fn render_audio_component(
    status: &MediaStatus,
    extra: &Map<String, Value>,
    attachment_list_html: &str,
) -> Result<String, MissingAttachment> {
    let audio = status.attachments.first().ok_or(MissingAttachment)?;
    let mut params = Map::new();
    params.insert("src".to_owned(), Value::String(audio.original_url.clone()));
    params.insert(
        "poster".to_owned(),
        Value::String(
            audio
                .thumbnail_url
                .clone()
                .unwrap_or_else(|| status.account_avatar_static_url.clone()),
        ),
    );
    params.insert(
        "alt".to_owned(),
        audio.description.clone().map_or(Value::Null, Value::String),
    );
    params.insert(
        "lang".to_owned(),
        status.language.clone().map_or(Value::Null, Value::String),
    );
    params.insert(
        "blurhash".to_owned(),
        audio.blurhash.clone().map_or(Value::Null, Value::String),
    );
    params.insert(
        "backgroundColor".to_owned(),
        value_or_null(dig(&audio.meta, "colors", "background")),
    );
    params.insert(
        "foregroundColor".to_owned(),
        value_or_null(dig(&audio.meta, "colors", "foreground")),
    );
    params.insert(
        "accentColor".to_owned(),
        value_or_null(dig(&audio.meta, "colors", "accent")),
    );
    params.insert(
        "duration".to_owned(),
        value_or_null(dig(&audio.meta, "original", "duration")),
    );
    Ok(react_component(
        "audio",
        &merge(params, extra),
        Some(attachment_list_html),
    ))
}

pub fn render_media_gallery_component(
    status: &MediaStatus,
    current_account_id: Option<i64>,
    autoplay: bool,
    extra: &Map<String, Value>,
    attachment_list_html: &str,
) -> String {
    let mut params = Map::new();
    params.insert(
        "sensitive".to_owned(),
        Value::Bool(sensitive_viewer(status, current_account_id)),
    );
    params.insert("autoplay".to_owned(), Value::Bool(autoplay));
    params.insert(
        "media".to_owned(),
        Value::Array(
            status
                .attachments
                .iter()
                .map(|attachment| attachment.serialized.clone())
                .collect(),
        ),
    );
    react_component(
        "media_gallery",
        &merge(params, extra),
        Some(attachment_list_html),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn attachment() -> Attachment {
        Attachment {
            original_url: "https://cdn.example/video.mp4".to_owned(),
            small_url: "https://cdn.example/video-small.png".to_owned(),
            thumbnail_url: None,
            description: Some("A video".to_owned()),
            blurhash: Some("hash".to_owned()),
            meta: serde_json::json!({
                "original": { "width": 1920, "height": 1080, "frame_rate": "30/1", "duration": 4.5 },
                "colors": { "background": "#111", "foreground": "#eee", "accent": "#f00" }
            }),
            serialized: serde_json::json!({ "id": "7", "type": "video" }),
        }
    }

    fn status() -> MediaStatus {
        MediaStatus {
            account_id: 5,
            sensitive: false,
            account_sensitized: true,
            language: Some("en".to_owned()),
            account_avatar_static_url: "https://cdn.example/avatar.png".to_owned(),
            attachments: vec![attachment()],
        }
    }

    #[test]
    fn all_components_match_the_upstream_property_shapes() {
        let status = status();
        let mut extra = Map::new();
        extra.insert("lang".to_owned(), Value::String("fr".to_owned()));
        let video = render_video_component(&status, None, &extra, "<nav>files</nav>").unwrap();
        assert!(video.starts_with("<div data-component=\"Video\""));
        assert!(video.contains("&quot;sensitive&quot;:true"));
        assert!(video.contains("&quot;frameRate&quot;:&quot;30/1&quot;"));
        assert!(video.contains("&quot;aspectRatio&quot;:&quot;1920 / 1080&quot;"));
        assert!(video.contains("&quot;lang&quot;:&quot;fr&quot;"));
        assert!(video.ends_with("<nav>files</nav></div>"));

        let audio = render_audio_component(&status, &Map::new(), "list").unwrap();
        assert!(audio.starts_with("<div data-component=\"Audio\""));
        assert!(audio.contains("&quot;poster&quot;:&quot;https://cdn.example/avatar.png&quot;"));
        assert!(audio.contains("&quot;backgroundColor&quot;:&quot;#111&quot;"));
        assert!(audio.contains("&quot;duration&quot;:4.5"));

        let gallery = render_media_gallery_component(&status, Some(5), true, &Map::new(), "list");
        assert!(gallery.starts_with("<div data-component=\"MediaGallery\""));
        assert!(gallery.contains("&quot;sensitive&quot;:false"));
        assert!(gallery.contains("&quot;autoplay&quot;:true"));
        assert!(gallery.contains("&quot;media&quot;:[{&quot;id&quot;:&quot;7&quot;"));

        let empty = MediaStatus {
            attachments: Vec::new(),
            ..status
        };
        assert!(render_video_component(&empty, None, &Map::new(), "").is_err());
        assert!(render_audio_component(&empty, &Map::new(), "").is_err());
        assert!(
            render_media_gallery_component(&empty, None, false, &Map::new(), "")
                .contains("&quot;media&quot;:[]")
        );
    }
}
