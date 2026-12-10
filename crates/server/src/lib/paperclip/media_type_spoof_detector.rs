use std::path::Path;

pub fn content_type_mappings(extension: &str) -> &'static [&'static str] {
    match extension {
        "csv" => &["text/plain", "text/csv", "application/csv"],
        _ => &[],
    }
}

pub fn calculated_content_type(path: &Path) -> String {
    super::content_type_detector::detect_with_default(path, "")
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

pub fn spoofed(name: &str, supplied_content_type: &str, calculated: &str) -> bool {
    if name.is_empty() {
        return false;
    }

    let supplied_media_type = media_type(supplied_content_type);
    let types_from_name = crate::vendor::mime_types::types_for(name);
    let media_types_from_name: Vec<&str> =
        types_from_name.iter().copied().map(media_type).collect();

    let extension_mismatch = !supplied_media_type.is_empty()
        && has_extension(name)
        && !media_types_from_name.contains(&supplied_media_type);
    let calculated_mismatch =
        !supplied_media_type.is_empty() && !calculated.contains(supplied_media_type);

    if !(extension_mismatch || calculated_mismatch) {
        return false;
    }

    !content_type_mappings(&filename_extension(name)).contains(&calculated)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_nameless_upload_is_never_spoofed() {
        assert!(!spoofed("", "image/png", "text/plain"));
    }

    #[test]
    fn a_matching_extension_and_calculated_type_passes() {
        assert!(!spoofed("photo.png", "image/png", "image/png"));
    }

    #[test]
    fn an_extension_that_contradicts_the_supplied_media_type_is_spoofed() {
        assert!(spoofed("photo.png", "text/plain", "text/plain"));
    }

    #[test]
    fn a_calculated_type_that_contradicts_the_supplied_one_is_spoofed() {
        assert!(spoofed("photo.png", "image/png", "text/plain"));
    }

    #[test]
    fn the_csv_mapping_overrides_the_mismatch() {
        assert!(!spoofed("list.csv", "text/csv", "text/plain"));
        assert!(spoofed("list.csv", "text/csv", "image/png"));
    }

    #[test]
    fn a_blank_supplied_type_is_never_spoofed() {
        assert!(!spoofed("photo.png", "", "text/plain"));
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
