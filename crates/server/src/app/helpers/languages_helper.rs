use crate::vendor::ruby_string::is_blank;
use std::sync::OnceLock;

use crate::app::lib::hashtag_normalizer::fold;

pub fn supported_locales() -> &'static [(String, (String, String))] {
    static TABLE: OnceLock<Vec<(String, (String, String))>> = OnceLock::new();
    TABLE.get_or_init(|| {
        super::languages_data::SUPPORTED_LOCALES
            .iter()
            .map(|&(code, standard, native)| {
                (code.to_owned(), (standard.to_owned(), native.to_owned()))
            })
            .collect()
    })
}

pub fn supported_locale_keys() -> &'static [&'static str] {
    static KEYS: OnceLock<Vec<&'static str>> = OnceLock::new();
    KEYS.get_or_init(|| {
        super::languages_data::SUPPORTED_LOCALES
            .iter()
            .map(|&(code, _, _)| code)
            .collect()
    })
}

pub fn regional_locale_names() -> &'static [(String, String)] {
    static TABLE: OnceLock<Vec<(String, String)>> = OnceLock::new();
    TABLE.get_or_init(|| {
        super::languages_data::REGIONAL_LOCALE_NAMES
            .iter()
            .map(|&(code, name)| (code.to_owned(), name.to_owned()))
            .collect()
    })
}

fn supported_locale(locale: &str) -> Option<&'static (String, String)> {
    supported_locales()
        .iter()
        .find_map(|(code, names)| (code == locale).then_some(names))
}

fn regional_locale_name(locale: &str) -> Option<&'static String> {
    regional_locale_names()
        .iter()
        .find_map(|(code, name)| (code == locale).then_some(name))
}

pub fn valid_locale(locale: Option<&str>) -> bool {
    locale.is_some_and(|locale| !is_blank(locale) && supported_locale(locale).is_some())
}

pub fn valid_locale_or_nil(str: Option<&str>) -> Option<String> {
    let str = str?;
    if is_blank(str) {
        return None;
    }
    if valid_locale(Some(str)) {
        return Some(str.to_string());
    }
    let code = str.split(['_', '-']).next().unwrap_or("");
    if valid_locale(Some(code)) {
        Some(code.to_string())
    } else {
        None
    }
}

pub fn valid_locale_cascade<'a>(arr: impl IntoIterator<Item = Option<&'a str>>) -> Option<String> {
    arr.into_iter().find_map(valid_locale_or_nil)
}

pub fn native_locale_name(locale: Option<&str>, generic_none: &str) -> String {
    let Some(locale) = locale else {
        return generic_none.to_string();
    };
    if is_blank(locale) || locale == "und" {
        generic_none.to_string()
    } else if let Some((_, native)) = supported_locale(locale) {
        native.clone()
    } else if let Some(regional) = regional_locale_name(locale) {
        regional.clone()
    } else {
        locale.to_string()
    }
}

pub fn standard_locale_name(locale: Option<&str>, generic_none: &str) -> String {
    let Some(locale) = locale else {
        return generic_none.to_string();
    };
    if is_blank(locale) {
        generic_none.to_string()
    } else if let Some((standard, _)) = supported_locale(locale) {
        standard.clone()
    } else if let Some(regional) = regional_locale_name(locale) {
        regional.clone()
    } else {
        locale.to_string()
    }
}

pub fn locale_name_for_sorting(locale: &str) -> String {
    if let Some((_, native)) = supported_locale(locale) {
        crate::vendor::ruby_string::downcase(&fold(native))
    } else if let Some(regional) = regional_locale_name(locale) {
        crate::vendor::ruby_string::downcase(&fold(regional))
    } else {
        locale.to_string()
    }
}

pub fn sorted_locale_keys<'a>(keys: &[&'a str]) -> Vec<&'a str> {
    let mut decorated: Vec<(String, &'a str)> = keys
        .iter()
        .map(|&k| (locale_name_for_sorting(k), k))
        .collect();
    decorated.sort_by(|a, b| a.0.cmp(&b.0));
    decorated.into_iter().map(|(_, k)| k).collect()
}

pub fn available_locale_or_nil(locale_name: Option<&str>, available: &[&str]) -> Option<String> {
    let locale_name = locale_name?;
    if !is_blank(locale_name) && available.contains(&locale_name) {
        Some(locale_name.to_string())
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables_loaded_from_source() {
        assert_eq!(supported_locales().len(), 214);
        assert_eq!(regional_locale_names().len(), 7);
        assert_eq!(supported_locale("en").unwrap().0, "English");
        assert_eq!(supported_locale("en").unwrap().1, "English");
        assert_eq!(regional_locale_name("en-GB").unwrap(), "English (British)");
        assert_eq!(supported_locales().first().unwrap().0, "aa");
        assert_eq!(supported_locales().last().unwrap().0, "nan-TW");
    }

    #[test]
    fn region_is_stripped_only_from_the_head() {
        assert_eq!(valid_locale_or_nil(Some("en-US")).as_deref(), Some("en"));
        assert_eq!(valid_locale_or_nil(Some("en-")).as_deref(), Some("en"));
        assert_eq!(valid_locale_or_nil(Some("-en")), None);
        assert_eq!(valid_locale_or_nil(Some("EN-US")), None);
    }

    #[test]
    fn und_is_special_for_native_but_not_standard() {
        assert_eq!(native_locale_name(Some("und"), "None"), "None");
        assert_eq!(standard_locale_name(Some("und"), "None"), "und");
        assert_eq!(native_locale_name(None, "None"), "None");
        assert_eq!(standard_locale_name(None, "None"), "None");
    }
}
