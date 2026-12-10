//! `SEO::SocialMediaPostingSerializer`: a status as a schema.org `SocialMediaPosting`.

use serde_json::{json, Map, Value};

use super::interaction_counter;
use super::person_serializer::{self, Person};
use crate::error::AppResult;
use crate::models::media_attachment::file_meta_dig;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaKind {
    Image,
    Video,
    Gifv,
    Audio,
    Unknown,
}

impl MediaKind {
    /// The attachment's `type` enum value.
    pub fn from_type(media_type: Option<&str>) -> Self {
        match media_type {
            Some("image") => Self::Image,
            Some("video") => Self::Video,
            Some("gifv") => Self::Gifv,
            Some("audio") => Self::Audio,
            _ => Self::Unknown,
        }
    }

    /// `#video_or_gifv?`
    fn is_video_or_gifv(self) -> bool {
        matches!(self, Self::Video | Self::Gifv)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Media {
    pub kind: MediaKind,
    /// `attachment.created_at.iso8601`.
    pub upload_date: String,
    /// `full_asset_url(attachment.file.url(:original, false))`.
    pub content_url: String,
    /// `full_asset_url` of the thumbnail's original when there is a thumbnail, else of the
    /// file's small style.
    pub thumbnail_url: String,
    /// `player_medium_url(attachment)`.
    pub embed_url: String,
    pub description: Option<String>,
    /// `attachment.file.meta`: the `file_meta` column, null when unset.
    pub meta: Value,
}

/// `quote.quoted_status` of a status with a quote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuotedStatus {
    /// The quoted status is unset, or deleted.
    Missing,
    /// `ActivityPub::TagManager.instance.url_for(quote.quoted_status)`.
    Present { url: Option<String> },
}

#[derive(Debug, Clone, PartialEq)]
pub struct SocialMediaPosting {
    /// `ActivityPub::TagManager.instance.url_for(object)`.
    pub url: String,
    /// `object.created_at.iso8601`.
    pub date_published: String,
    /// `object.edited_at&.iso8601`.
    pub date_modified: Option<String>,
    /// `status_content_format(object)`.
    pub text: String,
    pub favourites_count: i64,
    pub reblogs_count: i64,
    pub replies_count: i64,
    /// `object.ordered_media_attachments`.
    pub media: Vec<Media>,
    /// `object.quote`: none without a quote (`with_quote?` is false).
    pub quote: Option<QuotedStatus>,
    /// `object.preview_card.url`, when `with_preview_card?`.
    pub preview_card_url: Option<String>,
    /// `object.reply?`
    pub reply: bool,
    /// `ActivityPub::TagManager.instance.url_for(object.thread)`: none when the parent is gone.
    pub thread_url: Option<String>,
    pub author: Person,
}

pub fn serializable_hash(status: &SocialMediaPosting) -> AppResult<Value> {
    let mut document = Map::new();
    document.insert("context".into(), json!("https://schema.org"));
    document.insert("type".into(), json!("SocialMediaPosting"));
    document.insert("url".into(), json!(status.url));
    document.insert("date_published".into(), json!(status.date_published));
    document.insert("date_modified".into(), json!(status.date_modified));
    document.insert("text".into(), json!(status.text));
    document.insert(
        "interaction_statistic".into(),
        json!([
            interaction_counter("https://schema.org/LikeAction", status.favourites_count),
            interaction_counter("https://schema.org/ShareAction", status.reblogs_count),
            interaction_counter("https://schema.org/ReplyAction", status.replies_count),
        ]),
    );

    let has = |accepts: fn(MediaKind) -> bool| status.media.iter().any(|media| accepts(media.kind));
    if has(|kind| kind == MediaKind::Image) {
        let images = status
            .media
            .iter()
            .filter(|media| media.kind == MediaKind::Image)
            .map(image_object)
            .collect::<AppResult<Vec<_>>>()?;
        document.insert("image".into(), Value::Array(images));
    }
    if has(MediaKind::is_video_or_gifv) {
        document.insert(
            "video".into(),
            player_objects(status, "VideoObject", MediaKind::is_video_or_gifv),
        );
    }
    if has(|kind| kind == MediaKind::Audio) {
        document.insert(
            "audio".into(),
            player_objects(status, "AudioObject", |kind| kind == MediaKind::Audio),
        );
    }
    // `if: -> { object.with_preview_card? || object.with_quote? }`
    if status.quote.is_some() || status.preview_card_url.is_some() {
        document.insert("shared_content".into(), shared_content(status));
    }
    if status.reply {
        document.insert(
            "parent_item".into(),
            json!({ "type": "SocialMediaPosting", "url": status.thread_url }),
        );
    }
    // `has_one :author` follows the attributes.
    document.insert(
        "author".into(),
        person_serializer::serializable_hash(&status.author),
    );
    Ok(Value::Object(document))
}

fn image_object(media: &Media) -> AppResult<Value> {
    Ok(json!({
        "type": "ImageObject",
        "content_url": media.content_url,
        "thumbnail_url": media.thumbnail_url,
        "description": media.description,
        "width": file_meta_dig(&media.meta, "original", "width")?,
        "height": file_meta_dig(&media.meta, "original", "height")?,
    }))
}

fn player_objects(
    status: &SocialMediaPosting,
    object_type: &str,
    accepts: fn(MediaKind) -> bool,
) -> Value {
    status
        .media
        .iter()
        .filter(|media| accepts(media.kind))
        .map(|media| {
            json!({
                "type": object_type,
                "upload_date": media.upload_date,
                "content_url": media.content_url,
                "thumbnail_url": media.thumbnail_url,
                "embed_url": media.embed_url,
                "name": media.description,
            })
        })
        .collect()
}

/// `#shared_content`: the quoted status when it is present, else the preview card; nil when
/// the quote's status is gone and there is no card.
fn shared_content(status: &SocialMediaPosting) -> Value {
    match (&status.quote, &status.preview_card_url) {
        (Some(QuotedStatus::Present { url }), _) => {
            json!({ "type": "SocialMediaPosting", "url": url })
        }
        (_, Some(url)) => json!({ "type": "WebPage", "url": url }),
        _ => Value::Null,
    }
}
