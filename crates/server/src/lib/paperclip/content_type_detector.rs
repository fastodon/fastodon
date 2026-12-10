pub const SENSIBLE_DEFAULT: &str = "application/octet-stream";

pub const EMPTY_TYPE: &str = "inode/x-empty";

pub fn type_from_file_command(path: &std::path::Path) -> String {
    let raw = match std::process::Command::new("file")
        .arg("-b")
        .arg("--mime")
        .arg(path)
        .output()
    {
        Ok(output) if output.status.success() => {
            String::from_utf8_lossy(&output.stdout).into_owned()
        }
        _ => SENSIBLE_DEFAULT.to_owned(),
    };
    let raw = if raw.contains('(') && raw[raw.find('(').unwrap_or(0)..].contains(')') {
        SENSIBLE_DEFAULT.to_owned()
    } else {
        raw
    };
    raw.split(|c: char| c == ':' || c == ';' || c.is_whitespace())
        .next()
        .unwrap_or_default()
        .to_owned()
}

pub fn type_from_marcel(path: &std::path::Path, data: &[u8]) -> Option<String> {
    let name = path.to_string_lossy();
    let detected = crate::vendor::marcel::mime_type_for(Some(data), Some(&name), None, None);
    (detected != crate::vendor::marcel::BINARY).then_some(detected)
}

pub fn detect_with_default(path: &std::path::Path, default: &str) -> String {
    if path.as_os_str().is_empty() {
        return default.to_owned();
    }
    let Ok(data) = std::fs::read(path) else {
        return default.to_owned();
    };
    if data.is_empty() {
        return EMPTY_TYPE.to_owned();
    }

    let from_contents =
        type_from_marcel(path, &data).unwrap_or_else(|| type_from_file_command(path));
    let name = path.to_string_lossy();
    let possible = crate::vendor::mime_types::types_for(&name);
    match possible
        .iter()
        .find(|candidate| **candidate == from_contents)
    {
        Some(matched) => (*matched).to_owned(),
        None if from_contents.is_empty() => default.to_owned(),
        None => from_contents,
    }
}

pub fn detect(path: &std::path::Path) -> String {
    detect_with_default(path, SENSIBLE_DEFAULT)
}

pub async fn detect_detached(path: &std::path::Path) -> String {
    let path = path.to_path_buf();
    crate::app::lib::request::detached(move || detect(&path)).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn written(name: &str, bytes: &[u8]) -> (tempfile::TempDir, std::path::PathBuf) {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join(name);
        std::fs::write(&path, bytes).unwrap();
        (directory, path)
    }

    #[test]
    fn an_empty_file_has_its_own_type_and_a_blank_name_is_binary() {
        let (_dir, path) = written("a.png", b"");
        assert_eq!(detect(&path), EMPTY_TYPE);
        assert_eq!(detect(Path::new("")), SENSIBLE_DEFAULT);
        assert_eq!(detect(Path::new("/nonexistent/a.png")), SENSIBLE_DEFAULT);
    }

    #[test]
    fn a_lying_extension_loses_to_the_contents() {
        let png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR\x00\x00\x00\x01";
        let (_a, lying) = written("evil.txt", png);
        let (_b, honest) = written("honest.png", png);
        assert_eq!(detect(&lying), "image/png");
        assert_eq!(detect(&honest), "image/png");
    }
}
