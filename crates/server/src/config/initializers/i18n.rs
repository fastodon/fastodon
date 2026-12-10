use crate::config::env::{self, Env};

pub const AVAILABLE_LOCALES: [&str; 97] = [
    "af", "an", "ar", "ast", "be", "bg", "bn", "br", "bs", "ca", "ckb", "co", "cs", "cy", "da",
    "de", "el", "en", "en-GB", "eo", "es", "es-AR", "es-MX", "et", "eu", "fa", "fi", "fo", "fr",
    "fr-CA", "fy", "ga", "gd", "gl", "he", "hi", "hr", "hu", "hy", "ia", "id", "ie", "ig", "io",
    "is", "it", "ja", "ka", "kab", "kk", "kn", "ko", "ku", "kw", "la", "lt", "lv", "mk", "ml",
    "mr", "ms", "my", "nan-TW", "nl", "nn", "no", "oc", "pa", "pl", "pt-BR", "pt-PT", "ro", "ru",
    "sa", "sc", "sco", "si", "sk", "sl", "sq", "sr", "sr-Latn", "sv", "szl", "ta", "te", "th",
    "tr", "tt", "ug", "uk", "ur", "vi", "zgh", "zh-CN", "zh-HK", "zh-TW",
];

pub const FALLBACK_LOCALE: &str = "en";

pub fn default_locale(env: &Env) -> &'static str {
    env::get(env, "DEFAULT_LOCALE")
        .and_then(|wanted| {
            AVAILABLE_LOCALES
                .iter()
                .find(|locale| **locale == wanted)
                .copied()
        })
        .unwrap_or(FALLBACK_LOCALE)
}

pub fn default_locale_from_process() -> &'static str {
    default_locale(env::process())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_locale_list_is_the_one_the_initializer_declares() {
        assert_eq!(AVAILABLE_LOCALES.len(), 97);
        assert_eq!(AVAILABLE_LOCALES[0], "af");
        assert_eq!(AVAILABLE_LOCALES[AVAILABLE_LOCALES.len() - 1], "zh-TW");
        assert!(AVAILABLE_LOCALES.contains(&"nan-TW"));
        assert!(AVAILABLE_LOCALES.contains(&"sr-Latn"));
    }

    use crate::config::env::from_pairs as env;

    #[test]
    fn an_unavailable_default_locale_falls_back_to_english() {
        assert_eq!(default_locale(&env(&[("DEFAULT_LOCALE", "de")])), "de");
        assert_eq!(
            default_locale(&env(&[("DEFAULT_LOCALE", "zh-TW")])),
            "zh-TW"
        );
        assert_eq!(default_locale(&env(&[("DEFAULT_LOCALE", "klingon")])), "en");
        assert_eq!(default_locale(&env(&[])), "en");
    }
}
