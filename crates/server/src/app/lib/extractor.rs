use std::sync::OnceLock;

use regex::Regex;

pub const MAX_DOMAIN_LENGTH: usize = 253;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mention {
    pub screen_name: String,
    pub indices: [usize; 2],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hashtag {
    pub hashtag: String,
    pub indices: [usize; 2],
}

const SEPARATORS: &str = "_\u{00B7}\u{30FB}\u{200C}";

/// `Account::HOST_LABEL_CHAR`'s extra members beyond `[[:word:]]`.
const HOST_LABEL_EXTRA: &str = "\u{00DF}\u{03C2}\u{06FD}\u{06FE}\u{0F0B}\u{3007}";

/// `Account::MENTION_RE` without its `(?<![=/[:word:]])` lookbehind, which
/// `extract_mentions` checks by hand.
fn mention_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        let word = crate::vendor::posix::word_class();
        let host = format!("[{word}{HOST_LABEL_EXTRA}]");
        Regex::new(&format!(
            r"@((?i:[a-z0-9_]+([.-]+[a-z0-9_]+)*)(?:@{host}+([.-]+{host}+)*)?)"
        ))
        .expect("mention regex is valid")
    })
}

fn blocks_mention(preceding: char) -> bool {
    preceding == '=' || preceding == '/' || crate::vendor::posix::is_word(preceding)
}

fn hashtag_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        let word = crate::vendor::posix::word_class();
        let alpha = crate::vendor::posix::alpha_class();
        Regex::new(&format!(
            r"(?:^|[\p{{White_Space}}])[#＃](([{word}_][{word}{SEPARATORS}]*[{alpha}{SEPARATORS}][{word}{SEPARATORS}]*[{word}_])|([{word}_]*[{alpha}][{word}_]*))"
        ))
        .expect("hashtag regex is valid")
    })
}

fn end_mention_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(concat!(
            r"^(?:[@＠]|[",
            r"\x{00c0}-\x{00d6}\x{00d8}-\x{00f6}\x{00f8}-\x{00ff}\x{0100}-\x{024f}",
            r"\x{0253}-\x{0254}\x{0256}-\x{0257}\x{0259}\x{025b}\x{0263}\x{0268}",
            r"\x{026f}\x{0272}\x{0289}\x{028b}\x{02bb}\x{0300}-\x{036f}",
            r"\x{1e00}-\x{1eff}",
            r"]+|://)"
        ))
        .expect("end mention regex is valid")
    })
}

fn char_offset(text: &str, byte_offset: usize) -> usize {
    text[..byte_offset].chars().count()
}

/// `Extractor.extract_mentions_or_lists_with_indices`.
pub fn extract_mentions(text: &str) -> Vec<Mention> {
    if !text.contains('@') && !text.contains('＠') {
        return Vec::new();
    }

    let mut mentions = Vec::new();
    let mut from = 0;

    while let Some(captures) = mention_regex().captures_at(text, from) {
        let whole = captures.get(0).expect("group 0");
        if text[..whole.start()]
            .chars()
            .next_back()
            .is_some_and(blocks_mention)
        {
            from = whole.start() + '@'.len_utf8();
            continue;
        }
        from = whole.end();

        let screen_name = captures.get(1).expect("group 1 always participates");

        let after = &text[whole.end()..];
        if end_mention_regex().is_match(after) {
            continue;
        }

        if let Some((_, domain)) = screen_name.as_str().split_once('@') {
            if !domain.is_empty() && domain.chars().count() > MAX_DOMAIN_LENGTH {
                continue;
            }
        }

        let start = char_offset(text, screen_name.start()) - 1;
        let end = char_offset(text, screen_name.end());

        mentions.push(Mention {
            screen_name: screen_name.as_str().to_string(),
            indices: [start, end],
        });
    }

    mentions
}

pub fn extract_hashtags(text: &str) -> Vec<Hashtag> {
    if !text.contains('#') && !text.contains('＃') {
        return Vec::new();
    }

    let mut hashtags = Vec::new();

    for captures in hashtag_regex().captures_iter(text) {
        let tag = captures.get(1).expect("group 1 always participates");

        let mut hash_text = tag.as_str().to_string();
        let start = char_offset(text, tag.start()) - 1;
        let mut end = char_offset(text, tag.end());

        let after = &text[captures.get(0).expect("group 0").end()..];
        if after.starts_with("://") {
            if let Some(captures) = url_scheme_suffix_regex().captures(&hash_text) {
                let head = captures.get(1).expect("group 1").as_str().to_string();
                let scheme = captures.get(2).expect("group 2").as_str();
                end -= scheme.chars().count();
                hash_text = head;
            }
        }

        hashtags.push(Hashtag {
            hashtag: hash_text,
            indices: [start, end],
        });
    }

    hashtags
}

fn url_scheme_suffix_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?s)(.+)(https?)$").expect("scheme suffix regex is valid"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_a_local_mention() {
        assert_eq!(
            extract_mentions("hi @alice there"),
            vec![Mention {
                screen_name: "alice".to_string(),
                indices: [3, 9],
            }]
        );
    }

    #[test]
    fn extracts_a_remote_mention() {
        assert_eq!(
            extract_mentions("@user@remote.example hi"),
            vec![Mention {
                screen_name: "user@remote.example".to_string(),
                indices: [0, 20],
            }]
        );
    }

    #[test]
    fn rejects_at_signs_preceded_by_word_characters() {
        assert_eq!(extract_mentions("mail me at a@b.com"), Vec::new());
        assert_eq!(extract_mentions("x=@alice"), Vec::new());
        assert_eq!(extract_mentions("http://x/@alice"), Vec::new());
    }

    #[test]
    fn rejects_mentions_followed_by_a_continuation() {
        assert_eq!(extract_mentions("@http://x"), Vec::new());
    }

    #[test]
    fn extracts_hashtags() {
        assert_eq!(
            extract_hashtags("hi #rust there"),
            vec![Hashtag {
                hashtag: "rust".to_string(),
                indices: [3, 8],
            }]
        );
    }

    #[test]
    fn rejects_hashtags_not_at_a_boundary() {
        assert_eq!(extract_hashtags("a#tag"), Vec::new());
        assert_eq!(
            extract_hashtags("#a#b"),
            vec![Hashtag {
                hashtag: "a".to_string(),
                indices: [0, 2],
            }]
        );
    }

    #[test]
    fn indices_are_character_offsets_not_bytes() {
        let mentions = extract_mentions("🎉 @alice");
        assert_eq!(mentions[0].indices, [2, 8]);

        let hashtags = extract_hashtags("🎉 #tag");
        assert_eq!(hashtags[0].indices, [2, 6]);
    }

    #[test]
    fn no_entities_means_no_work() {
        assert_eq!(extract_mentions("plain text"), Vec::new());
        assert_eq!(extract_hashtags("plain text"), Vec::new());
        assert_eq!(extract_mentions(""), Vec::new());
        assert_eq!(extract_hashtags(""), Vec::new());
    }
}

pub use crate::vendor::uts58::Url;

/// `Extractor::UTS58`'s `max_length`.
pub const MAX_URL_LENGTH: usize = 4096;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Entity {
    Url(Url),
    Hashtag(Hashtag),
    Mention(Mention),
}

impl Entity {
    pub fn indices(&self) -> [usize; 2] {
        match self {
            Entity::Url(u) => u.indices,
            Entity::Hashtag(h) => h.indices,
            Entity::Mention(m) => m.indices,
        }
    }
}

/// `Extractor.extract_urls_with_indices`: UTS #58 links with an explicit `http(s)://`, possibly
/// overlapping.
pub fn extract_urls(text: &str) -> Vec<Url> {
    crate::vendor::uts58::extract_urls_with_indices(
        text,
        crate::vendor::uts58::Options {
            without_protocol: false,
            max_length: Some(MAX_URL_LENGTH),
        },
    )
}

pub fn remove_overlapping_entities(mut entities: Vec<Entity>) -> Vec<Entity> {
    entities.sort_by_key(|entity| entity.indices()[0]);

    let mut kept: Vec<Entity> = Vec::with_capacity(entities.len());
    let mut prev_end: Option<usize> = None;
    for entity in entities {
        let [start, end] = entity.indices();
        if prev_end.is_some_and(|prev_end| prev_end > start) {
            continue;
        }
        prev_end = Some(end);
        kept.push(entity);
    }
    kept
}

/// `Extractor::TRAILING_URI_PUNCT`, `/[.,;:!?)\]}'"`]+\z/`.
fn trim_trailing_uri_punct(chars: &[char]) -> &[char] {
    let mut end = chars.len();
    while end > 0 && ".,;:!?)]}'\"`".contains(chars[end - 1]) {
        end -= 1;
    }
    &chars[..end]
}

/// Ruby's `\s` is ASCII-only, so `\S` takes in every non-ASCII space.
fn is_ruby_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\u{0B}' | '\u{0C}' | '\r')
}

/// `text.to_enum(:scan, /(?<![\p{L}\p{N}_])PREFIX\S+/)`, trimmed of trailing punctuation and
/// kept when `accept` agrees.
fn scan_prefixed_uris(text: &str, prefix: &str, accept: impl Fn(&str) -> bool) -> Vec<Url> {
    let chars: Vec<char> = text.chars().collect();
    let prefix: Vec<char> = prefix.chars().collect();
    let mut found = Vec::new();
    let mut position = 0;

    while position + prefix.len() < chars.len() {
        let preceded_by_word = position > 0 && {
            let c = chars[position - 1];
            c == '_' || crate::vendor::uts58::is_letter(c) || crate::vendor::uts58::is_number(c)
        };
        if preceded_by_word
            || chars[position..position + prefix.len()] != prefix[..]
            || is_ruby_space(chars[position + prefix.len()])
        {
            position += 1;
            continue;
        }

        let mut end = position + prefix.len();
        while end < chars.len() && !is_ruby_space(chars[end]) {
            end += 1;
        }

        let url: String = trim_trailing_uri_punct(&chars[position..end])
            .iter()
            .collect();
        if accept(&url) {
            let length = url.chars().count();
            found.push(Url {
                url,
                indices: [position, position + length],
            });
        }
        position = end;
    }

    found
}

/// `Extractor.extract_xmpp_uris_with_indices`.
pub fn extract_xmpp_uris(text: &str) -> Vec<Url> {
    if !text.contains("xmpp:") {
        return Vec::new();
    }
    scan_prefixed_uris(text, "xmpp:", |url| {
        url.strip_prefix("xmpp:")
            .is_some_and(|rest| rest.split('\n').next().unwrap_or("").contains(['.', '@']))
    })
}

/// `Extractor.extract_magnet_uris_with_indices`.
pub fn extract_magnet_uris(text: &str) -> Vec<Url> {
    if !text.contains("magnet:?") {
        return Vec::new();
    }
    scan_prefixed_uris(text, "magnet:?", |url| {
        url.contains("?xt=") || url.contains("&xt=")
    })
}

/// `Extractor.extract_entities_with_indices`.
pub fn extract_entities(text: &str) -> Vec<Entity> {
    let mut entities: Vec<Entity> = Vec::new();
    entities.extend(extract_urls(text).into_iter().map(Entity::Url));
    entities.extend(extract_hashtags(text).into_iter().map(Entity::Hashtag));
    entities.extend(extract_mentions(text).into_iter().map(Entity::Mention));
    entities.extend(extract_xmpp_uris(text).into_iter().map(Entity::Url));
    entities.extend(extract_magnet_uris(text).into_iter().map(Entity::Url));

    entities.retain(|entity| !matches!(entity, Entity::Url(url) if url.url.contains('<')));

    if entities.is_empty() {
        return entities;
    }
    remove_overlapping_entities(entities)
}

#[cfg(test)]
mod entity_tests {
    use super::*;

    fn spans(text: &str) -> Vec<(String, [usize; 2])> {
        extract_entities(text)
            .into_iter()
            .map(|e| {
                let label = match &e {
                    Entity::Url(u) => u.url.clone(),
                    Entity::Hashtag(h) => format!("#{}", h.hashtag),
                    Entity::Mention(m) => format!("@{}", m.screen_name),
                };
                (label, e.indices())
            })
            .collect()
    }

    #[test]
    fn combines_all_four_extractors_in_order() {
        let found = spans("hi @bob #tag http://example.com/ xmpp:a@b.com");
        let labels: Vec<&str> = found.iter().map(|(l, _)| l.as_str()).collect();
        assert_eq!(
            labels,
            ["@bob", "#tag", "http://example.com/", "xmpp:a@b.com"],
            "sorted by start index: {found:?}"
        );
    }

    #[test]
    fn a_hashtag_inside_a_url_is_dropped_as_overlapping() {
        let found = spans("see http://example.com/x#frag here");
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].0.starts_with("http://"), "{found:?}");
    }

    #[test]
    fn a_mention_inside_a_url_is_dropped_as_overlapping() {
        let found = spans("http://example.com/@bob");
        assert_eq!(found.len(), 1, "{found:?}");
    }

    #[test]
    fn touching_entities_are_both_kept() {
        let a = Entity::Hashtag(Hashtag {
            hashtag: "a".into(),
            indices: [0, 5],
        });
        let b = Entity::Hashtag(Hashtag {
            hashtag: "b".into(),
            indices: [5, 9],
        });
        let kept = remove_overlapping_entities(vec![a, b]);
        assert_eq!(kept.len(), 2, "touching entities must both survive");

        let a = Entity::Hashtag(Hashtag {
            hashtag: "a".into(),
            indices: [0, 6],
        });
        let b = Entity::Hashtag(Hashtag {
            hashtag: "b".into(),
            indices: [5, 9],
        });
        assert_eq!(remove_overlapping_entities(vec![a, b]).len(), 1);
    }

    #[test]
    fn empty_text_yields_nothing() {
        assert!(extract_entities("").is_empty());
        assert!(extract_entities("nothing interesting here").is_empty());
    }

    #[test]
    fn overlap_removal_advances_only_on_kept_entities() {
        let long = Entity::Hashtag(Hashtag {
            hashtag: "x".into(),
            indices: [0, 100],
        });
        let a = Entity::Hashtag(Hashtag {
            hashtag: "a".into(),
            indices: [10, 12],
        });
        let b = Entity::Hashtag(Hashtag {
            hashtag: "b".into(),
            indices: [20, 22],
        });
        let kept = remove_overlapping_entities(vec![long, a, b]);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].indices(), [0, 100]);
    }
}
