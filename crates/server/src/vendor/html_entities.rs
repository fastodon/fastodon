use std::collections::HashMap;
use std::sync::OnceLock;

fn table() -> &'static HashMap<&'static str, u32> {
    static TABLE: OnceLock<HashMap<&'static str, u32>> = OnceLock::new();

    TABLE.get_or_init(|| {
        crate::vendor::html_entities_data::HTML_ENTITIES
            .iter()
            .copied()
            .collect()
    })
}

fn key_length_bounds() -> (usize, usize) {
    static BOUNDS: OnceLock<(usize, usize)> = OnceLock::new();

    *BOUNDS.get_or_init(|| {
        let lengths = table().keys().map(|key| key.len());
        let min = lengths.clone().min().expect("the table is not empty");
        let max = lengths.max().expect("the table is not empty");

        (min, max)
    })
}

const REPLACEMENT_CHARACTER: char = '\u{FFFD}';

fn from_codepoint(codepoint: u32) -> char {
    char::from_u32(codepoint).unwrap_or(REPLACEMENT_CHARACTER)
}

fn is_name_tail(byte: u8) -> bool {
    byte.is_ascii_alphanumeric()
}

pub fn decode(source: &str) -> String {
    let (min_key, max_key) = key_length_bounds();
    let bytes = source.as_bytes();

    let mut out = String::with_capacity(source.len());
    let mut index = 0;

    while index < bytes.len() {
        if bytes[index] != b'&' {
            let start = index;
            index += 1;
            while index < bytes.len() && bytes[index] != b'&' {
                index += 1;
            }
            out.push_str(&source[start..index]);
            continue;
        }

        match decode_one(source, index, min_key, max_key) {
            Some((replacement, length)) => {
                out.push(replacement);
                index += length;
            }
            None => {
                out.push('&');
                index += 1;
            }
        }
    }

    out
}

fn decode_one(source: &str, start: usize, min_key: usize, max_key: usize) -> Option<(char, usize)> {
    let bytes = source.as_bytes();
    let after_amp = start + 1;

    let (codepoint, end) = if bytes.get(after_amp) == Some(&b'#') {
        let after_hash = after_amp + 1;

        if matches!(bytes.get(after_hash), Some(b'x' | b'X')) {
            let digits_start = after_hash + 1;
            let digits_end = scan(bytes, digits_start, 6, |b| b.is_ascii_hexdigit());

            if digits_end == digits_start {
                return None;
            }

            let value = u32::from_str_radix(&source[digits_start..digits_end], 16)
                .expect("at most six hex digits fit in u32");

            (value, digits_end)
        } else {
            let digits_end = scan(bytes, after_hash, 7, |b| b.is_ascii_digit());

            if digits_end == after_hash {
                return None;
            }

            let value: u32 = source[after_hash..digits_end]
                .parse()
                .expect("at most seven decimal digits fit in u32");

            (value, digits_end)
        }
    } else {
        let mut cursor = after_amp;
        if matches!(bytes.get(cursor), Some(b'b' | b'B')) && bytes.get(cursor + 1) == Some(&b'.') {
            cursor += 2;
        }

        if !bytes.get(cursor).is_some_and(|b| b.is_ascii_alphabetic()) {
            return None;
        }
        cursor += 1;

        let tail_end = scan(bytes, cursor, max_key - 1, is_name_tail);
        if tail_end - cursor < min_key - 1 {
            return None;
        }

        let name = &source[after_amp..tail_end];
        let codepoint = *table().get(name)?;

        (codepoint, tail_end)
    };

    let consumed = match bytes.get(end) {
        Some(b';') => end + 1 - start,
        Some(b'\n' | b'<') => end - start,
        _ => return None,
    };

    Some((from_codepoint(codepoint), consumed))
}

fn scan(bytes: &[u8], from: usize, limit: usize, accept: impl Fn(u8) -> bool) -> usize {
    let mut index = from;

    while index < bytes.len() && index - from < limit && accept(bytes[index]) {
        index += 1;
    }

    index
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tables_shape_is_what_makes_the_length_bounds_unobservable() {
        let (min_key, max_key) = key_length_bounds();

        for name in table().keys() {
            assert!(
                name.len() >= min_key && name.len() <= max_key,
                "{name:?} falls outside the derived bounds"
            );
            assert!(
                !name.starts_with(|c: char| c.is_ascii_digit()),
                "{name:?} begins with a digit, so the first-letter rule is now observable"
            );
        }
    }

    #[test]
    fn the_generated_table_matches_the_gems_shape() {
        assert_eq!(table().len(), 1016);
        assert_eq!(key_length_bounds(), (2, 8));
        assert_eq!(table().get("amp"), Some(&38));
        assert_eq!(table().get("b.alpha"), Some(&945));
        assert_eq!(table().get("AMP"), None);
    }

    #[test]
    fn a_newline_or_a_less_than_terminates_an_entity_without_a_semicolon() {
        assert_eq!(decode("&amp;"), "&");
        assert_eq!(decode("&amp\n"), "&\n");
        assert_eq!(decode("&amp<b>"), "&<b>");
        assert_eq!(decode("&amp"), "&amp");
        assert_eq!(decode("&amp "), "&amp ");
        assert_eq!(decode("&amp\r"), "&amp\r");
    }

    #[test]
    fn the_pattern_is_case_insensitive_but_the_table_is_not() {
        assert_eq!(decode("&AMP;"), "&AMP;");
        assert_eq!(decode("&Amp;"), "&Amp;");
        assert_eq!(decode("&#X41;"), "A");
        assert_eq!(decode("&#x41;"), "A");
    }

    #[test]
    fn decimal_and_hex_have_different_digit_budgets() {
        assert_eq!(decode("&#0000065;"), "A");
        assert_eq!(decode("&#00000065;"), "&#00000065;");
        assert_eq!(decode("&#x000041;"), "A");
        assert_eq!(decode("&#x0000041;"), "&#x0000041;");
    }

    #[test]
    fn decoding_is_a_single_pass() {
        assert_eq!(decode("&#38;amp;"), "&amp;");
    }

    #[test]
    fn the_b_prefix_is_part_of_the_name() {
        assert_eq!(decode("&b.alpha;"), "α");
        assert_eq!(decode("&b.notreal;"), "&b.notreal;");
    }

    #[test]
    fn invalid_codepoints_become_the_replacement_character() {
        for input in [
            "&#xD800;",
            "&#xDFFF;",
            "&#55296;",
            "&#57343;",
            "&#1114112;",
            "&#x110000;",
            "&#9999999;",
        ] {
            assert_eq!(decode(input), "\u{FFFD}", "{input}");
        }

        assert_eq!(decode("&#55295;"), "\u{D7FF}");
        assert_eq!(decode("&#57344;"), "\u{E000}");
        assert_eq!(decode("&#1114111;"), "\u{10FFFF}");
        assert_eq!(decode("before &#xD800; after"), "before \u{FFFD} after");
    }

    #[test]
    fn non_entities_pass_through_unchanged() {
        for input in ["", "plain text", "&", "&&", "&;", "&#;", "&#x;", "&#xg;"] {
            assert_eq!(decode(input), input, "{input}");
        }
    }

    #[test]
    fn multibyte_text_around_entities_survives() {
        assert_eq!(decode("é&amp;é"), "é&é");
        assert_eq!(decode("日本&lt;語"), "日本<語");
    }
}
