//! Port of the uts58 gem's `Uts58::Extractor#extract_urls_with_indices` (Unicode UTS #58 link
//! detection), which Mastodon 5's `Extractor` uses in place of twitter-text.
//!
//! Offsets are codepoint offsets, as in Ruby. The character classes come from Onigmo
//! (the gen_uts58_data.rb fixture generator), so they follow Ruby's Unicode version
//! rather than this crate's regex engine.
//!
//! One deliberate difference: upstream lets `SimpleIDN.to_unicode` raise out of the extractor
//! for malformed `xn--` labels (so a post containing `http://xn--9.com/` fails to render); here
//! such a candidate is skipped instead.

use super::uts58_data::{ALNUM, LETTER, LINK_TERM, MARK, NUMBER, OPENERS, SCHEME_PREFIX};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkTerm {
    Include,
    Soft,
    Open,
    Close,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Url {
    pub url: String,
    pub indices: [usize; 2],
}

const PATH_CLOSERS: &[char] = &['#', '/', '?'];
const QUERY_CLOSERS: &[char] = &['#'];
const FRAGMENT_CLOSERS: &[char] = &[];
const QUERY_SEPARATORS: &[char] = &['=', '&'];
const DIRECTIVE_SEPARATORS: &[char] = &[',', '=', '&'];

const EXTRA_LABEL_CHARS: [char; 6] = [
    '\u{00DF}', '\u{03C2}', '\u{06FD}', '\u{06FE}', '\u{0F0B}', '\u{3007}',
];

fn in_ranges(ranges: &[(u32, u32)], character: char) -> bool {
    let cp = character as u32;
    ranges
        .binary_search_by(|&(first, last)| {
            if cp < first {
                std::cmp::Ordering::Greater
            } else if cp > last {
                std::cmp::Ordering::Less
            } else {
                std::cmp::Ordering::Equal
            }
        })
        .is_ok()
}

pub fn is_alnum(c: char) -> bool {
    in_ranges(ALNUM, c)
}

pub fn is_letter(c: char) -> bool {
    in_ranges(LETTER, c)
}

pub fn is_number(c: char) -> bool {
    in_ranges(NUMBER, c)
}

pub fn is_mark(c: char) -> bool {
    in_ranges(MARK, c)
}

fn link_term(c: char) -> Option<LinkTerm> {
    let cp = c as u32;
    LINK_TERM
        .binary_search_by(|&(first, last, _)| {
            if cp < first {
                std::cmp::Ordering::Greater
            } else if cp > last {
                std::cmp::Ordering::Less
            } else {
                std::cmp::Ordering::Equal
            }
        })
        .ok()
        .map(|index| LINK_TERM[index].2)
}

fn opener_for(c: char) -> Option<char> {
    OPENERS
        .binary_search_by_key(&(c as u32), |(close, _)| *close)
        .ok()
        .and_then(|index| char::from_u32(OPENERS[index].1))
}

/// `[-\p{L}\p{N}\p{M}]`
fn is_final_label_char(c: char) -> bool {
    c == '-' || is_letter(c) || is_number(c) || is_mark(c)
}

/// `[-\p{L}\p{N}\p{M}ßς۽۾་〇]`
fn is_label_char(c: char) -> bool {
    is_final_label_char(c) || EXTRA_LABEL_CHARS.contains(&c)
}

fn is_dot(c: char) -> bool {
    c == '.' || c == '\u{3002}'
}

/// The trigger's lookbehind, `(?<![-\p{Alnum}\p{M}.\/@])`.
fn blocks_trigger(c: char) -> bool {
    matches!(c, '-' | '.' | '/' | '@') || is_alnum(c) || is_mark(c)
}

/// `(?=\p{Alnum}[label chars]*[\.:。])` at `position`.
fn triggers_at(chars: &[char], position: usize) -> bool {
    if !is_alnum(chars[position]) {
        return false;
    }
    let mut j = position + 1;
    while j < chars.len() && is_label_char(chars[j]) {
        j += 1;
    }
    j < chars.len() && matches!(chars[j], '.' | ':' | '\u{3002}')
}

/// `https?:\/\/` under `/i` (Onigmo folds U+017F LONG S to `s`); the matched length.
fn scheme_length_at(chars: &[char], position: usize) -> Option<usize> {
    let at = |offset: usize| chars.get(position + offset).copied();
    let is = |c: Option<char>, lower: char| {
        c.is_some_and(|c| c.to_ascii_lowercase() == lower && c.is_ascii())
    };
    if !(is(at(0), 'h') && is(at(1), 't') && is(at(2), 't') && is(at(3), 'p')) {
        return None;
    }
    let mut length = 4;
    if at(4).is_some_and(|c| c == 's' || c == 'S' || c == '\u{017F}') {
        length = 5;
    }
    let rest_matches = |length: usize| {
        at(length) == Some(':') && at(length + 1) == Some('/') && at(length + 2) == Some('/')
    };
    // `s?` is greedy, but Onigmo backtracks to "http" when "https" is not followed by "://".
    if rest_matches(length) {
        Some(length + 3)
    } else if length == 5 && rest_matches(4) {
        Some(7)
    } else {
        None
    }
}

/// `\A([\p{Han}…\p{Myanmar}]*?)(https?:\/\/)`/i: the lazy script prefix and scheme lengths.
fn scheme_match(chars: &[char], position: usize) -> Option<(usize, usize)> {
    let mut offset = 0;
    loop {
        if let Some(length) = scheme_length_at(chars, position + offset) {
            return Some((offset, length));
        }
        let c = *chars.get(position + offset)?;
        if !in_ranges(SCHEME_PREFIX, c) {
            return None;
        }
        offset += 1;
    }
}

/// `\A([label chars]+[\.。]){1,4}[-\p{L}\p{N}\p{M}]+(?![-\p{L}\p{N}\p{M}])`: the end of the
/// host-like prefix starting at `start`, with the backtracking Onigmo would do.
fn host_prefix_end(chars: &[char], start: usize) -> Option<usize> {
    let mut group_ends = Vec::with_capacity(4);
    let mut position = start;
    while group_ends.len() < 4 {
        let mut j = position;
        while j < chars.len() && is_label_char(chars[j]) {
            j += 1;
        }
        if j == position || j >= chars.len() || !is_dot(chars[j]) {
            break;
        }
        position = j + 1;
        group_ends.push(position);
    }

    for &label_start in group_ends.iter().rev() {
        let mut j = label_start;
        while j < chars.len() && is_final_label_char(chars[j]) {
            j += 1;
        }
        if j > label_start {
            return Some(j);
        }
    }
    None
}

/// `valid_labels?`: no label may start or end with a hyphen.
fn valid_labels(host: &str) -> bool {
    !host
        .split('.')
        .any(|label| label.starts_with('-') || label.ends_with('-'))
}

fn followed_by_hard(chars: &[char], index: usize) -> bool {
    let mut j = index;
    while j < chars.len() && link_term(chars[j]) == Some(LinkTerm::Soft) {
        j += 1;
    }
    j >= chars.len() || link_term(chars[j]).is_none()
}

/// `skip_component`: the index where the component starting at `start` stops.
fn skip_component(
    chars: &[char],
    start: usize,
    extra_closers: &[char],
    separators: &'static [char],
    directive_separators: Option<&'static [char]>,
) -> usize {
    let mut openers: Vec<char> = Vec::new();
    let mut separators = separators;
    let mut i = start;
    while i < chars.len() {
        let c = chars[i];
        if i == start {
            // the lead-in character
        } else if extra_closers.contains(&c) {
            return i;
        } else if directive_separators.is_some()
            && c == ':'
            && chars.get(i + 1) == Some(&'~')
            && chars.get(i + 2) == Some(&':')
        {
            openers.clear();
            separators = directive_separators.unwrap_or_default();
            i += 2;
        } else if separators.contains(&c) {
            openers.clear();
        } else {
            match link_term(c) {
                Some(LinkTerm::Include) => {}
                Some(LinkTerm::Soft) => {
                    if followed_by_hard(chars, i) {
                        return i;
                    }
                }
                Some(LinkTerm::Close) => {
                    if opener_for(c) == openers.last().copied() {
                        openers.pop();
                    } else {
                        return i;
                    }
                }
                Some(LinkTerm::Open) => openers.push(c),
                None => return i,
            }
        }
        i += 1;
    }
    chars.len()
}

fn valid_port(digits: &[char]) -> bool {
    let significant: String = digits.iter().skip_while(|&&c| c == '0').collect();
    if significant.len() > 5 {
        return false;
    }
    let n: u32 = if significant.is_empty() {
        0
    } else {
        significant.parse().unwrap_or(u32::MAX)
    };
    (1..=65535).contains(&n)
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Options {
    /// `extract_url_without_protocol`; the gem defaults it to true, Mastodon passes false.
    pub without_protocol: bool,
    /// `Extractor#max_length`, in input codepoints.
    pub max_length: Option<usize>,
}

/// `Uts58::Extractor#extract_urls_with_indices(text, options)`.
pub fn extract_urls_with_indices(text: &str, options: Options) -> Vec<Url> {
    let chars: Vec<char> = text.chars().collect();
    let mut result = Vec::new();

    for position in 0..chars.len() {
        if position > 0 && blocks_trigger(chars[position - 1]) {
            continue;
        }
        if !triggers_at(&chars, position) {
            continue;
        }

        let (scheme_offset, proto, host_start) = match scheme_match(&chars, position) {
            Some((offset, length)) => {
                let scheme_start = position + offset;
                let proto: String = chars[scheme_start..scheme_start + length].iter().collect();
                (offset, proto, scheme_start + length)
            }
            None if options.without_protocol => (0, "https://".to_owned(), position),
            None => continue,
        };

        let Some(prefix_end) = host_prefix_end(&chars, host_start) else {
            continue;
        };
        if prefix_end - host_start >= 254 {
            continue;
        }

        let host_raw: String = chars[host_start..prefix_end]
            .iter()
            .map(|&c| if c == '\u{3002}' { '.' } else { c })
            .collect();
        if !valid_labels(&host_raw) {
            continue;
        }
        let Ok(host) = super::simpleidn::to_unicode(&host_raw) else {
            continue;
        };
        match super::public_suffix::parse_listed_tld(&host, true) {
            Some(tld) if tld != "invalid" => {}
            _ => continue,
        }

        let mut rest = prefix_end;
        if chars.get(rest) == Some(&'.')
            && chars
                .get(rest + 1)
                .is_some_and(|c| matches!(c, '/' | '?' | '#'))
        {
            rest += 1;
        }

        if chars.get(rest) == Some(&':') && chars.get(rest + 1).is_some_and(char::is_ascii_digit) {
            let mut end = rest + 1;
            while end < chars.len() && chars[end].is_ascii_digit() {
                end += 1;
            }
            if !valid_port(&chars[rest + 1..end]) {
                continue;
            }
            rest = end;
        }

        while chars.get(rest) == Some(&'/') {
            rest = skip_component(&chars, rest, PATH_CLOSERS, &[], None);
        }
        if chars.get(rest) == Some(&'?') {
            rest = skip_component(&chars, rest, QUERY_CLOSERS, QUERY_SEPARATORS, None);
        }
        if chars.get(rest) == Some(&'#') {
            rest = skip_component(
                &chars,
                rest,
                FRAGMENT_CLOSERS,
                &[],
                Some(DIRECTIVE_SEPARATORS),
            );
        }

        let match_length = rest - position - scheme_offset;
        if options.max_length.is_some_and(|max| match_length > max) {
            continue;
        }

        let start = position + scheme_offset;
        let tail: String = chars[prefix_end..rest].iter().collect();
        result.push(Url {
            url: format!("{proto}{host}{tail}"),
            indices: [start, start + match_length],
        });
    }

    result
}

/// `Uts58::Extractor#remove_overlapping_entities` over bare URLs.
pub fn remove_overlapping(mut urls: Vec<Url>) -> Vec<Url> {
    urls.sort_by_key(|url| url.indices[0]);
    let mut kept: Vec<Url> = Vec::with_capacity(urls.len());
    for url in urls {
        if kept
            .last()
            .is_some_and(|prev| prev.indices[1] > url.indices[0])
        {
            continue;
        }
        kept.push(url);
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    fn urls(text: &str) -> Vec<(String, [usize; 2])> {
        extract_urls_with_indices(text, Options::default())
            .into_iter()
            .map(|url| (url.url, url.indices))
            .collect()
    }

    #[test]
    fn finds_a_plain_link() {
        assert_eq!(
            urls("see https://example.com/ for details"),
            vec![("https://example.com/".to_owned(), [4, 24])]
        );
    }

    #[test]
    fn a_scheme_is_required_unless_asked_otherwise() {
        assert!(urls("example.com").is_empty());
        let without = extract_urls_with_indices(
            "see example.com here",
            Options {
                without_protocol: true,
                max_length: None,
            },
        );
        assert_eq!(without[0].url, "https://example.com");
        assert_eq!(without[0].indices, [4, 15]);
    }

    #[test]
    fn trailing_prose_punctuation_is_left_out() {
        assert_eq!(urls("see http://example.com.")[0].1, [4, 22]);
        assert_eq!(
            urls("http://example.com/a,b,c, then")[0].0,
            "http://example.com/a,b,c"
        );
        assert_eq!(
            urls("see (http://example.com/foo_(bar))")[0].0,
            "http://example.com/foo_(bar)"
        );
    }

    #[test]
    fn the_host_is_idn_decoded_and_case_mapped() {
        assert_eq!(
            urls("HTTPS://EXAMPLE.COM/UPPER")[0].0,
            "HTTPS://example.com/UPPER"
        );
    }

    #[test]
    fn malformed_punycode_is_skipped_rather_than_raised() {
        assert!(urls("http://xn--9.com/").is_empty());
    }

    #[test]
    fn ports_must_be_in_range() {
        assert!(urls("http://example.com:0/").is_empty());
        assert!(urls("http://example.com:65536/").is_empty());
        assert_eq!(
            urls("http://example.com:080/")[0].0,
            "http://example.com:080/"
        );
    }
}
