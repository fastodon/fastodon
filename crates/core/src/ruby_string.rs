/// Case pairs Rust's Unicode tables map but Ruby's do not: Ruby 4.0 leaves both letters of each
/// pair unchanged in `downcase` and `upcase`. `(uppercase, lowercase)`.
const CASE_PAIRS_RUBY_LACKS: [(char, char); 20] = [
    ('\u{A7DD}', '\u{0277}'),
    ('\u{A7E2}', '\u{027C}'),
    ('\u{AB6C}', '\u{AB4B}'),
    ('\u{AB6D}', '\u{AB4C}'),
    ('\u{1DF40}', '\u{1DF41}'),
    ('\u{1DF48}', '\u{1DF49}'),
    ('\u{1DF4A}', '\u{1DF4B}'),
    ('\u{1DF4D}', '\u{1DF4E}'),
    ('\u{1DF51}', '\u{1DF52}'),
    ('\u{1DF68}', '\u{1DF69}'),
    ('\u{1DF6A}', '\u{1DF6B}'),
    ('\u{1DF6C}', '\u{1DF6D}'),
    ('\u{1DF6E}', '\u{1DF6F}'),
    ('\u{1DF72}', '\u{1DF73}'),
    ('\u{1DF74}', '\u{1DF75}'),
    ('\u{1DF76}', '\u{1DF77}'),
    ('\u{1DF78}', '\u{1DF79}'),
    ('\u{1DF7A}', '\u{1DF7B}'),
    ('\u{1DF7C}', '\u{1DF7D}'),
    ('\u{1DF7E}', '\u{1DF7F}'),
];

/// `String#downcase` for one character.
pub fn downcase_char(c: char) -> impl Iterator<Item = char> {
    let unmapped = CASE_PAIRS_RUBY_LACKS.iter().any(|(upper, _)| *upper == c);
    let (mapped, kept) = if unmapped {
        (None, Some(c))
    } else {
        (Some(c.to_lowercase()), None)
    };
    mapped.into_iter().flatten().chain(kept)
}

/// `String#upcase` for one character.
pub fn upcase_char(c: char) -> impl Iterator<Item = char> {
    let unmapped = CASE_PAIRS_RUBY_LACKS.iter().any(|(_, lower)| *lower == c);
    let (mapped, kept) = if unmapped {
        (None, Some(c))
    } else {
        (Some(c.to_uppercase()), None)
    };
    mapped.into_iter().flatten().chain(kept)
}

pub fn downcase(s: &str) -> String {
    s.chars().flat_map(downcase_char).collect()
}

pub fn upcase(s: &str) -> String {
    s.chars().flat_map(upcase_char).collect()
}

const STRIP_CHARS: [char; 7] = ['\0', ' ', '\t', '\n', '\u{b}', '\u{c}', '\r'];

/// `String#split(separator)`: the fields between `separator`s, without the trailing empty ones.
pub fn split(s: &str, separator: char) -> Vec<&str> {
    without_trailing_empty(s.split(separator))
}

/// The fields of a split, without the trailing empty ones, as `String#split` returns them.
pub fn without_trailing_empty<'a>(fields: impl Iterator<Item = &'a str>) -> Vec<&'a str> {
    let mut fields: Vec<&str> = fields.collect();
    while fields.last() == Some(&"") {
        fields.pop();
    }
    fields
}

pub fn strip(s: &str) -> &str {
    s.trim_matches(STRIP_CHARS)
}

pub fn lstrip(s: &str) -> &str {
    s.trim_start_matches(STRIP_CHARS)
}

pub fn is_blank(s: &str) -> bool {
    s.chars().all(char::is_whitespace)
}

pub fn is_nil_or_blank(s: Option<&str>) -> bool {
    s.is_none_or(is_blank)
}

pub fn is_present(s: &str) -> bool {
    !is_blank(s)
}

pub fn presence<S: AsRef<str> + ?Sized>(s: Option<&S>) -> Option<&str> {
    s.map(AsRef::as_ref).filter(|s| is_present(s))
}

pub fn inspect(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    let mut chars = s.chars().peekable();
    while let Some(character) = chars.next() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            '\u{c}' => out.push_str("\\f"),
            '\u{b}' => out.push_str("\\v"),
            '\u{8}' => out.push_str("\\b"),
            '\u{7}' => out.push_str("\\a"),
            '\u{1b}' => out.push_str("\\e"),
            '#' => {
                if matches!(chars.peek(), Some('{') | Some('$') | Some('@')) {
                    out.push_str("\\#");
                } else {
                    out.push('#');
                }
            }
            _ if character.is_control() => {
                out.push_str(&format!("\\u{:04X}", character as u32));
            }
            _ => out.push(character),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::{downcase, upcase, CASE_PAIRS_RUBY_LACKS};

    #[test]
    fn no_final_sigma_context() {
        assert_eq!(downcase("ΟΔΟΣ"), "οδοσ");
        assert_eq!(downcase("ΣΟΣ"), "σοσ");
        assert_eq!(downcase("ΑΣ ΒΣ"), "ασ βσ");
        assert_ne!(downcase("ΟΔΟΣ"), "ΟΔΟΣ".to_lowercase());
    }

    #[test]
    fn full_multichar_mappings_still_apply() {
        assert_eq!(downcase("İ"), "i\u{307}");
        assert_eq!(downcase("ẞ"), "ß");
        assert_eq!(downcase("STRASSE"), "strasse");
    }

    #[test]
    fn the_case_pairs_ruby_lacks_stay_unchanged_both_ways() {
        for (upper, lower) in CASE_PAIRS_RUBY_LACKS {
            assert_eq!(downcase(&upper.to_string()), upper.to_string());
            assert_eq!(upcase(&lower.to_string()), lower.to_string());
        }
        assert_eq!(downcase("ÀB\u{130}"), "àbi\u{307}");
        assert_eq!(upcase("ß"), "SS");
    }

    #[test]
    fn upcase_full_mappings() {
        use super::upcase;
        assert_eq!(upcase("straße"), "STRASSE");
        assert_eq!(upcase("οδος"), "ΟΔΟΣ");
        assert_eq!(upcase("blank"), "BLANK");
    }
}
