pub use mastodon_data::web_notification_i18n_data::*;

const NAME: &str = "__WEB_PUSH_NAME__";

pub fn locale_available(locale: &str) -> bool {
    SUBJECTS
        .iter()
        .any(|(candidate_locale, _, _)| *candidate_locale == locale)
}

pub fn subject(locale: &str, notification_type: &str, name: &str) -> String {
    SUBJECTS
        .iter()
        .find(|(candidate_locale, candidate_type, _)| {
            *candidate_locale == locale && *candidate_type == notification_type
        })
        .or_else(|| {
            SUBJECTS
                .iter()
                .find(|(candidate_locale, candidate_type, _)| {
                    *candidate_locale == "en" && *candidate_type == notification_type
                })
        })
        .map(|(_, _, template)| template.replace(NAME, name))
        .unwrap_or_else(|| {
            format!("Translation missing: {locale}.notification_mailer.{notification_type}.subject")
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_is_complete_and_unique() {
        let locales = SUBJECTS
            .iter()
            .map(|(locale, _, _)| *locale)
            .collect::<std::collections::BTreeSet<_>>();
        assert!(locales.len() > 90);
        assert_eq!(SUBJECTS.len(), locales.len() * 17);
        let keys = SUBJECTS
            .iter()
            .map(|(locale, kind, _)| (*locale, *kind))
            .collect::<std::collections::BTreeSet<_>>();
        assert_eq!(keys.len(), SUBJECTS.len());
    }
}
