use std::sync::OnceLock;

use fancy_regex::Regex as FancyRegex;

pub use mastodon_data::active_model_i18n_data::*;

use crate::app::lib::activitypub::underscore;
use crate::app::lib::activitypub_data::ACRONYMS;
use crate::vendor::ruby_string::{downcase, lstrip};

/// `ActiveSupport::Inflector#humanize`; Mastodon defines no `human` rules.
pub fn humanize(word: &str) -> String {
    let mut result = lstrip(&word.replace('_', " ")).to_owned();
    if word.ends_with("_id") {
        if let Some(trimmed) = result.strip_suffix(" id") {
            result = trimmed.to_owned();
        }
    }

    // `gsub!(/([[[:alpha:]]\d]+)/i) { acronyms[match.downcase] || match.downcase }`; `\d` is ASCII.
    let mut humanized = String::with_capacity(result.len());
    let mut run = String::new();
    for character in result.chars() {
        if character.is_alphabetic() || character.is_ascii_digit() {
            run.push(character);
        } else {
            push_run(&mut humanized, &run);
            run.clear();
            humanized.push(character);
        }
    }
    push_run(&mut humanized, &run);

    // `sub!(/\A[[:alpha:]]/) { |match| match.upcase! }`
    let mut characters = humanized.chars();
    match characters.next() {
        Some(first) if first.is_alphabetic() => first.to_uppercase().chain(characters).collect(),
        _ => humanized,
    }
}

fn push_run(into: &mut String, run: &str) {
    if run.is_empty() {
        return;
    }
    // `String#downcase` maps each character on its own: no final sigma.
    let lowered = downcase(run);
    match ACRONYMS.iter().find(|(candidate, _)| *candidate == lowered) {
        Some((_, acronym)) => into.push_str(acronym),
        None => into.push_str(&lowered),
    }
}

/// `ActiveSupport::Inflector#titleize`: `humanize(underscore(word))` with each word's first
/// lowercase letter capitalized, `/\b(?<!\w['’`()])\p{Lower}/`.
pub fn titleize(word: &str) -> String {
    static WORD_START: OnceLock<FancyRegex> = OnceLock::new();
    let word_start = WORD_START.get_or_init(|| {
        FancyRegex::new(r"\b(?<!\w['’`()])\p{Lowercase}").expect("the titleize regex is valid")
    });
    word_start
        .replace_all(
            &humanize(&underscore(word)),
            |caps: &fancy_regex::Captures<'_, str>| {
                caps[0].chars().map(capitalize).collect::<String>()
            },
        )
        .into_owned()
}

/// `String#capitalize` of one lowercase letter: its titlecase mapping, which differs from the
/// uppercase one for these.
fn capitalize(character: char) -> String {
    let titlecase: &[char] = match character {
        'ß' => &['S', 's'],
        'ǆ' => &['ǅ'],
        'ǉ' => &['ǈ'],
        'ǌ' => &['ǋ'],
        'ǳ' => &['ǲ'],
        'ﬀ' => &['F', 'f'],
        'ﬁ' => &['F', 'i'],
        'ﬂ' => &['F', 'l'],
        'ﬃ' => &['F', 'f', 'i'],
        'ﬄ' => &['F', 'f', 'l'],
        'ﬅ' | 'ﬆ' => &['S', 't'],
        'և' => &['Ե', 'ւ'],
        'ﬓ' => &['Մ', 'ն'],
        'ﬔ' => &['Մ', 'ե'],
        'ﬕ' => &['Մ', 'ի'],
        'ﬖ' => &['Վ', 'ն'],
        'ﬗ' => &['Մ', 'խ'],
        // Greek letters with ypogegrammeni keep it as a combining mark.
        '\u{1FB3}' => &['\u{1FBC}'],
        '\u{1FC3}' => &['\u{1FCC}'],
        '\u{1FF3}' => &['\u{1FFC}'],
        '\u{1FB2}' => &['\u{1FBA}', '\u{345}'],
        '\u{1FB4}' => &['\u{386}', '\u{345}'],
        '\u{1FB7}' => &['\u{391}', '\u{342}', '\u{345}'],
        '\u{1FC2}' => &['\u{1FCA}', '\u{345}'],
        '\u{1FC4}' => &['\u{389}', '\u{345}'],
        '\u{1FC7}' => &['\u{397}', '\u{342}', '\u{345}'],
        '\u{1FF2}' => &['\u{1FFA}', '\u{345}'],
        '\u{1FF4}' => &['\u{38F}', '\u{345}'],
        '\u{1FF7}' => &['\u{3A9}', '\u{342}', '\u{345}'],
        '\u{1F80}'..='\u{1F87}' | '\u{1F90}'..='\u{1F97}' | '\u{1FA0}'..='\u{1FA7}' => {
            return char::from_u32(character as u32 + 8)
                .map(String::from)
                .unwrap_or_default();
        }
        // Georgian Mkhedruli is its own titlecase.
        '\u{10D0}'..='\u{10FA}' | '\u{10FD}'..='\u{10FF}' => return character.to_string(),
        _ => return character.to_uppercase().collect(),
    };
    titlecase.iter().collect()
}

pub fn lookup(locale: &str, key: &str) -> Option<&'static str> {
    let find = |locale: &str| ACTIVE_MODEL_TRANSLATIONS.get(locale, key);
    find(locale).or_else(|| find("en"))
}

fn lookup_counted(locale: &str, key: &str, count: Option<i64>) -> Option<&'static str> {
    match count {
        Some(count) => {
            let category = crate::vendor::i18n_pluralization::key(locale, count);
            lookup(locale, &format!("{key}.{category}"))
                .or_else(|| lookup(locale, &format!("{key}.other")))
                .or_else(|| lookup(locale, key))
        }
        None => lookup(locale, key),
    }
}

pub fn translate(
    locale: &str,
    key: &str,
    replacements: &[(&str, String)],
    count: Option<i64>,
) -> String {
    lookup_counted(locale, key, count)
        .map(|template| crate::vendor::i18n::interpolate(template, replacements))
        .unwrap_or_default()
}

fn attribute_parts(attribute: &str) -> (Option<String>, String) {
    match attribute.rsplit_once('.') {
        Some((namespace, name)) => (Some(namespace.replace('.', "/")), name.to_owned()),
        None => (None, attribute.to_owned()),
    }
}

pub fn human_attribute_name(locale: &str, model: &str, attribute: &str) -> String {
    human_attribute_name_with(locale, model, attribute, None)
}

pub fn human_attribute_name_with(
    locale: &str,
    model: &str,
    attribute: &str,
    default: Option<&str>,
) -> String {
    let mut candidates: Vec<String> = Vec::new();
    match attribute.rsplit_once('.') {
        Some((namespace, name)) => {
            let namespace = namespace.replace('.', "/");
            let (key, separator) = if name.is_empty() {
                (namespace.clone(), ".")
            } else {
                (format!("{namespace}.{name}"), "/")
            };
            candidates.push(format!("activerecord.attributes.{model}{separator}{key}"));
            candidates.push(format!("activerecord.attributes.{key}"));
            candidates.push(format!("attributes.{key}"));
        }
        None => {
            candidates.push(format!("activerecord.attributes.{model}.{attribute}"));
        }
    }
    candidates.push(format!("attributes.{attribute}"));

    for candidate in &candidates {
        if let Some(text) = lookup(locale, candidate) {
            return text.to_owned();
        }
    }
    match default {
        Some(default) => default.to_owned(),
        None => humanize(attribute),
    }
}

pub fn message(
    locale: &str,
    model: &str,
    attribute: &str,
    kind: &str,
    replacements: &[(&str, String)],
    count: Option<i64>,
) -> String {
    let candidates = [
        format!("activerecord.errors.models.{model}.attributes.{attribute}.{kind}"),
        format!("activerecord.errors.models.{model}.{kind}"),
        format!("activerecord.errors.messages.{kind}"),
        format!("errors.attributes.{attribute}.{kind}"),
        format!("errors.messages.{kind}"),
    ];

    let mut replacements = replacements.to_vec();
    if !replacements.iter().any(|(name, _)| *name == "attribute") {
        replacements.push(("attribute", human_attribute_name(locale, model, attribute)));
    }
    if let Some(count) = count {
        if !replacements.iter().any(|(name, _)| *name == "count") {
            replacements.push(("count", count.to_string()));
        }
    }

    for candidate in &candidates {
        if let Some(template) = lookup_counted(locale, candidate, count) {
            return crate::vendor::i18n::interpolate(template, &replacements);
        }
    }
    kind.to_owned()
}

pub fn full_message(locale: &str, model: &str, attribute: &str, message: &str) -> String {
    if attribute == "base" {
        return message.to_owned();
    }

    let (namespace, name) = attribute_parts(attribute);
    let scope = "activerecord.errors.models";
    let candidates = match namespace.as_deref() {
        Some(namespace) => vec![
            format!("{scope}.{model}/{namespace}.attributes.{name}.format"),
            format!("{scope}.{model}/{namespace}.format"),
            "errors.format".to_owned(),
        ],
        None => vec![
            format!("{scope}.{model}.attributes.{name}.format"),
            format!("{scope}.{model}.format"),
            "errors.format".to_owned(),
        ],
    };

    let default = humanize(
        &attribute
            .strip_suffix(".base")
            .unwrap_or(attribute)
            .replace('.', "_"),
    );
    let attribute_name = human_attribute_name_with(locale, model, attribute, Some(&default));
    let replacements = [
        ("attribute", attribute_name),
        ("message", message.to_owned()),
    ];

    for candidate in &candidates {
        if let Some(template) = lookup(locale, candidate) {
            return crate::vendor::i18n::interpolate(template, &replacements);
        }
    }
    crate::vendor::i18n::interpolate("%{attribute} %{message}", &replacements)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acronyms_survive_humanization() {
        assert_eq!(humanize("url"), "URL");
        assert_eq!(humanize("display_name"), "Display name");
        assert_eq!(humanize("account_id"), "Account");
        assert_eq!(humanize("inbox_url"), "Inbox URL");
        assert_eq!(humanize("account.username"), "Account.username");
    }

    #[test]
    fn generic_messages_come_from_the_rails_i18n_tables() {
        assert_eq!(
            message("en", "account", "username", "blank", &[], None),
            "can't be blank"
        );
        assert_eq!(
            message("fr", "account", "username", "blank", &[], None),
            "doit être rempli(e)"
        );
        assert_eq!(
            message("fr", "account", "username", "taken", &[], None),
            "est déjà utilisé(e)"
        );
    }

    #[test]
    fn mastodon_overrides_beat_the_generic_message() {
        assert_eq!(
            message("en", "account", "username", "invalid", &[], None),
            "must contain only letters, numbers and underscores"
        );
        assert_eq!(
            message("en", "account", "note", "invalid", &[], None),
            "is invalid"
        );
        assert_eq!(
            message("de", "account", "username", "reserved", &[], None),
            "ist bereits vergeben"
        );
        assert_eq!(
            message("de", "account", "username", "exclusion", &[], None),
            "ist nicht verfügbar"
        );
    }

    #[test]
    fn plural_messages_follow_the_locale_rule() {
        assert_eq!(
            message("en", "account", "note", "too_long", &[], Some(500)),
            "is too long (maximum is 500 characters)"
        );
        assert_eq!(
            message("en", "account", "note", "too_long", &[], Some(1)),
            "is too long (maximum is 1 character)"
        );
        assert_eq!(
            message("fr", "account", "note", "too_long", &[], Some(500)),
            "est trop long (pas plus de 500 caractères)"
        );
    }

    #[test]
    fn full_messages_use_the_locale_format_and_attribute_name() {
        assert_eq!(
            full_message("en", "account", "display_name", "can't be blank"),
            "Display name can't be blank"
        );
        assert_eq!(
            full_message("en", "user", "email", "can't be blank"),
            "E-mail address can't be blank"
        );
        assert_eq!(
            full_message("en", "user", "account.username", "can't be blank"),
            "Username can't be blank"
        );
        assert_eq!(
            full_message("en", "custom_filter", "keywords.keyword", "can't be blank"),
            "Keywords keyword can't be blank"
        );
        assert_eq!(
            human_attribute_name("en", "custom_filter", "keywords.keyword"),
            "Keywords.keyword"
        );
    }
}
