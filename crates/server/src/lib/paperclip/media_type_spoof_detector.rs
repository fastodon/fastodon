use std::path::Path;

pub fn content_type_mappings(extension: &str) -> &'static [&'static str] {
    match extension {
        "csv" => &["text/plain", "text/csv", "application/csv"],
        _ => &[],
    }
}

/// `type_from_magic`: what the bytes alone say, never the filename (kreeti/kt-paperclip#173).
fn type_from_magic(path: &Path) -> Option<String> {
    let data = std::fs::read(path).ok()?;
    crate::vendor::marcel::by_magic(&data).map(crate::vendor::ruby_string::downcase)
}

/// `Commands::UnixFile.detect_content_type`: `file -b --mime`, or nothing when it fails.
fn type_from_file_command(path: &Path) -> Option<String> {
    let output = std::process::Command::new("file")
        .arg("-b")
        .arg("--mime")
        .arg(path)
        .output()
        .ok()
        .filter(|output| output.status.success())?;
    let text = String::from_utf8_lossy(&output.stdout);
    if text.trim().is_empty() || parenthesized(&text) {
        return None;
    }
    text.split(|c: char| c == ':' || c == ';' || c.is_whitespace())
        .find(|part| !part.is_empty())
        .map(str::to_owned)
}

/// Ruby's `type.match(/\(.*?\)/)`.
fn parenthesized(text: &str) -> bool {
    text.find('(')
        .is_some_and(|open| text[open..].contains(')'))
}

/// `MediaTypeSpoofDetector#spoofed?` of kt-paperclip 8.0.1, which Mastodon 5.0 runs.
pub fn spoofed(name: &str, supplied_content_type: &str, path: &Path) -> bool {
    spoofed_by(
        name,
        supplied_content_type,
        type_from_magic(path).as_deref(),
        type_from_file_command(path).as_deref(),
    )
}

fn spoofed_by(
    name: &str,
    supplied_content_type: &str,
    magic: Option<&str>,
    file_command: Option<&str>,
) -> bool {
    if name.is_empty() {
        return false;
    }
    let supplied_media_type = media_type(supplied_content_type);
    // The bytes support the supplied type if they share its media type, or if it is a child of
    // theirs: image/svg+xml of application/xml.
    let consistent = |found: Option<&str>| {
        found.is_some_and(|found| {
            !found.is_empty()
                && (found.contains(supplied_media_type)
                    || crate::vendor::marcel::child_of(supplied_content_type, found))
        })
    };
    let mut calculated: Vec<&str> = Vec::new();
    for found in [magic, file_command].into_iter().flatten() {
        if !calculated.contains(&found) {
            calculated.push(found);
        }
    }

    let media_types_from_name: Vec<&str> = crate::vendor::mime_types::types_for(name)
        .iter()
        .copied()
        .map(media_type)
        .collect();
    let extension_mismatch = !supplied_media_type.is_empty()
        && has_extension(name)
        && !media_types_from_name.contains(&supplied_media_type);
    let calculated_mismatch = !supplied_media_type.is_empty()
        && !consistent(magic)
        && !calculated.is_empty()
        && !consistent(file_command);
    if !(extension_mismatch || calculated_mismatch) {
        return false;
    }

    !content_type_mappings(&filename_extension(name))
        .iter()
        .any(|mapped| calculated.contains(mapped))
}

pub fn media_type(content_type: &str) -> &str {
    content_type.split('/').next().unwrap_or_default()
}

pub fn filename_extension(name: &str) -> String {
    let lowered = name.to_ascii_lowercase();
    Path::new(&lowered)
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_owned()
}

pub fn has_extension(name: &str) -> bool {
    !filename_extension(name).is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_nameless_upload_is_never_spoofed() {
        assert!(!spoofed_by("", "image/png", None, Some("text/plain")));
    }

    #[test]
    fn bytes_that_are_the_supplied_type_pass() {
        assert!(!spoofed_by(
            "photo.png",
            "image/png",
            Some("image/png"),
            None
        ));
        assert!(!spoofed_by(
            "photo.png",
            "image/png",
            None,
            Some("image/png")
        ));
    }

    #[test]
    fn an_extension_that_contradicts_the_supplied_media_type_is_spoofed() {
        assert!(spoofed_by(
            "photo.png",
            "text/plain",
            None,
            Some("text/plain")
        ));
    }

    #[test]
    fn a_calculated_type_that_contradicts_the_supplied_one_is_spoofed() {
        assert!(spoofed_by(
            "photo.png",
            "image/png",
            None,
            Some("text/plain")
        ));
    }

    #[test]
    fn bytes_that_say_nothing_contradict_nothing() {
        assert!(!spoofed_by("photo.png", "image/png", None, None));
    }

    #[test]
    fn the_csv_mapping_overrides_the_mismatch() {
        assert!(!spoofed_by(
            "list.csv",
            "text/csv",
            None,
            Some("text/plain")
        ));
        assert!(spoofed_by(
            "list.csv",
            "text/csv",
            Some("image/png"),
            Some("image/png")
        ));
    }

    #[test]
    fn a_blank_supplied_type_is_never_spoofed() {
        assert!(!spoofed_by("photo.png", "", None, Some("text/plain")));
    }

    /// The filename never vouches for the bytes: text named .png is not a PNG.
    #[test]
    fn text_renamed_to_png_is_spoofed() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("fake.png");
        std::fs::write(&path, "not an image").unwrap();
        if type_from_file_command(&path).is_none() {
            eprintln!("skipping: no file command");
            return;
        }
        assert!(spoofed("fake.png", "image/png", &path));
        let png = directory.path().join("real.png");
        std::fs::write(&png, b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR").unwrap();
        assert!(!spoofed("real.png", "image/png", &png));
    }

    #[test]
    fn the_media_type_is_the_part_before_the_slash() {
        assert_eq!(media_type("image/png"), "image");
        assert_eq!(media_type("image"), "image");
        assert_eq!(media_type(""), "");
    }

    #[test]
    fn the_extension_is_lowercased_and_undotted() {
        assert_eq!(filename_extension("List.CSV"), "csv");
        assert_eq!(filename_extension("noext"), "");
    }
}
