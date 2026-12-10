use unicode_normalization::UnicodeNormalization;

use crate::posix;

const NON_ASCII_CHARS: &str = "ÀÁÂÃÄÅàáâãäåĀāĂăĄąÇçĆćĈĉĊċČčÐðĎďĐđÈÉÊËèéêëĒēĔĕĖėĘęĚěĜĝĞğĠġĢģĤĥĦħÌÍÎÏìíîïĨĩĪīĬĭĮįİıĴĵĶķĸĹĺĻļĽľĿŀŁłÑñŃńŅņŇňŉŊŋÒÓÔÕÖØòóôõöøŌōŎŏŐőŔŕŖŗŘřŚśŜŝŞşŠšſŢţŤťŦŧÙÚÛÜùúûüŨũŪūŬŭŮůŰűŲųŴŵÝýÿŶŷŸŹźŻżŽž";

const EQUIVALENT_ASCII_CHARS: &str = "AAAAAAaaaaaaAaAaAaCcCcCcCcCcDdDdDdEEEEeeeeEeEeEeEeEeGgGgGgGgHhHhIIIIiiiiIiIiIiIiIiJjKkkLlLlLlLlLlNnNnNnNnnNnOOOOOOooooooOoOoOoRrRrRrSsSsSsSssTtTtTtUUUUuuuuUuUuUuUuUuUuWwYyyYyYZzZzZz";

pub const HASHTAG_SEPARATORS: &str = "_\u{00B7}\u{30FB}\u{200C}";

pub fn fold(str: &str) -> String {
    str.chars()
        .map(|c| match NON_ASCII_CHARS.chars().position(|n| n == c) {
            Some(index) => EQUIVALENT_ASCII_CHARS
                .chars()
                .nth(index)
                .expect("fold tables are the same length"),
            None => c,
        })
        .collect()
}

pub fn is_invalid_hashtag_char(c: char) -> bool {
    !(posix::is_alnum(c) || matches!(c, '\u{0E47}'..='\u{0E4E}') || HASHTAG_SEPARATORS.contains(c))
}

pub fn normalize(str: &str) -> String {
    let nfkc: String = str.nfkc().collect();
    let folded = fold(&crate::ruby_string::downcase(&nfkc));
    folded
        .chars()
        .filter(|&c| !is_invalid_hashtag_char(c))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    mod rspec_parity {
        use super::*;

        #[test]
        fn converts_full_width_latin_characters_into_basic_latin_characters() {
            assert_eq!(normalize("Ｓｙｎｔｈｗａｖｅ"), "synthwave");
        }

        #[test]
        fn converts_half_width_katakana_into_kana_characters() {
            assert_eq!(normalize("ｼｰｻｲﾄﾞﾗｲﾅｰ"), "シーサイドライナー");
        }

        #[test]
        fn converts_modified_latin_characters_into_basic_latin_characters() {
            assert_eq!(normalize("BLÅHAJ"), "blahaj");
        }

        #[test]
        fn strips_out_invalid_characters() {
            assert_eq!(normalize("#foo"), "foo");
        }

        #[test]
        fn keeps_valid_characters() {
            assert_eq!(normalize("a·b"), "a·b");
        }
    }

    #[test]
    fn greek_final_sigma_is_not_special_cased() {
        assert_eq!(normalize("ΟΔΟΣ"), "\u{3bf}\u{3b4}\u{3bf}\u{3c3}");
        assert_eq!(normalize("#ΟΔΟΣ"), "οδοσ");
        assert_ne!(normalize("ΟΔΟΣ"), "ΟΔΟΣ".to_lowercase());
    }

    #[test]
    fn folds_the_same_table_as_the_streaming_server() {
        assert_eq!(
            NON_ASCII_CHARS.chars().count(),
            EQUIVALENT_ASCII_CHARS.chars().count()
        );
        assert_eq!(fold("àéîõü"), "aeiou");
        assert_eq!(fold("Þjóð"), "Þjod");
    }

    #[test]
    fn matches_ruby_on_the_characters_the_two_implementations_dispute() {
        assert_eq!(normalize("a\u{30fb}b"), "a\u{30fb}b");

        assert_eq!(normalize("a\u{e47}b"), "a\u{e47}b");

        assert_eq!(normalize("\u{915}\u{93e}"), "\u{915}\u{93e}");
    }

    #[test]
    fn matches_ruby_where_the_two_implementations_agree() {
        assert_eq!(normalize("a\u{200c}b"), "a\u{200c}b");
        assert_eq!(normalize("a_b"), "a_b");
        assert_eq!(normalize("a\u{2160}b"), "aib");
        assert_eq!(normalize("a\u{2460}b"), "a1b");
    }

    #[test]
    fn nfkc_expansions_are_filtered_after_expanding() {
        assert_eq!(normalize("a\u{00BC}b"), "a14b");
    }
}
