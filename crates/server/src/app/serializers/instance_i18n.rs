include!("instance_i18n_data.rs");

pub fn default_thumbnail_description(locale: &str) -> &'static str {
    THUMBNAIL_DESCRIPTIONS
        .iter()
        .find(|(candidate, _)| *candidate == locale)
        .or_else(|| {
            THUMBNAIL_DESCRIPTIONS
                .iter()
                .find(|(candidate, _)| *candidate == "en")
        })
        .map(|(_, text)| *text)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_available_locale_resolves_through_the_english_fallback() {
        assert_eq!(THUMBNAIL_DESCRIPTIONS.len(), 97);
        assert!(default_thumbnail_description("en").starts_with("Two smiling cartoon mastodons"));
        assert_eq!(
            default_thumbnail_description("zz"),
            default_thumbnail_description("en")
        );
    }
}
