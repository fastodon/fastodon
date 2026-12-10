use super::attachment::Style;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Correction {
    pub file_name: String,
    pub content_type: String,
}

pub fn correct(
    file_name: &str,
    content_type: &str,
    style_name: &str,
    style: &Style,
) -> Option<Correction> {
    let format = style.format.as_deref()?;
    if style_name != "original" || extension(file_name) == format {
        return None;
    }

    let stem = file_name
        .strip_suffix(&format!(".{}", extension(file_name)))
        .unwrap_or(file_name);
    Some(Correction {
        file_name: format!("{stem}.{format}"),
        content_type: style
            .content_type
            .clone()
            .unwrap_or_else(|| content_type.to_owned()),
    })
}

fn extension(file_name: &str) -> &str {
    let base = file_name.rsplit(['/', '\\']).next().unwrap_or(file_name);
    base.rsplit_once('.')
        .filter(|(stem, _)| !stem.is_empty())
        .map(|(_, extension)| extension)
        .unwrap_or("")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_differently_formatted_original_changes_attachment_metadata() {
        let style = Style {
            format: Some("jpeg".to_owned()),
            content_type: Some("image/jpeg".to_owned()),
            ..Style::default()
        };
        assert_eq!(
            correct("photo.png", "image/png", "original", &style),
            Some(Correction {
                file_name: "photo.jpeg".to_owned(),
                content_type: "image/jpeg".to_owned(),
            })
        );
        assert_eq!(correct("photo.jpeg", "image/png", "original", &style), None);
        assert_eq!(correct("photo.png", "image/png", "small", &style), None);
        assert_eq!(
            correct("photo", "image/png", "original", &style)
                .unwrap()
                .file_name,
            "photo.jpeg"
        );
        assert_eq!(
            correct(
                "photo.png",
                "image/png",
                "original",
                &Style {
                    format: Some("jpeg".to_owned()),
                    ..Style::default()
                }
            )
            .unwrap()
            .content_type,
            "image/png"
        );
    }
}
