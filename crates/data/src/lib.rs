use std::sync::OnceLock;

pub type PluralEntry = (&'static str, &'static str, &'static str);
pub type PluralTable = &'static [(&'static str, &'static [PluralEntry])];

/// Strings stored back to back in one text, each found by the offset where it ends. A
/// `&[&str]` spends 16 bytes on each string's pointer and length, plus a relocation for the
/// pointer (24 bytes in an ELF PIE); this spends 4.
#[derive(Debug, Clone, Copy)]
pub struct PackedStrs {
    pub text: &'static str,
    pub ends: &'static [u32],
}

impl PackedStrs {
    pub fn get(&self, index: usize) -> Option<&'static str> {
        let end = *self.ends.get(index)? as usize;
        let start = match index {
            0 => 0,
            _ => self.ends[index - 1] as usize,
        };
        self.text.get(start..end)
    }

    pub fn len(&self) -> usize {
        self.ends.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ends.is_empty()
    }

    /// The index of the first string not less than `needle`, when the strings are sorted in
    /// byte order.
    pub fn lower_bound(&self, needle: &str) -> usize {
        let (mut low, mut high) = (0, self.len());
        while low < high {
            let middle = low + (high - low) / 2;
            match self.get(middle) {
                Some(candidate) if candidate < needle => low = middle + 1,
                _ => high = middle,
            }
        }
        low
    }

    /// The index of `needle`, when the strings are sorted in byte order.
    pub fn position(&self, needle: &str) -> Option<u32> {
        let index = self.lower_bound(needle);
        (self.get(index)? == needle)
            .then(|| u32::try_from(index).ok())
            .flatten()
    }
}

/// Translations by locale, each locale's (key, value) pairs deflated on their own and inflated the
/// first time that locale is looked up: a process holds only the locales it serves, and the binary
/// carries about a third of the text.
#[derive(Debug, Clone, Copy)]
pub struct DeflatedTable {
    /// Sorted in byte order.
    pub keys: PackedStrs,
    /// Sorted by locale. A block is the raw deflate of the pair count, the key indices in
    /// ascending order and the values' end offsets (all `u32` little-endian), then the values.
    pub locales: &'static [(&'static str, &'static [u8])],
    /// The inflated blocks, one per locale in the same order.
    pub inflated: &'static [OnceLock<LocaleBlock>],
}

impl DeflatedTable {
    pub fn get(&self, locale: &str, key: &str) -> Option<&'static str> {
        self.get_index(locale, self.keys.position(key)?)
    }

    /// The value of the key at `key` in `keys`.
    pub fn get_index(&self, locale: &str, key: u32) -> Option<&'static str> {
        let index = self
            .locales
            .binary_search_by(|entry| entry.0.cmp(locale))
            .ok()?;
        let block: &'static OnceLock<LocaleBlock> = &self.inflated[index];
        block
            .get_or_init(|| LocaleBlock::inflate(self.locales[index].1))
            .get(key)
    }
}

/// One locale of a `DeflatedTable`, inflated.
#[derive(Debug)]
pub struct LocaleBlock {
    keys: Box<[u32]>,
    ends: Box<[u32]>,
    text: Box<str>,
}

impl LocaleBlock {
    fn inflate(deflated: &[u8]) -> Self {
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut flate2::read::DeflateDecoder::new(deflated), &mut bytes)
            .expect("a generated translation block inflates");
        let word =
            |index: usize| u32::from_le_bytes(bytes[index * 4..index * 4 + 4].try_into().unwrap());
        let count = word(0) as usize;
        let keys = (0..count).map(|index| word(1 + index)).collect();
        let ends = (0..count).map(|index| word(1 + count + index)).collect();
        let text = String::from_utf8(bytes[(1 + 2 * count) * 4..].to_vec())
            .expect("a generated translation block is UTF-8");
        Self {
            keys,
            ends,
            text: text.into_boxed_str(),
        }
    }

    fn get(&self, key: u32) -> Option<&str> {
        let index = self.keys.binary_search(&key).ok()?;
        let start = match index {
            0 => 0,
            _ => self.ends[index - 1] as usize,
        };
        self.text.get(start..self.ends[index] as usize)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    static STRS: PackedStrs = PackedStrs {
        text: "abcdé",
        ends: &[0, 1, 3, 6],
    };

    #[test]
    fn packed_strings_are_cut_at_their_ends() {
        assert_eq!(STRS.len(), 4);
        assert_eq!(STRS.get(0), Some(""));
        assert_eq!(STRS.get(1), Some("a"));
        assert_eq!(STRS.get(2), Some("bc"));
        assert_eq!(STRS.get(3), Some("dé"));
        assert_eq!(STRS.get(4), None);
        assert_eq!(STRS.position(""), Some(0));
        assert_eq!(STRS.position("bc"), Some(2));
        assert_eq!(STRS.position("dé"), Some(3));
        assert_eq!(STRS.position("b"), None);
        assert_eq!(STRS.position("z"), None);
    }

    #[test]
    fn packed_strings_bound_a_prefix() {
        assert_eq!(STRS.lower_bound(""), 0);
        assert_eq!(STRS.lower_bound("b"), 2);
        assert_eq!(STRS.lower_bound("bc"), 2);
        assert_eq!(STRS.lower_bound("c"), 3);
        assert_eq!(STRS.lower_bound("z"), 4);
    }

    /// A block as the generator writes it (`packed_strs.rb`): `(key index, value)` pairs.
    fn deflated_block(pairs: &[(u32, &str)]) -> &'static [u8] {
        let mut block = Vec::new();
        block.extend((pairs.len() as u32).to_le_bytes());
        for (key, _) in pairs {
            block.extend(key.to_le_bytes());
        }
        let mut end = 0;
        for (_, value) in pairs {
            end += value.len() as u32;
            block.extend(end.to_le_bytes());
        }
        for (_, value) in pairs {
            block.extend(value.as_bytes());
        }
        let mut encoder =
            flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::best());
        std::io::Write::write_all(&mut encoder, &block).unwrap();
        Box::leak(encoder.finish().unwrap().into_boxed_slice())
    }

    #[test]
    fn a_deflated_table_inflates_a_locale_when_it_is_first_looked_up() {
        static INFLATED: [OnceLock<LocaleBlock>; 2] = [const { OnceLock::new() }; 2];
        let table = DeflatedTable {
            keys: PackedStrs {
                text: "a.ba.cz",
                ends: &[3, 6, 7],
            },
            locales: Box::leak(Box::new([
                ("de", deflated_block(&[(1, "Zwei")])),
                ("en", deflated_block(&[(0, "One"), (1, "Two"), (2, "")])),
            ])),
            inflated: &INFLATED,
        };
        assert_eq!(table.get("en", "a.b"), Some("One"));
        assert!(
            INFLATED[0].get().is_none(),
            "de is not inflated before its first lookup"
        );
        assert_eq!(table.get("en", "z"), Some(""));
        assert_eq!(table.get("de", "a.c"), Some("Zwei"));
        assert_eq!(table.get_index("de", 1), Some("Zwei"));
        assert_eq!(table.get("de", "a.b"), None);
        assert_eq!(table.get("fr", "a.b"), None);
        assert_eq!(table.get("en", "a"), None);
    }

    #[test]
    fn every_generated_locale_inflates() {
        let tables = [
            &views_i18n_data::VIEW_TRANSLATIONS,
            &views_i18n_data::VIEW_PLURAL_TRANSLATIONS,
            &views_i18n_data::VIEW_SUBTREES,
            &simple_form_i18n_data::SIMPLE_FORM_TRANSLATIONS,
            &active_model_i18n_data::ACTIVE_MODEL_TRANSLATIONS,
        ];
        for table in tables {
            for (locale, _) in table.locales {
                table.get_index(locale, 0);
            }
            assert!(table.inflated.iter().all(|cell| cell.get().is_some()));
        }

        let views = &views_i18n_data::VIEW_TRANSLATIONS;
        assert_eq!(views.get("en", "about.title"), Some("About"));
        assert_eq!(views.get("de", "about.title"), Some("Über"));
        assert_eq!(views.get("ja", "about.title"), Some("このサーバーについて"));
        // Japanese resolves this key to the English text, which the table leaves to the `en` lookup.
        assert_eq!(views.get("ja", "about.hosted_on"), None);
        assert_eq!(
            views.get("en", "about.hosted_on"),
            Some("Mastodon hosted on %{domain}")
        );
        assert_eq!(
            views_i18n_data::VIEW_PLURAL_TRANSLATIONS.get("de", "accounts.followers.one"),
            Some("Follower")
        );
        // Belarusian translates four of the seven action types: its Hash holds only those.
        let subtrees = &views_i18n_data::VIEW_SUBTREES;
        assert_eq!(
            subtrees.get("be", "admin.account_actions.types.delete"),
            Some("Выдаліць допісы")
        );
        assert_eq!(
            subtrees.get("be", "admin.account_actions.types.sensitive"),
            None
        );
        assert_eq!(
            subtrees.get("de", "admin.account_actions.types.delete"),
            None
        );
    }
}

#[rustfmt::skip]
pub mod active_model_i18n_data;
#[rustfmt::skip]
pub mod controllers_i18n_data;
#[rustfmt::skip]
pub mod datetime_i18n_data;
#[rustfmt::skip]
pub mod distance_in_words_data;
#[rustfmt::skip]
pub mod marcel_data;
#[rustfmt::skip]
pub mod mime_types_data;
#[rustfmt::skip]
pub mod params_wrapper_data;
#[rustfmt::skip]
pub mod reaction_emoji_data;
#[rustfmt::skip]
pub mod simple_form_i18n_data;
#[rustfmt::skip]
pub mod views_i18n_data;
#[rustfmt::skip]
pub mod web_notification_i18n_data;
