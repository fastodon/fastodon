use crate::vendor::ruby_string::is_blank;
use chrono::NaiveDateTime;
use indexmap::IndexMap;
use serde_json::Value;
use sqlx::PgPool;

use crate::error::{AppError, AppResult};
use crate::support::paperclip::attachment::{Attachment, Id, Options, Style, UrlOverrides};
use crate::support::paperclip::transcoder::{ConvertOptions, Passthrough};
use crate::support::paperclip::write::Processor;

pub const TYPES: [&str; 5] = ["image", "gifv", "video", "unknown", "audio"];

// NOTE: HEIC/HEIF/AVIF are temporarily disabled upstream for security reasons.
pub const IMAGE_FILE_EXTENSIONS: [&str; 5] = [".jpg", ".jpeg", ".png", ".gif", ".webp"];
pub const VIDEO_FILE_EXTENSIONS: [&str; 4] = [".webm", ".mp4", ".m4v", ".mov"];
pub const AUDIO_FILE_EXTENSIONS: [&str; 10] = [
    ".ogg", ".oga", ".mp3", ".wav", ".flac", ".opus", ".aac", ".m4a", ".3gp", ".wma",
];

pub const PROCESSING_COMPLETE: i32 = 2;

// NOTE: HEIC/HEIF/AVIF are temporarily disabled upstream for security reasons.
pub const IMAGE_MIME_TYPES: [&str; 4] = ["image/jpeg", "image/png", "image/gif", "image/webp"];
pub const IMAGE_CONVERTIBLE_MIME_TYPES: [&str; 0] = [];
pub const VIDEO_MIME_TYPES: [&str; 4] = ["video/webm", "video/mp4", "video/quicktime", "video/ogg"];
pub const VIDEO_CONVERTIBLE_MIME_TYPES: [&str; 2] = ["video/webm", "video/quicktime"];
pub const AUDIO_MIME_TYPES: [&str; 17] = [
    "audio/wave",
    "audio/wav",
    "audio/x-wav",
    "audio/x-pn-wave",
    "audio/vnd.wave",
    "audio/ogg",
    "audio/vorbis",
    "audio/mpeg",
    "audio/mp3",
    "audio/webm",
    "audio/flac",
    "audio/aac",
    "audio/m4a",
    "audio/x-m4a",
    "audio/mp4",
    "audio/3gpp",
    "video/x-ms-asf",
];

pub fn supported_file_extensions() -> Vec<&'static str> {
    IMAGE_FILE_EXTENSIONS
        .into_iter()
        .chain(VIDEO_FILE_EXTENSIONS)
        .chain(AUDIO_FILE_EXTENSIONS)
        .collect()
}

pub fn supported_mime_types() -> Vec<&'static str> {
    IMAGE_MIME_TYPES
        .into_iter()
        .chain(VIDEO_MIME_TYPES)
        .chain(AUDIO_MIME_TYPES)
        .collect()
}

fn image_styles() -> IndexMap<String, Style> {
    let mut styles = IndexMap::new();
    styles.insert(
        "original".to_owned(),
        Style {
            pixels: Some(8_294_400),
            ..Style::default()
        },
    );
    styles.insert(
        "small".to_owned(),
        Style {
            pixels: Some(230_400),
            blurhash: true,
            ..Style::default()
        },
    );
    styles
}

fn image_converted_styles() -> IndexMap<String, Style> {
    let mut styles = image_styles();
    for style in styles.values_mut() {
        style.format = Some("jpeg".to_owned());
    }
    styles.get_mut("original").unwrap().content_type = Some("image/jpeg".to_owned());
    styles
}

pub const SMALL_VIDEO_FILTER: &str =
    r"scale='min(640\, iw):min(640\, ih)':force_original_aspect_ratio=decrease";

fn video_format_style() -> Style {
    Style {
        format: Some("mp4".to_owned()),
        content_type: Some("video/mp4".to_owned()),
        vfr_frame_rate_threshold: Some(MAX_VIDEO_FRAME_RATE as i64),
        convert_options: ConvertOptions::output(&[
            ("loglevel", "fatal"),
            ("preset", "veryfast"),
            ("movflags", "faststart"),
            ("pix_fmt", "yuv420p"),
            ("vf", "crop=floor(iw/2)*2:floor(ih/2)*2"),
            ("c:v", "h264"),
            ("c:a", "aac"),
            ("b:a", "192k"),
            ("map_metadata", "-1"),
            ("frames:v", "36000"),
        ]),
        ..Style::default()
    }
}

fn video_passthrough_options() -> Passthrough {
    Passthrough {
        video_codecs: vec![Some("h264".to_owned())],
        audio_codecs: vec![Some("aac".to_owned()), None],
        colorspaces: vec![Some("yuv420p".to_owned()), Some("yuvj420p".to_owned())],
        format: Some("mp4".to_owned()),
        time: None,
        convert_options: ConvertOptions::output(&[
            ("loglevel", "fatal"),
            ("map_metadata", "-1"),
            ("movflags", "faststart"),
            ("c:v", "copy"),
            ("c:a", "copy"),
        ]),
    }
}

fn small_video_style() -> Style {
    Style {
        format: Some("png".to_owned()),
        time: Some(0),
        blurhash: true,
        convert_options: ConvertOptions::output(&[
            ("loglevel", "fatal"),
            ("vf", SMALL_VIDEO_FILTER),
        ]),
        ..Style::default()
    }
}

fn video_styles() -> IndexMap<String, Style> {
    let mut styles = IndexMap::new();
    styles.insert("small".to_owned(), small_video_style());
    styles.insert(
        "original".to_owned(),
        Style {
            passthrough: Some(video_passthrough_options()),
            ..video_format_style()
        },
    );
    styles
}

fn video_converted_styles() -> IndexMap<String, Style> {
    let mut styles = IndexMap::new();
    styles.insert("small".to_owned(), small_video_style());
    styles.insert("original".to_owned(), video_format_style());
    styles
}

fn audio_styles() -> IndexMap<String, Style> {
    let mut styles = IndexMap::new();
    styles.insert(
        "original".to_owned(),
        Style {
            format: Some("mp3".to_owned()),
            content_type: Some("audio/mpeg".to_owned()),
            convert_options: ConvertOptions::output(&[("loglevel", "fatal"), ("q:a", "2")]),
            ..Style::default()
        },
    );
    styles
}

pub fn file_processors(content_type: Option<&str>) -> Vec<Processor> {
    let content_type = content_type.unwrap_or("");
    if content_type == "image/gif" {
        vec![Processor::GifTranscoder, Processor::BlurhashTranscoder]
    } else if VIDEO_MIME_TYPES.contains(&content_type) {
        vec![
            Processor::Transcoder,
            Processor::BlurhashTranscoder,
            Processor::TypeCorrector,
        ]
    } else if AUDIO_MIME_TYPES.contains(&content_type) {
        vec![
            Processor::ImageExtractor,
            Processor::Transcoder,
            Processor::TypeCorrector,
        ]
    } else {
        vec![
            Processor::LazyThumbnail,
            Processor::BlurhashTranscoder,
            Processor::TypeCorrector,
        ]
    }
}

#[derive(Debug, Clone, Default)]
pub struct NewLocalMediaAttachment<'a> {
    pub id: Option<i64>,
    pub account_id: i64,
    pub file: Option<(&'a std::path::Path, &'a str)>,
    pub thumbnail: Option<(&'a std::path::Path, &'a str)>,
    pub description: Option<String>,
    pub focus: Option<String>,
    pub delay_processing: bool,
}

#[derive(Debug, Clone, Default)]
pub struct LocalMediaChanges<'a> {
    pub description: Option<String>,
    pub focus: Option<String>,
    pub thumbnail: Option<(&'a std::path::Path, &'a str)>,
}

pub fn parse_focus(point: &str) -> Option<(f64, f64)> {
    if is_blank(point) {
        return None;
    }
    let mut parts = point.split(',');
    let x = crate::vendor::ruby_coerce::to_f(parts.next().unwrap_or_default());
    let y = crate::vendor::ruby_coerce::to_f(parts.next().unwrap_or_default());
    Some((x, y))
}

fn focus_map(point: Option<&str>) -> serde_json::Map<String, Value> {
    let mut map = serde_json::Map::new();
    if let Some((x, y)) = point.and_then(parse_focus) {
        map.insert("focus".to_owned(), serde_json::json!({ "x": x, "y": y }));
    }
    map
}

fn focus_meta(point: Option<&str>) -> Value {
    Value::Object(focus_map(point))
}

pub const FILE_TYPE_ERROR: &str = "File type of uploaded media could not be verified";

pub fn write_error(error: crate::support::paperclip::write::Error) -> AppError {
    match error {
        crate::support::paperclip::write::Error::Geometry(_) => {
            AppError::RawValidation(FILE_TYPE_ERROR.to_owned())
        }
        other => AppError::Internal(format!("{other:?}")),
    }
}

fn attachment_error(error: crate::models::concerns::attachmentable::Error) -> AppError {
    use crate::models::concerns::attachmentable::Error;
    match error {
        Error::Dimensions(message) => AppError::RawValidation(message),
        Error::SpoofedMediaType => crate::app::lib::validation_error_formatter::error(
            MODEL_NAME,
            "file",
            "spoofed_media_type",
        ),
        Error::NoFileName => {
            crate::app::lib::validation_error_formatter::error(MODEL_NAME, "file", "blank")
        }
    }
}

pub async fn check_video_dimensions(
    path: &std::path::Path,
    ffprobe_binary: &std::path::Path,
) -> AppResult<()> {
    let metadata = crate::app::lib::video_metadata_extractor::extract(path, ffprobe_binary)
        .await
        .unwrap_or_default();
    if !metadata.valid() {
        return Ok(());
    }

    let width = metadata
        .width
        .as_ref()
        .and_then(|value| value.as_u64())
        .unwrap_or(0);
    let height = metadata
        .height
        .as_ref()
        .and_then(|value| value.as_u64())
        .unwrap_or(0);

    if metadata.width.is_none() || metadata.frame_rate.is_none() {
        return Err(AppError::RawValidation(
            "Video has no video stream".to_owned(),
        ));
    }
    if width.saturating_mul(height) > MAX_VIDEO_MATRIX_LIMIT {
        return Err(AppError::RawValidation(format!(
            "{width}x{height} videos are not supported"
        )));
    }
    if let Some(rate) = metadata.frame_rate {
        if rate.floor() > i64::from(MAX_VIDEO_FRAME_RATE) {
            return Err(AppError::RawValidation(format!(
                "{}fps videos are not supported",
                rate.floor()
            )));
        }
    }
    Ok(())
}

pub fn colors_meta(colors: &crate::support::paperclip::color_extractor::Colors) -> Value {
    serde_json::json!({
        "background": colors.background,
        "foreground": colors.foreground,
        "accent": colors.accent,
    })
}

#[derive(Debug, Clone, PartialEq)]
pub struct Reprocessed {
    pub meta: Value,
    pub file_name: Option<String>,
    pub content_type: Option<String>,
    pub kind: i32,
    pub file_size: Option<i32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Binaries {
    pub ffmpeg: std::path::PathBuf,
    pub ffprobe: std::path::PathBuf,
    pub vips: std::path::PathBuf,
}

impl Binaries {
    pub fn resolve(env: &crate::config::Env) -> Self {
        let ffmpeg = crate::config::ffmpeg::FfmpegConfig::resolve(env);
        Self {
            ffmpeg: ffmpeg.ffmpeg_binary.into(),
            ffprobe: ffmpeg.ffprobe_binary.into(),
            vips: crate::config::env::get(env, "VIPS_BINARY")
                .unwrap_or("vips")
                .into(),
        }
    }

    pub fn from_process() -> Self {
        Self::resolve(crate::config::env::process())
    }

    pub fn write(&self) -> crate::support::paperclip::write::Binaries<'_> {
        crate::support::paperclip::write::Binaries {
            ffmpeg: &self.ffmpeg,
            ffprobe: &self.ffprobe,
            vips: &self.vips,
        }
    }

    pub fn plan<'a>(
        &'a self,
        processors: &'a [Processor],
        only_styles: Option<Vec<String>>,
        skip_original: bool,
    ) -> crate::support::paperclip::write::MediaProcessing<'a> {
        crate::support::paperclip::write::MediaProcessing {
            processors,
            binaries: self.write(),
            video_limit: VIDEO_LIMIT,
            only_styles,
            skip_original,
            processors_for: None,
        }
    }
}

pub fn thumbnail_processors() -> Vec<Processor> {
    vec![
        Processor::LazyThumbnail,
        Processor::BlurhashTranscoder,
        Processor::ColorExtractor,
    ]
}

fn thumbnail_styles() -> IndexMap<String, Style> {
    let mut styles = IndexMap::new();
    styles.insert(
        "original".to_owned(),
        Style {
            pixels: Some(230_400),
            blurhash: true,
            ..Style::default()
        },
    );
    styles
}

pub fn file_styles(content_type: Option<&str>) -> IndexMap<String, Style> {
    let content_type = content_type.unwrap_or("");
    if content_type == "image/gif" || VIDEO_CONVERTIBLE_MIME_TYPES.contains(&content_type) {
        video_converted_styles()
    } else if IMAGE_CONVERTIBLE_MIME_TYPES.contains(&content_type) {
        image_converted_styles()
    } else if IMAGE_MIME_TYPES.contains(&content_type) {
        image_styles()
    } else if VIDEO_MIME_TYPES.contains(&content_type) {
        video_styles()
    } else {
        audio_styles()
    }
}

/// `file.meta.dig(style, key)`, `file.meta` being the `file_meta` column: `dig` raises on a
/// meta that is not a Hash (`nil` included) and on a style entry that is neither a Hash nor nil.
pub fn file_meta_dig(meta: &Value, style: &str, key: &str) -> AppResult<Value> {
    let Value::Object(meta) = meta else {
        return Err(AppError::Internal(format!(
            "file_meta {meta} cannot dig {style:?}"
        )));
    };
    match meta.get(style) {
        None | Some(Value::Null) => Ok(Value::Null),
        Some(Value::Object(entry)) => Ok(entry.get(key).cloned().unwrap_or(Value::Null)),
        Some(entry) => Err(AppError::Internal(format!(
            "file_meta {style:?} entry {entry} does not have #dig method"
        ))),
    }
}

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct MediaAttachmentRow {
    pub id: i64,
    pub account_id: Option<i64>,
    pub blurhash: Option<String>,
    pub created_at: NaiveDateTime,
    pub description: Option<String>,
    pub file_content_type: Option<String>,
    pub file_file_name: Option<String>,
    pub file_file_size: Option<i32>,
    pub file_meta: Option<Value>,
    pub file_storage_schema_version: Option<i32>,
    pub file_updated_at: Option<NaiveDateTime>,
    pub processing: Option<i32>,
    pub remote_url: String,
    pub scheduled_status_id: Option<i64>,
    pub shortcode: Option<String>,
    pub status_id: Option<i64>,
    pub thumbnail_content_type: Option<String>,
    pub thumbnail_file_name: Option<String>,
    pub thumbnail_file_size: Option<i32>,
    pub thumbnail_remote_url: Option<String>,
    pub thumbnail_storage_schema_version: Option<i32>,
    pub thumbnail_updated_at: Option<NaiveDateTime>,
    #[sqlx(rename = "type")]
    pub kind: i32,
    pub updated_at: NaiveDateTime,
}

pub const COLUMNS: &str = "id, account_id, blurhash, created_at, description, \
     file_content_type, file_file_name, file_file_size, file_meta, \
     file_storage_schema_version, file_updated_at, processing, remote_url, \
     scheduled_status_id, shortcode, status_id, thumbnail_content_type, \
     thumbnail_file_name, thumbnail_file_size, thumbnail_remote_url, \
     thumbnail_storage_schema_version, thumbnail_updated_at, type, updated_at";

impl MediaAttachmentRow {
    pub fn paths_to_cache_bust(&self, options: &Options) -> Vec<String> {
        let mut paths = Vec::new();
        for name in ["file", "thumbnail"] {
            let attachment = self.attachment(name);
            if attachment.original_filename.as_deref().is_none_or(is_blank) {
                continue;
            }
            let mut styles = vec!["original".to_owned()];
            for style in attachment.styles.keys() {
                if style != "original" {
                    styles.push(style.clone());
                }
            }
            for style in styles {
                paths.push(self.url(options, name, &style));
            }
        }
        paths
    }

    pub async fn destroy(
        &self,
        pool: &PgPool,
        redis: &mut redis::aio::ConnectionManager,
        storage: &crate::models::concerns::attachmentable::Storage<'_>,
    ) -> AppResult<()> {
        let paths = if crate::config::cache_buster::CacheBusterConfig::enabled_from_process() {
            self.paths_to_cache_bust(storage.options)
        } else {
            Vec::new()
        };

        let deleted = sqlx::query("DELETE FROM media_attachments WHERE id = $1")
            .bind(self.id)
            .execute(pool)
            .await?;
        if deleted.rows_affected() == 0 {
            return Ok(());
        }
        let _ = crate::support::paperclip::write::destroy(
            &self.file_attachment(),
            storage.options,
            storage.store,
        )
        .await;
        let _ = crate::support::paperclip::write::destroy(
            &self.thumbnail_attachment(),
            storage.options,
            storage.store,
        )
        .await;

        for path in paths {
            crate::app::workers::perform_async(
                redis,
                crate::app::workers::cache_buster(),
                vec![serde_json::json!(path)],
            )
            .await?;
        }
        Ok(())
    }

    pub async fn find_by_id(pool: &PgPool, id: i64) -> AppResult<Option<Self>> {
        crate::models::application_record::find_by_id(pool, "media_attachments", COLUMNS, id).await
    }

    /// `Status#ordered_media_attachments`: the status's attachments in its order, at most 4.
    pub async fn ordered_for_status(
        pool: &PgPool,
        status: &crate::models::status::StatusRow,
    ) -> AppResult<Vec<Self>> {
        let rows = Self::for_status(pool, status.id).await?;
        Ok(
            ordered(&rows, status.ordered_media_attachment_ids.as_deref())
                .into_iter()
                .cloned()
                .collect(),
        )
    }

    pub async fn for_status(pool: &PgPool, status_id: i64) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM media_attachments WHERE status_id = $1 ORDER BY id ASC"
        )))
        .bind(status_id)
        .fetch_all(pool)
        .await?)
    }

    pub async fn for_scheduled_status(
        pool: &PgPool,
        scheduled_status_id: i64,
    ) -> AppResult<Vec<Self>> {
        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM media_attachments WHERE scheduled_status_id = $1 ORDER BY id ASC"
        )))
        .bind(scheduled_status_id)
        .fetch_all(pool)
        .await?)
    }

    pub fn kind_name(&self) -> Option<&'static str> {
        TYPES.get(self.kind as usize).copied()
    }

    pub fn is_local(&self) -> bool {
        is_blank(&self.remote_url)
    }

    pub fn is_not_processed(&self) -> bool {
        self.processing
            .is_some_and(|processing| processing != PROCESSING_COMPLETE)
    }

    /// `after_commit :enqueue_processing, on: :create`: a larger format uploaded with delayed
    /// processing (`/api/v2/media`) is stored queued, and PostProcessMediaWorker makes its styles.
    /// `create_local` stores exactly those uploads as queued, so a new row that is not processed
    /// is one Rails would enqueue.
    pub async fn enqueue_processing(
        &self,
        redis: &mut redis::aio::ConnectionManager,
    ) -> AppResult<Option<String>> {
        if !self.is_not_processed() {
            return Ok(None);
        }
        Ok(crate::app::workers::perform_async(
            redis,
            crate::app::workers::post_process_media(),
            vec![Value::from(self.id)],
        )
        .await?)
    }

    pub fn needs_redownload(&self) -> bool {
        self.file_file_name.is_none() && !self.is_local()
    }

    pub fn to_param(&self) -> String {
        match &self.shortcode {
            Some(shortcode) if !is_blank(shortcode) => shortcode.clone(),
            _ => self.id.to_string(),
        }
    }

    pub fn has_thumbnail(&self) -> bool {
        self.thumbnail_file_name.is_some()
    }

    fn attachment(&self, name: &str) -> Attachment {
        let (file_name, content_type, updated_at, schema, styles) = if name == "thumbnail" {
            (
                self.thumbnail_file_name.clone(),
                self.thumbnail_content_type.clone(),
                self.thumbnail_updated_at,
                self.thumbnail_storage_schema_version,
                thumbnail_styles(),
            )
        } else {
            (
                self.file_file_name.clone(),
                self.file_content_type.clone(),
                self.file_updated_at,
                self.file_storage_schema_version,
                file_styles(self.file_content_type.as_deref()),
            )
        };
        Attachment {
            class_name: "MediaAttachment".to_owned(),
            name: name.to_owned(),
            id: Id::Integer(self.id),
            to_param: Some(self.to_param()),
            local: Some(self.is_local()),
            storage_schema_version: schema.unwrap_or(0),
            original_filename: file_name,
            content_type,
            updated_at: updated_at.map(|stamp| stamp.and_utc().timestamp()),
            fingerprint: None,
            styles,
            default_style: "original".to_owned(),
        }
    }

    pub fn file_attachment(&self) -> Attachment {
        self.attachment("file")
    }

    pub fn thumbnail_attachment(&self) -> Attachment {
        self.attachment("thumbnail")
    }

    fn url(&self, options: &Options, name: &str, style: &str) -> String {
        let attachment = self.attachment(name);
        attachment
            .url(options, Some(style), UrlOverrides::NONE)
            .or_else(|_| attachment.default_url(options, Some(style)))
            .unwrap_or_default()
    }

    /// `MediaAttachment#discarded?`: its status was deleted, or no longer exists.
    pub async fn is_discarded(&self, pool: &PgPool) -> AppResult<bool> {
        let Some(status_id) = self.status_id else {
            return Ok(false);
        };
        let deleted: Option<Option<NaiveDateTime>> =
            sqlx::query_scalar("SELECT deleted_at FROM statuses WHERE id = $1")
                .bind(status_id)
                .fetch_optional(pool)
                .await?;
        Ok(match deleted {
            Some(deleted_at) => deleted_at.is_some(),
            None => true,
        })
    }

    /// `MediaAttachment#on_hold?` for an attachment whose `discarded?` is already known: held
    /// when discarded or when its account is suspended.
    pub async fn is_on_hold_given(&self, pool: &PgPool, discarded: bool) -> AppResult<bool> {
        if discarded {
            return Ok(true);
        }
        let Some(account_id) = self.account_id else {
            return Ok(false);
        };
        Ok(sqlx::query_scalar::<_, bool>(
            "SELECT suspended_at IS NOT NULL FROM accounts WHERE id = $1",
        )
        .bind(account_id)
        .fetch_optional(pool)
        .await?
        .unwrap_or(false))
    }

    /// `MediaAttachment#on_hold?`.
    pub async fn is_on_hold(&self, pool: &PgPool) -> AppResult<bool> {
        let discarded = self.is_discarded(pool).await?;
        self.is_on_hold_given(pool, discarded).await
    }

    /// The facts `REST::MediaAttachmentSerializer` reads; `on_hold` is `#on_hold?`.
    pub fn facts(
        &self,
        options: &Options,
        on_hold: bool,
    ) -> crate::app::serializers::rest_serializer::MediaAttachment {
        crate::app::serializers::rest_serializer::MediaAttachment {
            id: self.id,
            kind: self.kind_name().map(str::to_owned),
            not_processed: self.is_not_processed(),
            needs_redownload: self.needs_redownload(),
            on_hold,
            file_url_original: self.url(options, "file", "original"),
            thumbnail_present: self.has_thumbnail(),
            thumbnail_url_original: self.url(options, "thumbnail", "original"),
            file_has_small_style: file_styles(self.file_content_type.as_deref())
                .contains_key("small"),
            file_url_small: self.url(options, "file", "small"),
            remote_url: Some(self.remote_url.clone()),
            thumbnail_remote_url: self.thumbnail_remote_url.clone(),
            local: self.is_local(),
            shortcode: self.shortcode.clone(),
            meta: self.file_meta.clone().unwrap_or(Value::Null),
            description: self.description.clone(),
            blurhash: self.blurhash.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_gif_takes_the_video_styles_before_the_image_ones() {
        let styles = file_styles(Some("image/gif"));
        assert_eq!(styles["original"].format.as_deref(), Some("mp4"));
        assert_eq!(styles["small"].format.as_deref(), Some("png"));
    }

    /// spec/models/media_attachment_spec.rb, 'animated gif': it becomes a gifv MP4, and its small
    /// style, made after the conversion with the video processors, is a still with a blurhash.
    #[test]
    fn an_animated_gif_becomes_a_video_with_a_still_preview() {
        let fixture = std::path::Path::new(env!("MASTODON_WORKSPACE_ROOT"))
            .join("crates/server/tests/fixtures/files/avatar.gif");
        let mut row = row();
        row.file_content_type = Some("image/gif".to_owned());
        row.file_file_name = Some("avatar.gif".to_owned());
        let attachment = row.file_attachment();
        let binaries = Binaries {
            ffmpeg: "ffmpeg".into(),
            ffprobe: "ffprobe".into(),
            vips: "vips".into(),
        };
        let processors = file_processors(Some("image/gif"));
        let upload = crate::support::paperclip::write::process_media(
            &attachment,
            &fixture,
            &binaries
                .plan(&processors, None, false)
                .processors_by(file_processors),
        )
        .unwrap();

        assert!(upload.is_gifv);
        let correction = upload.correction.unwrap();
        assert_eq!(correction.content_type, "video/mp4");
        assert_eq!(correction.file_name, "avatar.mp4");
        let small = std::fs::read(&upload.files["small"]).unwrap();
        assert_eq!(&small[..8], b"\x89PNG\r\n\x1a\n");
        assert!(upload.blurhash.is_some());
    }

    #[test]
    fn audio_has_no_small_style() {
        assert!(!file_styles(Some("audio/mpeg")).contains_key("small"));
        assert!(!file_styles(None).contains_key("small"));
        assert!(file_styles(Some("image/jpeg")).contains_key("small"));
    }

    #[test]
    fn a_null_processing_column_is_not_unprocessed() {
        let mut row = row();
        assert!(!row.is_not_processed());
        row.processing = Some(PROCESSING_COMPLETE);
        assert!(!row.is_not_processed());
        row.processing = Some(0);
        assert!(row.is_not_processed());
    }

    #[test]
    fn to_param_prefers_the_shortcode() {
        let mut row = row();
        assert_eq!(row.to_param(), "7");
        row.shortcode = Some("  ".to_owned());
        assert_eq!(row.to_param(), "7", "a blank shortcode is not present");
        row.shortcode = Some("abc".to_owned());
        assert_eq!(row.to_param(), "abc");
    }

    fn row() -> MediaAttachmentRow {
        MediaAttachmentRow {
            id: 7,
            account_id: None,
            blurhash: None,
            created_at: chrono::DateTime::UNIX_EPOCH.naive_utc(),
            description: None,
            file_content_type: None,
            file_file_name: None,
            file_file_size: None,
            file_meta: None,
            file_storage_schema_version: None,
            file_updated_at: None,
            processing: None,
            remote_url: String::new(),
            scheduled_status_id: None,
            shortcode: None,
            status_id: None,
            thumbnail_content_type: None,
            thumbnail_file_name: None,
            thumbnail_file_size: None,
            thumbnail_remote_url: None,
            thumbnail_storage_schema_version: None,
            thumbnail_updated_at: None,
            kind: 0,
            updated_at: chrono::DateTime::UNIX_EPOCH.naive_utc(),
        }
    }
}

pub const IMAGE_LIMIT: usize = 16 * 1024 * 1024;

pub const VIDEO_LIMIT: usize = 99 * 1024 * 1024;

pub const MAX_DESCRIPTION_LENGTH: usize = 10_000;

pub const MAX_VIDEO_MATRIX_LIMIT: u64 = 8_294_400;

pub const MAX_VIDEO_FRAME_RATE: u32 = 120;

pub const KIND_IMAGE: i32 = 0;

pub const KIND_GIFV: i32 = 1;

pub const KIND_VIDEO: i32 = 2;
pub const MODEL_NAME: &str = "media_attachment";

use crate::app::lib::validation_error_formatter::Entry;

pub fn content_type_entries(model: &str, attribute: &str) -> Vec<Entry> {
    let locale = crate::app::lib::validation_error_formatter::current_locale();
    let detected = Entry::new(model, &format!("{attribute}_content_type"), "invalid");
    let message = detected.message(&locale);
    vec![
        detected,
        Entry::literal(model, attribute, &message, &message),
    ]
}

pub fn file_size_entries(model: &str, attribute: &str, limit: i64) -> Vec<Entry> {
    vec![
        Entry::new(model, attribute, "less_than").human_size(limit),
        Entry::new(model, &format!("{attribute}_file_size"), "less_than").human_size(limit),
    ]
}

pub const KIND_UNKNOWN: i32 = 3;

pub const KIND_AUDIO: i32 = 4;

pub fn kind_for_content_type(content_type: Option<&str>) -> i32 {
    let content_type = content_type.unwrap_or_default();
    if VIDEO_MIME_TYPES.contains(&content_type) {
        KIND_VIDEO
    } else if AUDIO_MIME_TYPES.contains(&content_type) {
        KIND_AUDIO
    } else {
        KIND_IMAGE
    }
}

pub fn larger_media_format(kind: i32) -> bool {
    matches!(kind, KIND_VIDEO | KIND_GIFV | KIND_AUDIO)
}

async fn stored_file_size(path: Option<&std::path::PathBuf>) -> Option<i32> {
    let metadata = tokio::fs::metadata(path?).await.ok()?;
    i32::try_from(metadata.len()).ok()
}

pub fn image_geometry(bytes: &[u8]) -> Value {
    let Some((width, height)) = crate::vendor::fast_image::size(bytes) else {
        return Value::Object(serde_json::Map::new());
    };
    serde_json::json!({
        "width": width,
        "height": height,
        "size": format!("{width}x{height}"),
        "aspect": f64::from(width) / f64::from(height),
    })
}

pub fn video_meta(metadata: &crate::app::lib::video_metadata_extractor::VideoMetadata) -> Value {
    if !metadata.valid() {
        return Value::Object(serde_json::Map::new());
    }
    let mut map = serde_json::Map::new();
    if let Some(width) = &metadata.width {
        map.insert("width".to_owned(), width.clone());
    }
    if let Some(height) = &metadata.height {
        map.insert("height".to_owned(), height.clone());
    }
    if let Some(frame_rate) = &metadata.frame_rate {
        map.insert(
            "frame_rate".to_owned(),
            Value::String(frame_rate.to_ruby_string()),
        );
    }
    if let Some(duration) = metadata.duration {
        map.insert(
            "duration".to_owned(),
            serde_json::Number::from_f64(duration).map_or(Value::Null, Value::Number),
        );
    }
    if let Some(bitrate) = metadata.bitrate {
        map.insert("bitrate".to_owned(), Value::from(bitrate));
    }
    Value::Object(map)
}

#[derive(Debug, Clone, Default)]
pub struct NewRemoteMediaAttachment {
    pub account_id: i64,
    pub remote_url: String,
    pub thumbnail_remote_url: Option<String>,
    pub description: Option<String>,
    pub focus: Option<(f64, f64)>,
    pub blurhash: Option<String>,
}

impl MediaAttachmentRow {
    pub async fn create_remote(pool: &PgPool, new: &NewRemoteMediaAttachment) -> AppResult<Self> {
        let meta = match new.focus {
            Some((x, y)) => serde_json::json!({ "focus": { "x": x, "y": y } }),
            None => Value::Object(serde_json::Map::new()),
        };

        Ok(sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO media_attachments \
             (account_id, remote_url, thumbnail_remote_url, description, blurhash, file_meta, \
              type, processing, shortcode, created_at, updated_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, NULL, \
                     (now() AT TIME ZONE 'UTC'), (now() AT TIME ZONE 'UTC')) \
             RETURNING {COLUMNS}"
        )))
        .bind(new.account_id)
        .bind(&new.remote_url)
        .bind(&new.thumbnail_remote_url)
        .bind(&new.description)
        .bind(&new.blurhash)
        .bind(meta)
        .bind(KIND_UNKNOWN)
        .bind(PROCESSING_COMPLETE)
        .fetch_one(pool)
        .await?)
    }

    pub async fn create_local(
        pool: &PgPool,
        storage: &crate::models::concerns::attachmentable::Storage<'_>,
        binaries: &Binaries,
        new: &NewLocalMediaAttachment<'_>,
    ) -> AppResult<Self> {
        let staging = tempfile::tempdir()
            .map_err(|error| AppError::Internal(format!("upload staging: {error}")))?;

        let Some((source, original_filename)) = new.file else {
            return Err(crate::app::lib::validation_error_formatter::error(
                MODEL_NAME, "file", "blank",
            ));
        };

        let path = staging.path().join(original_filename);
        tokio::fs::copy(source, &path)
            .await
            .map_err(|error| AppError::Internal(format!("upload staging: {error}")))?;

        let detected =
            crate::support::paperclip::content_type_detector::detect_detached(&path).await;
        let prepared = crate::models::concerns::attachmentable::prepare_attachment_detached(
            &path,
            original_filename,
            &detected,
        )
        .await
        .map_err(attachment_error)?;

        let kind = kind_for_content_type(Some(&prepared.content_type));
        let limit = if larger_media_format(kind) {
            VIDEO_LIMIT
        } else {
            IMAGE_LIMIT
        };

        let mut errors: Vec<Entry> = Vec::new();
        if !supported_mime_types().contains(&prepared.content_type.as_str()) {
            errors.extend(content_type_entries(MODEL_NAME, "file"));
        }
        if prepared.file_size as usize >= limit {
            errors.extend(file_size_entries(MODEL_NAME, "file", limit as i64));
        }
        if let Some(description) = &new.description {
            if description.chars().count() > MAX_DESCRIPTION_LENGTH {
                errors.push(
                    Entry::new(MODEL_NAME, "description", "too_long")
                        .counting(MAX_DESCRIPTION_LENGTH as i64),
                );
            }
        }
        if new.thumbnail.is_some() && kind != KIND_AUDIO && kind != KIND_VIDEO {
            errors.push(Entry::new(MODEL_NAME, "thumbnail", "present"));
        }
        if !errors.is_empty() {
            return Err(crate::app::lib::validation_error_formatter::validation(
                &errors,
            ));
        }

        if kind == KIND_VIDEO {
            check_video_dimensions(&path, &binaries.ffprobe).await?;
        }

        let path = path
            .parent()
            .expect("staged file has a parent")
            .join(&prepared.file_name);
        let _ = tokio::fs::rename(staging.path().join(original_filename), &path).await;

        let delayed = new.delay_processing && larger_media_format(kind);

        let mut row = sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO media_attachments \
             (id, account_id, remote_url, description, type, processing, file_content_type, \
              file_file_name, file_file_size, file_storage_schema_version, file_updated_at, \
              file_meta, shortcode, created_at, updated_at) \
             VALUES (COALESCE($1, public.timestamp_id('media_attachments')), $2, '', $3, $4, $5, $6, $7, $8, 1, (now() AT TIME ZONE 'UTC'), $9, NULL, \
                     (now() AT TIME ZONE 'UTC'), (now() AT TIME ZONE 'UTC')) \
             RETURNING {COLUMNS}"
        )))
        .bind(new.id)
        .bind(new.account_id)
        .bind(&new.description)
        .bind(kind)
        .bind(if delayed { 0 } else { PROCESSING_COMPLETE })
        .bind(&prepared.content_type)
        .bind(&prepared.file_name)
        .bind(prepared.file_size)
        .bind(focus_meta(new.focus.as_deref()))
        .fetch_one(pool)
        .await?;

        let processors = file_processors(Some(&prepared.content_type));
        let processed = crate::support::paperclip::write::process_media_detached(
            &row.file_attachment(),
            &path,
            &binaries
                .plan(&processors, None, delayed)
                .processors_by(file_processors),
        )
        .await
        .map_err(write_error)?;

        let mut candidate = row.clone();
        if processed.is_gifv {
            candidate.kind = KIND_GIFV;
        }
        if let Some(correction) = &processed.correction {
            candidate.file_file_name = Some(correction.file_name.clone());
            candidate.file_content_type = Some(correction.content_type.clone());
        }
        let attachment = candidate.file_attachment();

        let mut meta = focus_map(new.focus.as_deref());
        for (style, output) in &processed.files {
            let value = if style == "small" || candidate.kind == KIND_IMAGE {
                match tokio::fs::read(output).await {
                    Ok(bytes) => image_geometry(&bytes),
                    Err(_) => Value::Object(serde_json::Map::new()),
                }
            } else {
                let metadata =
                    crate::app::lib::video_metadata_extractor::extract(output, &binaries.ffprobe)
                        .await
                        .unwrap_or_default();
                video_meta(&metadata)
            };
            meta.insert(style.clone(), value);
        }
        if let Some(colors) = &processed.colors {
            meta.insert("colors".to_owned(), colors_meta(colors));
        }

        crate::support::paperclip::write::save(
            &attachment,
            storage.options,
            &processed,
            storage.store,
        )
        .await
        .map_err(|error| AppError::Internal(format!("{error:?}")))?;

        let file_size = stored_file_size(processed.files.get("original"))
            .await
            .unwrap_or(prepared.file_size);

        row = sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "UPDATE media_attachments SET type = $2, file_content_type = $3, file_file_name = $4, \
             file_file_size = $5, file_meta = $6, blurhash = $7, \
             updated_at = (now() AT TIME ZONE 'UTC') WHERE id = $1 RETURNING {COLUMNS}"
        )))
        .bind(row.id)
        .bind(candidate.kind)
        .bind(&candidate.file_content_type)
        .bind(&candidate.file_file_name)
        .bind(file_size)
        .bind(Value::Object(meta))
        .bind(&processed.blurhash)
        .fetch_one(pool)
        .await?;

        if let Some((thumbnail, thumbnail_name)) = new.thumbnail {
            row.attach_thumbnail(pool, storage, thumbnail, thumbnail_name, binaries)
                .await?;
        } else if let Some(extracted) = &processed.extracted_thumbnail {
            if tokio::fs::try_exists(extracted).await.unwrap_or(false) {
                row.attach_thumbnail(
                    pool,
                    storage,
                    extracted,
                    extracted
                        .file_name()
                        .and_then(|name| name.to_str())
                        .unwrap_or("cover.png"),
                    binaries,
                )
                .await?;
            }
        }

        Ok(row)
    }

    pub async fn update_local(
        &mut self,
        pool: &PgPool,
        storage: &crate::models::concerns::attachmentable::Storage<'_>,
        binaries: &Binaries,
        changes: &LocalMediaChanges<'_>,
    ) -> AppResult<()> {
        if let Some(description) = &changes.description {
            if description.chars().count() > MAX_DESCRIPTION_LENGTH {
                return Err(crate::app::lib::validation_error_formatter::validation(&[
                    crate::app::lib::validation_error_formatter::Entry::new(
                        MODEL_NAME,
                        "description",
                        "too_long",
                    )
                    .counting(MAX_DESCRIPTION_LENGTH as i64),
                ]));
            }
        }
        if changes.thumbnail.is_some() && self.kind != KIND_AUDIO && self.kind != KIND_VIDEO {
            return Err(crate::app::lib::validation_error_formatter::error(
                MODEL_NAME,
                "thumbnail",
                "present",
            ));
        }

        if changes.description.is_some() || changes.focus.is_some() {
            let mut meta = match self.file_meta.clone() {
                Some(Value::Object(map)) => map,
                _ => serde_json::Map::new(),
            };
            if let Some(focus) = &changes.focus {
                match parse_focus(focus) {
                    Some((x, y)) => {
                        meta.insert("focus".to_owned(), serde_json::json!({ "x": x, "y": y }));
                    }
                    None => {
                        meta.remove("focus");
                    }
                }
            }
            let saved = sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
                "UPDATE media_attachments SET description = COALESCE($2, description), \
                 file_meta = $3, updated_at = (now() AT TIME ZONE 'UTC') \
                 WHERE id = $1 RETURNING {COLUMNS}"
            )))
            .bind(self.id)
            .bind(changes.description.as_deref())
            .bind(Value::Object(meta))
            .fetch_one(pool)
            .await?;
            *self = saved;
        }

        if let Some((thumbnail, name)) = changes.thumbnail {
            self.attach_thumbnail(pool, storage, thumbnail, name, binaries)
                .await?;
        }

        Ok(())
    }

    pub async fn download_file(
        &mut self,
        pool: &PgPool,
        storage: &crate::models::concerns::attachmentable::Storage<'_>,
        fetch: crate::models::concerns::remotable::Fetch<'_>,
        binaries: &Binaries,
    ) -> AppResult<Result<(), crate::models::concerns::remotable::Error>> {
        use crate::models::concerns::remotable;
        let ffprobe_binary = binaries.ffprobe.as_path();

        let url = self.remote_url.clone();
        if is_blank(&url) {
            return Ok(Ok(()));
        }

        let outcome = remotable::download(Some(&url), VIDEO_LIMIT, false, fetch).await;
        let staged = match outcome {
            remotable::Outcome::Downloaded(staged) => staged,
            remotable::Outcome::Skipped(_) => return Ok(Ok(())),
            remotable::Outcome::Raised(error) => return Ok(Err(error)),
            remotable::Outcome::Rescued(_) => return Ok(Ok(())),
        };

        let Ok((staging, path, detected)) = staged.write_to_tempdir().await else {
            return Ok(Ok(()));
        };
        let Ok(prepared) = crate::models::concerns::attachmentable::prepare_attachment_detached(
            &path,
            &staged.original_filename,
            &detected,
        )
        .await
        else {
            return Ok(Ok(()));
        };

        let kind = kind_for_content_type(Some(&prepared.content_type));
        if larger_media_format(kind) && staged.size > VIDEO_LIMIT {
            return Ok(Ok(()));
        }
        if !larger_media_format(kind) && staged.size > IMAGE_LIMIT {
            return Ok(Ok(()));
        }

        let path = path
            .parent()
            .expect("staged file has a parent")
            .join(&prepared.file_name);
        let _ = tokio::fs::rename(staging.path().join(&staged.original_filename), &path).await;

        let mut candidate = self.clone();
        candidate.kind = kind;
        candidate.file_content_type = Some(prepared.content_type.clone());
        candidate.file_file_name = Some(prepared.file_name.clone());
        candidate.file_file_size = Some(prepared.file_size);
        candidate.file_storage_schema_version = Some(1);
        candidate.file_updated_at = Some(chrono::Utc::now().naive_utc());

        let processors = file_processors(candidate.file_content_type.as_deref());
        let processed = match crate::support::paperclip::write::process_media_detached(
            &candidate.file_attachment(),
            &path,
            &binaries
                .plan(&processors, None, false)
                .processors_by(file_processors),
        )
        .await
        {
            Ok(processed) => processed,
            Err(_) => return Ok(Ok(())),
        };

        if processed.is_gifv {
            candidate.kind = KIND_GIFV;
        }
        if let Some(correction) = &processed.correction {
            candidate.file_file_name = Some(correction.file_name.clone());
            candidate.file_content_type = Some(correction.content_type.clone());
        }
        let attachment = candidate.file_attachment();
        let kind = candidate.kind;

        let mut meta = match self.file_meta.clone() {
            Some(Value::Object(map)) => map,
            _ => serde_json::Map::new(),
        };
        for (style, output) in &processed.files {
            let value = if style == "small" || kind == KIND_IMAGE {
                match tokio::fs::read(output).await {
                    Ok(bytes) => image_geometry(&bytes),
                    Err(_) => Value::Object(serde_json::Map::new()),
                }
            } else {
                let metadata =
                    crate::app::lib::video_metadata_extractor::extract(output, ffprobe_binary)
                        .await
                        .unwrap_or_default();
                video_meta(&metadata)
            };
            meta.insert(style.clone(), value);
        }

        let blurhash = processed.blurhash.clone().or_else(|| self.blurhash.clone());
        if let Some(original) = processed.files.get("original") {
            candidate.file_file_size = stored_file_size(Some(original))
                .await
                .or(candidate.file_file_size);
        }

        if crate::support::paperclip::write::save(
            &attachment,
            storage.options,
            &processed,
            storage.store,
        )
        .await
        .is_err()
        {
            return Ok(Ok(()));
        }

        let saved = sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "UPDATE media_attachments SET type = $2, file_content_type = $3, file_file_name = $4, \
             file_file_size = $5, file_storage_schema_version = 1, file_updated_at = $6, \
             file_meta = $7, blurhash = $8, updated_at = (now() AT TIME ZONE 'UTC') \
             WHERE id = $1 RETURNING {COLUMNS}"
        )))
        .bind(self.id)
        .bind(kind)
        .bind(&candidate.file_content_type)
        .bind(&candidate.file_file_name)
        .bind(candidate.file_file_size)
        .bind(candidate.file_updated_at)
        .bind(Value::Object(meta))
        .bind(&blurhash)
        .fetch_one(pool)
        .await?;
        *self = saved;

        Ok(Ok(()))
    }

    pub async fn reprocess_original(
        &self,
        storage: &crate::models::concerns::attachmentable::Storage<'_>,
        backend: &crate::support::paperclip::storage::Backend,
        binaries: &Binaries,
    ) -> AppResult<Option<Reprocessed>> {
        let attachment = self.file_attachment();
        let Some(key) = attachment
            .path(storage.options, Some("original"))
            .map_err(|error| AppError::Internal(format!("{error:?}")))?
        else {
            return Ok(None);
        };

        let staging = tempfile::tempdir()
            .map_err(|error| AppError::Internal(format!("reprocess staging: {error}")))?;
        let source = staging.path().join(
            self.file_file_name
                .clone()
                .unwrap_or_else(|| "original".to_owned()),
        );
        let fetched = backend
            .copy_to_local_file(&key, &source)
            .await
            .map_err(|error| AppError::Internal(format!("{error:?}")))?;
        if !fetched {
            return Ok(None);
        }

        let processors = file_processors(self.file_content_type.as_deref());
        let processed = crate::support::paperclip::write::process_media_detached(
            &attachment,
            &source,
            &binaries
                .plan(&processors, Some(vec!["original".to_owned()]), false)
                .processors_by(file_processors),
        )
        .await
        .map_err(|error| AppError::Internal(format!("{error:?}")))?;

        let mut candidate = self.clone();
        if processed.is_gifv {
            candidate.kind = KIND_GIFV;
        }
        if let Some(correction) = &processed.correction {
            candidate.file_file_name = Some(correction.file_name.clone());
            candidate.file_content_type = Some(correction.content_type.clone());
        }
        let attachment = candidate.file_attachment();

        let mut meta = serde_json::Map::new();
        for (style, output) in &processed.files {
            let value = if style == "small" || candidate.kind == KIND_IMAGE {
                match tokio::fs::read(output).await {
                    Ok(bytes) => image_geometry(&bytes),
                    Err(_) => Value::Object(serde_json::Map::new()),
                }
            } else {
                let metadata =
                    crate::app::lib::video_metadata_extractor::extract(output, &binaries.ffprobe)
                        .await
                        .unwrap_or_default();
                video_meta(&metadata)
            };
            meta.insert(style.clone(), value);
        }

        crate::support::paperclip::write::save(
            &attachment,
            storage.options,
            &processed,
            storage.store,
        )
        .await
        .map_err(|error| AppError::Internal(format!("{error:?}")))?;

        Ok(Some(Reprocessed {
            meta: Value::Object(meta),
            file_name: candidate.file_file_name,
            content_type: candidate.file_content_type,
            kind: candidate.kind,
            file_size: stored_file_size(processed.files.get("original")).await,
        }))
    }

    pub async fn attach_thumbnail(
        &mut self,
        pool: &PgPool,
        storage: &crate::models::concerns::attachmentable::Storage<'_>,
        source: &std::path::Path,
        original_filename: &str,
        binaries: &Binaries,
    ) -> AppResult<()> {
        let staging = tempfile::tempdir()
            .map_err(|error| AppError::Internal(format!("thumbnail staging: {error}")))?;
        let path = staging.path().join(original_filename);
        let size = tokio::fs::copy(source, &path)
            .await
            .map_err(|error| AppError::Internal(format!("thumbnail staging: {error}")))?;

        let detected =
            crate::support::paperclip::content_type_detector::detect_detached(&path).await;
        let mut errors: Vec<Entry> = Vec::new();
        if !IMAGE_MIME_TYPES.contains(&detected.as_str()) {
            errors.extend(content_type_entries(MODEL_NAME, "thumbnail"));
        }
        if size >= IMAGE_LIMIT as u64 {
            errors.extend(file_size_entries(
                MODEL_NAME,
                "thumbnail",
                IMAGE_LIMIT as i64,
            ));
        }
        if !errors.is_empty() {
            return Err(crate::app::lib::validation_error_formatter::validation(
                &errors,
            ));
        }

        let prepared = crate::models::concerns::attachmentable::prepare_attachment_detached(
            &path,
            original_filename,
            &detected,
        )
        .await
        .map_err(|error| AppError::Validation(format!("{error:?}")))?;

        let path = path
            .parent()
            .expect("staged file has a parent")
            .join(&prepared.file_name);
        let _ = tokio::fs::rename(staging.path().join(original_filename), &path).await;

        let mut candidate = self.clone();
        candidate.thumbnail_content_type = Some(prepared.content_type.clone());
        candidate.thumbnail_file_name = Some(prepared.file_name.clone());
        candidate.thumbnail_file_size = Some(prepared.file_size);
        candidate.thumbnail_storage_schema_version = Some(1);
        candidate.thumbnail_updated_at = Some(chrono::Utc::now().naive_utc());

        let attachment = candidate.thumbnail_attachment();
        let processors = thumbnail_processors();
        let processed = crate::support::paperclip::write::process_media_detached(
            &attachment,
            &path,
            &binaries.plan(&processors, None, false),
        )
        .await
        .map_err(|error| AppError::Validation(format!("{error:?}")))?;

        let mut meta = match self.file_meta.clone() {
            Some(Value::Object(map)) => map,
            _ => serde_json::Map::new(),
        };
        if let Some(original) = processed.files.get("original") {
            if let Ok(bytes) = tokio::fs::read(original).await {
                meta.insert("small".to_owned(), image_geometry(&bytes));
            }
        }
        if let Some(colors) = &processed.colors {
            meta.insert("colors".to_owned(), colors_meta(colors));
        }
        let blurhash = processed.blurhash.clone().or_else(|| self.blurhash.clone());

        crate::support::paperclip::write::save(
            &attachment,
            storage.options,
            &processed,
            storage.store,
        )
        .await
        .map_err(|error| AppError::Internal(format!("{error:?}")))?;

        let saved = sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "UPDATE media_attachments SET thumbnail_content_type = $2, thumbnail_file_name = $3, \
             thumbnail_file_size = $4, thumbnail_storage_schema_version = 1, \
             thumbnail_updated_at = $5, file_meta = $6, thumbnail_remote_url = NULL, \
             blurhash = $7, updated_at = (now() AT TIME ZONE 'UTC') \
             WHERE id = $1 RETURNING {COLUMNS}"
        )))
        .bind(self.id)
        .bind(&prepared.content_type)
        .bind(&prepared.file_name)
        .bind(prepared.file_size)
        .bind(candidate.thumbnail_updated_at)
        .bind(Value::Object(meta))
        .bind(&blurhash)
        .fetch_one(pool)
        .await?;
        *self = saved;

        Ok(())
    }

    pub async fn download_thumbnail(
        &mut self,
        pool: &PgPool,
        storage: &crate::models::concerns::attachmentable::Storage<'_>,
        fetch: crate::models::concerns::remotable::Fetch<'_>,
        binaries: &Binaries,
    ) -> AppResult<()> {
        use crate::models::concerns::remotable;

        let Some(url) = self
            .thumbnail_remote_url
            .clone()
            .filter(|url| !is_blank(url))
        else {
            return Ok(());
        };

        let remotable::Outcome::Downloaded(staged) =
            remotable::download(Some(&url), IMAGE_LIMIT, true, fetch).await
        else {
            return Ok(());
        };

        let Ok(staging) = tempfile::tempdir() else {
            return Ok(());
        };
        let path = staging.path().join(&staged.original_filename);
        if tokio::fs::write(&path, &staged.bytes).await.is_err() {
            return Ok(());
        }
        let detected =
            crate::support::paperclip::content_type_detector::detect_detached(&path).await;
        if !IMAGE_MIME_TYPES.contains(&detected.as_str()) || staged.size > IMAGE_LIMIT {
            return Ok(());
        }
        let Ok(prepared) = crate::models::concerns::attachmentable::prepare_attachment_detached(
            &path,
            &staged.original_filename,
            &detected,
        )
        .await
        else {
            return Ok(());
        };
        let path = path
            .parent()
            .expect("staged file has a parent")
            .join(&prepared.file_name);
        let _ = tokio::fs::rename(staging.path().join(&staged.original_filename), &path).await;

        let mut candidate = self.clone();
        candidate.thumbnail_content_type = Some(prepared.content_type.clone());
        candidate.thumbnail_file_name = Some(prepared.file_name.clone());
        candidate.thumbnail_file_size = Some(prepared.file_size);
        candidate.thumbnail_storage_schema_version = Some(1);
        candidate.thumbnail_updated_at = Some(chrono::Utc::now().naive_utc());

        let attachment = candidate.thumbnail_attachment();
        let processors = thumbnail_processors();
        let Ok(processed) = crate::support::paperclip::write::process_media_detached(
            &attachment,
            &path,
            &binaries.plan(&processors, None, false),
        )
        .await
        else {
            return Ok(());
        };

        let mut meta = match self.file_meta.clone() {
            Some(Value::Object(map)) => map,
            _ => serde_json::Map::new(),
        };
        if let Some(original) = processed.files.get("original") {
            if let Ok(bytes) = tokio::fs::read(original).await {
                meta.insert("small".to_owned(), image_geometry(&bytes));
            }
        }
        if let Some(colors) = &processed.colors {
            meta.insert("colors".to_owned(), colors_meta(colors));
        }
        let blurhash = processed.blurhash.clone().or_else(|| self.blurhash.clone());

        if crate::support::paperclip::write::save(
            &attachment,
            storage.options,
            &processed,
            storage.store,
        )
        .await
        .is_err()
        {
            return Ok(());
        }

        let saved = sqlx::query_as::<_, Self>(sqlx::AssertSqlSafe(format!(
            "UPDATE media_attachments SET thumbnail_content_type = $2, thumbnail_file_name = $3, \
             thumbnail_file_size = $4, thumbnail_storage_schema_version = 1, \
             thumbnail_updated_at = $5, file_meta = $6, blurhash = $7, \
             updated_at = (now() AT TIME ZONE 'UTC') WHERE id = $1 RETURNING {COLUMNS}"
        )))
        .bind(self.id)
        .bind(&prepared.content_type)
        .bind(&prepared.file_name)
        .bind(prepared.file_size)
        .bind(candidate.thumbnail_updated_at)
        .bind(Value::Object(meta))
        .bind(&blurhash)
        .fetch_one(pool)
        .await?;
        *self = saved;

        Ok(())
    }
}

/// `Status#ordered_media_attachments` over a status's loaded `media_attachments`.
pub fn ordered<'a>(
    rows: &'a [MediaAttachmentRow],
    ordered_ids: Option<&[i64]>,
) -> Vec<&'a MediaAttachmentRow> {
    let ids: Vec<i64> = rows.iter().map(|row| row.id).collect();
    crate::models::status::ordered_media_attachments(&ids, ordered_ids)
        .into_iter()
        .filter_map(|id| rows.iter().find(|row| row.id == id))
        .collect()
}
