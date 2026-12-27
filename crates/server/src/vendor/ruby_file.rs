//! Ruby's `File` path helpers, on POSIX.

/// `File.basename(path)`: the last component, trailing slashes ignored; `"/"` for a path of
/// only slashes.
pub fn basename(path: &str) -> &str {
    let trimmed = path.trim_end_matches('/');
    if trimmed.is_empty() {
        return if path.is_empty() { "" } else { "/" };
    }
    trimmed.rsplit('/').next().unwrap_or(trimmed)
}

/// `File.extname`: the last extension of a base name, with its dot; none for a dotfile.
pub fn extname(base: &str) -> String {
    let Some(index) = base.rfind('.') else {
        return String::new();
    };
    let stem = &base[..index];
    if stem.is_empty() || stem.chars().all(|c| c == '.') {
        return String::new();
    }
    base[index..].to_owned()
}

/// `File.basename(path, '.*')`.
pub fn basename_without_extension(path: &str) -> String {
    let base = basename(path);
    let extension = extname(base);
    base[..base.len() - extension.len()].to_owned()
}

#[cfg(test)]
mod tests {
    use super::basename;

    #[test]
    fn basename_matches_ruby() {
        for (path, expected) in [
            ("", ""),
            ("/", "/"),
            ("///", "/"),
            ("a", "a"),
            ("/a/b.png", "b.png"),
            ("https://example.com/", "example.com"),
            ("https://example.com/media/a//", "a"),
            ("https://example.com/media_proxy/1/original", "original"),
        ] {
            assert_eq!(basename(path), expected, "{path:?}");
        }
    }
}
