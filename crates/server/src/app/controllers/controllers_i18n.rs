pub use mastodon_data::controllers_i18n_data::*;

pub fn t_with(locale: &str, key: &str, replacements: &[(&str, &str)]) -> String {
    crate::vendor::i18n::interpolate(t(locale, key), replacements)
}

pub fn t(locale: &str, key: &str) -> &'static str {
    CONTROLLER_TRANSLATIONS
        .iter()
        .find(|(candidate_locale, candidate_key, _)| {
            *candidate_locale == locale && *candidate_key == key
        })
        .or_else(|| {
            CONTROLLER_TRANSLATIONS
                .iter()
                .find(|(candidate_locale, candidate_key, _)| {
                    *candidate_locale == "en" && *candidate_key == key
                })
        })
        .map(|(_, _, text)| *text)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unknown_locale_falls_back_to_english() {
        assert_eq!(t("en", "invites.invalid"), "This invite is not valid");
        assert_eq!(t("zz", "invites.invalid"), t("en", "invites.invalid"));
        assert_eq!(t("en", "no.such.key"), "");
    }
}
