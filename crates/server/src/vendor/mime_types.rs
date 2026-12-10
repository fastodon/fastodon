use super::mime_types_data::{MIME_EXTENSIONS, MIME_TYPES_FOR_EXTENSION};

fn normalize(content_type: &str) -> String {
    content_type
        .split(';')
        .next()
        .unwrap_or_default()
        .trim_matches(|c: char| c.is_ascii_whitespace())
        .to_ascii_lowercase()
}

pub fn extensions_for(content_type: &str) -> &'static [&'static str] {
    let key = normalize(content_type);
    match MIME_EXTENSIONS.binary_search_by(|(candidate, _)| (*candidate).cmp(key.as_str())) {
        Ok(index) => MIME_EXTENSIONS[index].1,
        Err(_) => &[],
    }
}

pub fn first_extension(content_type: &str) -> Option<&'static str> {
    extensions_for(content_type).first().copied()
}

pub fn types_for(path: &str) -> &'static [&'static str] {
    let chomped = path
        .strip_suffix('\n')
        .map(|head| head.strip_suffix('\r').unwrap_or(head))
        .unwrap_or(path);
    let lowered = chomped.to_ascii_lowercase();
    let key = match lowered.rfind('.') {
        Some(index) => &lowered[index + 1..],
        None => lowered.as_str(),
    };
    match MIME_TYPES_FOR_EXTENSION.binary_search_by(|(candidate, _)| (*candidate).cmp(key)) {
        Ok(index) => MIME_TYPES_FOR_EXTENSION[index].1,
        Err(_) => &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_is_sorted_for_binary_search() {
        assert!(MIME_EXTENSIONS.len() > 3000);
        for window in MIME_EXTENSIONS.windows(2) {
            assert!(window[0].0 < window[1].0, "unsorted at {:?}", window[0].0);
        }
    }

    #[test]
    fn the_lookup_normalizes_case_parameters_and_whitespace() {
        for spelling in [
            "image/png",
            "IMAGE/PNG",
            "Image/Png",
            "image/png; charset=utf-8",
            "image/png;",
            " image/png ",
            "\timage/png\n",
        ] {
            assert_eq!(first_extension(spelling), Some("png"), "{spelling:?}");
        }
    }

    #[test]
    fn the_x_prefix_is_not_special() {
        assert_eq!(extensions_for("image/x-png"), &[] as &[&str]);
        assert_eq!(first_extension("image/x-icon"), Some("ico"));
    }

    #[test]
    fn the_priority_order_is_the_gems() {
        assert_eq!(
            &extensions_for("image/jpeg")[..4],
            ["jpeg", "jpg", "jpe", "jfif"]
        );
        assert_eq!(&extensions_for("video/ogg")[..2], ["ogg", "ogv"]);
    }

    #[test]
    fn an_unknown_or_malformed_type_has_no_extensions() {
        for value in [
            "",
            "image",
            "image/",
            "/png",
            "image//png",
            "nonsense/nonsense",
        ] {
            assert_eq!(extensions_for(value), &[] as &[&str], "{value:?}");
        }
    }
}
