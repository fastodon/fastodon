use std::fmt::Write;
use std::sync::OnceLock;

struct Class {
    ranges: &'static [(u32, u32)],
    class_body: OnceLock<String>,
}

impl Class {
    const fn new(ranges: &'static [(u32, u32)]) -> Self {
        Self {
            ranges,
            class_body: OnceLock::new(),
        }
    }

    fn body(&self) -> &str {
        self.class_body.get_or_init(|| {
            let mut body = String::with_capacity(self.ranges.len() * 16);

            for &(first, last) in self.ranges {
                if first == last {
                    write!(body, "\\u{{{first:x}}}").expect("writing to a string succeeds");
                } else {
                    write!(body, "\\u{{{first:x}}}-\\u{{{last:x}}}")
                        .expect("writing to a string succeeds");
                }
            }

            body
        })
    }

    fn contains(&self, character: char) -> bool {
        let point = character as u32;

        self.ranges
            .binary_search_by(|&(first, last)| {
                if point < first {
                    std::cmp::Ordering::Greater
                } else if point > last {
                    std::cmp::Ordering::Less
                } else {
                    std::cmp::Ordering::Equal
                }
            })
            .is_ok()
    }
}

macro_rules! posix_class {
    ($name:ident, $body:ident, $table:path) => {
        fn $name() -> &'static Class {
            static TABLE: Class = Class::new($table);
            &TABLE
        }

        pub fn $body(character: char) -> bool {
            $name().contains(character)
        }
    };
}

posix_class!(word, is_word, crate::posix_data::POSIX_WORD);
posix_class!(alpha, is_alpha, crate::posix_data::POSIX_ALPHA);
posix_class!(alnum, is_alnum, crate::posix_data::POSIX_ALNUM);

pub fn word_class() -> &'static str {
    word().body()
}

pub fn alpha_class() -> &'static str {
    alpha().body()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tables_are_sorted_and_disjoint() {
        for class in [word(), alpha(), alnum()] {
            assert!(class.ranges.len() > 700);

            for pair in class.ranges.windows(2) {
                assert!(
                    pair[0].1 < pair[1].0,
                    "ranges {:?} and {:?} touch or overlap",
                    pair[0],
                    pair[1]
                );
            }
        }
    }

    #[test]
    fn the_classes_are_not_their_rust_lookalikes() {
        for character in ['\u{200c}', '\u{200d}', 'Ⅰ', 'ᛮ'] {
            assert!(is_word(character), "{character:?} is a word character");
        }

        for character in ['²', '³', '¹', '¼', '½', '¾'] {
            assert!(!is_alnum(character), "{character:?} is not alnum in Ruby");
            assert!(character.is_alphanumeric(), "...but Rust thinks it is");
        }

        assert!(is_word('_') && !is_alpha('_') && !is_alnum('_'));
        assert!(is_word('5') && is_alnum('5') && !is_alpha('5'));
    }

    #[test]
    fn the_class_body_round_trips_through_the_regex_crate() {
        let pattern = regex::Regex::new(&format!("^[{}]$", word_class()))
            .expect("the generated class body compiles");

        for character in ['a', '_', '5', '\u{200c}', 'Ⅰ', '日'] {
            assert!(pattern.is_match(&character.to_string()), "{character:?}");
            assert!(is_word(character));
        }

        for character in ['-', ' ', '.', '·'] {
            assert!(!pattern.is_match(&character.to_string()), "{character:?}");
            assert!(!is_word(character));
        }
    }
}
