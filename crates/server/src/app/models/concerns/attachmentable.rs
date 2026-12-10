use crate::vendor::mime_types;
use crate::vendor::ruby_file::basename;
use crate::vendor::ruby_string::is_blank;

pub const INCORRECT_CONTENT_TYPES: [&str; 4] =
    ["audio/vorbis", "audio/opus", "video/ogg", "video/webm"];

pub const MAX_MATRIX_LIMIT: u64 = 33_177_600;
pub const GIF_MATRIX_LIMIT: u64 = 921_600;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    Dimensions(String),
    NoFileName,
    SpoofedMediaType,
}

pub const SPOOFED_MEDIA_TYPE_MESSAGE: &str =
    "has contents that are not what they are reported to be";

pub fn exceeds_matrix_limit(
    content_type: &str,
    dimensions: Option<(u64, u64)>,
) -> Result<(), Error> {
    let Some((width, height)) = dimensions else {
        return Ok(());
    };
    let matrix = width.saturating_mul(height);
    if content_type == "image/gif" && matrix > GIF_MATRIX_LIMIT {
        return Err(Error::Dimensions(format!(
            "{width}x{height} GIF files are not supported"
        )));
    }
    if matrix > MAX_MATRIX_LIMIT {
        return Err(Error::Dimensions(format!(
            "{width}x{height} images are not supported"
        )));
    }
    Ok(())
}

pub struct Storage<'a> {
    pub options: &'a crate::support::paperclip::attachment::Options,
    pub store: &'a crate::support::paperclip::storage::Backend,
}

pub fn needs_calculated_content_type(content_type: Option<&str>) -> bool {
    content_type.is_some_and(|value| INCORRECT_CONTENT_TYPES.contains(&value))
}

pub fn calculated_content_type(path: &std::path::Path) -> String {
    let Ok(output) = std::process::Command::new("file")
        .arg("-b")
        .arg("--mime")
        .arg(path)
        .output()
    else {
        return String::new();
    };
    let text = String::from_utf8_lossy(&output.stdout);
    text.split(|c: char| c == ':' || c == ';' || c.is_whitespace())
        .find(|field| !field.is_empty())
        .unwrap_or_default()
        .to_owned()
}

pub fn fast_image_size(path: &std::path::Path) -> Option<(u64, u64)> {
    crate::app::lib::fast_geometry_parser::from_file(path)
        .ok()
        .map(|geometry| (u64::from(geometry.width), u64::from(geometry.height)))
}

pub async fn fast_image_size_detached(path: &std::path::Path) -> Option<(u64, u64)> {
    let bytes = tokio::fs::read(path).await.ok()?;
    crate::app::lib::fast_geometry_parser::from_bytes(&bytes)
        .ok()
        .map(|geometry| (u64::from(geometry.width), u64::from(geometry.height)))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedAttachment {
    pub file_name: String,
    pub content_type: String,
    pub file_size: i32,
    pub dimensions: Option<(u64, u64)>,
}

pub fn prepare_attachment(
    path: &std::path::Path,
    original_file_name: &str,
    claimed_content_type: &str,
    preserve_files: bool,
) -> Result<PreparedAttachment, Error> {
    let dimensions = claimed_content_type
        .starts_with("image")
        .then(|| fast_image_size(path))
        .flatten();
    exceeds_matrix_limit(claimed_content_type, dimensions)?;

    let calculated =
        crate::support::paperclip::media_type_spoof_detector::calculated_content_type(path);
    if crate::support::paperclip::media_type_spoof_detector::spoofed(
        original_file_name,
        claimed_content_type,
        &calculated,
    ) {
        return Err(Error::SpoofedMediaType);
    }

    let content_type = if needs_calculated_content_type(Some(claimed_content_type)) {
        calculated_content_type(path)
    } else {
        claimed_content_type.to_owned()
    };
    let mut file_name = original_file_name.to_owned();
    if !preserve_files {
        let mut random = [0u8; 8];
        openssl::rand::rand_bytes(&mut random)
            .map_err(|_| Error::Dimensions("secure random source unavailable".into()))?;
        let stem = crate::vendor::hex::lower(&random);
        file_name = obfuscated_file_name(&stem, &file_name);
    }
    file_name = set_file_extension(Some(&content_type), Some(&file_name))?.unwrap_or(file_name);
    let length = std::fs::metadata(path)
        .map(|metadata| metadata.len())
        .unwrap_or(0);
    Ok(PreparedAttachment {
        file_name,
        content_type,
        file_size: i32::try_from(length).unwrap_or(i32::MAX),
        dimensions,
    })
}

pub async fn prepare_attachment_detached(
    path: &std::path::Path,
    original_file_name: &str,
    claimed_content_type: &str,
    preserve_files: bool,
) -> Result<PreparedAttachment, Error> {
    let path = path.to_path_buf();
    let original_file_name = original_file_name.to_owned();
    let claimed_content_type = claimed_content_type.to_owned();
    crate::app::lib::request::detached(move || {
        prepare_attachment(
            &path,
            &original_file_name,
            &claimed_content_type,
            preserve_files,
        )
    })
    .await
}

pub fn appropriate_extension(
    content_type: Option<&str>,
    original_filename: Option<&str>,
) -> Result<String, Error> {
    let original_filename = original_filename.ok_or(Error::NoFileName)?;
    let candidates = mime_types::extensions_for(content_type.unwrap_or_default());
    let original = original_extension(original_filename);

    let extension = if candidates.contains(&original.as_str()) {
        original
    } else {
        candidates.first().copied().unwrap_or_default().to_owned()
    };
    Ok(if extension == "jpe" || extension == "jfif" {
        "jpeg".to_owned()
    } else {
        extension
    })
}

pub fn set_file_extension(
    content_type: Option<&str>,
    original_filename: Option<&str>,
) -> Result<Option<String>, Error> {
    let Some(original_filename) = original_filename else {
        return Ok(None);
    };
    if is_blank(original_filename) {
        return Ok(None);
    }
    let extension = appropriate_extension(content_type, Some(original_filename))?;
    let base = basename_without_extension(original_filename);
    Ok(Some(
        [base, extension]
            .into_iter()
            .filter(|part| !is_blank(part))
            .collect::<Vec<String>>()
            .join("."),
    ))
}

pub fn obfuscated_file_name(hex_stem: &str, original_filename: &str) -> String {
    format!("{hex_stem}{}", extname(basename(original_filename)))
}

fn extname(base: &str) -> String {
    let Some(index) = base.rfind('.') else {
        return String::new();
    };
    let stem = &base[..index];
    if stem.is_empty() || stem.chars().all(|c| c == '.') {
        return String::new();
    }
    base[index..].to_owned()
}

fn basename_without_extension(path: &str) -> String {
    let base = basename(path);
    let extension = extname(base);
    base[..base.len() - extension.len()].to_owned()
}

fn original_extension(original_filename: &str) -> String {
    extname(basename(original_filename))
        .trim_start_matches('.')
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gif_limit_is_checked_first_and_only_for_gifs() {
        assert!(matches!(
            exceeds_matrix_limit("image/gif", Some((1281, 721))),
            Err(Error::Dimensions(_))
        ));
        assert_eq!(exceeds_matrix_limit("image/png", Some((1281, 721))), Ok(()));
        assert!(matches!(
            exceeds_matrix_limit("image/png", Some((8000, 5000))),
            Err(Error::Dimensions(_))
        ));
    }

    #[test]
    fn unknown_dimensions_skip_the_guard() {
        assert_eq!(exceeds_matrix_limit("image/gif", None), Ok(()));
    }

    #[test]
    fn the_jpeg_aliases_are_rewritten_but_jif_is_not() {
        assert_eq!(
            appropriate_extension(Some("image/jpeg"), Some("a.jpe")).unwrap(),
            "jpeg"
        );
        assert_eq!(
            appropriate_extension(Some("image/jpeg"), Some("a.jfif")).unwrap(),
            "jpeg"
        );
        assert_eq!(
            appropriate_extension(Some("image/jpeg"), Some("a.jif")).unwrap(),
            "jif"
        );
    }

    #[test]
    fn an_uppercase_extension_is_normalized_via_the_list() {
        assert_eq!(
            appropriate_extension(Some("image/png"), Some("a.PNG")).unwrap(),
            "png"
        );
        assert_eq!(
            set_file_extension(Some("image/png"), Some("a.PNG"))
                .unwrap()
                .as_deref(),
            Some("a.png")
        );
    }

    #[test]
    fn an_unknown_content_type_strips_the_extension() {
        assert_eq!(
            appropriate_extension(Some("nonsense/nonsense"), Some("a.png")).unwrap(),
            ""
        );
        assert_eq!(
            set_file_extension(Some("nonsense/nonsense"), Some("a.png"))
                .unwrap()
                .as_deref(),
            Some("a")
        );
        assert_eq!(
            set_file_extension(None, Some("a.png")).unwrap().as_deref(),
            Some("a")
        );
    }

    #[test]
    fn a_leading_dot_name_gains_an_extension_and_a_directory_is_dropped() {
        assert_eq!(
            set_file_extension(Some("image/png"), Some(".png"))
                .unwrap()
                .as_deref(),
            Some(".png.png")
        );
        assert_eq!(
            set_file_extension(Some("image/png"), Some("dir/a.png"))
                .unwrap()
                .as_deref(),
            Some("a.png")
        );
    }

    #[test]
    fn a_blank_file_name_is_not_rewritten() {
        assert_eq!(
            set_file_extension(Some("image/png"), Some("")).unwrap(),
            None
        );
        assert_eq!(set_file_extension(Some("image/png"), None).unwrap(), None);
    }

    #[test]
    fn a_missing_file_name_is_the_upstream_type_error() {
        assert_eq!(
            appropriate_extension(Some("image/png"), None),
            Err(Error::NoFileName)
        );
    }

    #[test]
    fn obfuscation_carries_the_extension_over_untouched() {
        assert_eq!(
            obfuscated_file_name("0123456789abcdef", "photo.PNG"),
            "0123456789abcdef.PNG"
        );
        assert_eq!(
            obfuscated_file_name("0123456789abcdef", "photo"),
            "0123456789abcdef"
        );
    }

    #[test]
    fn only_the_misreported_types_consult_the_file_utility() {
        assert!(needs_calculated_content_type(Some("video/webm")));
        assert!(needs_calculated_content_type(Some("audio/vorbis")));
        assert!(!needs_calculated_content_type(Some("image/png")));
        assert!(!needs_calculated_content_type(None));
    }
}
