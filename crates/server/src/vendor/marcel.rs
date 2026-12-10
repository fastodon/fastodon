use super::marcel_data::{self, Match};

pub const BINARY: &str = "application/octet-stream";

fn lookup_str(table: &[(&'static str, &'static str)], key: &str) -> Option<&'static str> {
    table
        .binary_search_by(|(candidate, _)| (*candidate).cmp(key))
        .ok()
        .map(|index| table[index].1)
}

fn lookup_list(
    table: &'static [(&'static str, &'static [&'static str])],
    key: &str,
) -> Option<&'static [&'static str]> {
    table
        .binary_search_by(|(candidate, _)| (*candidate).cmp(key))
        .ok()
        .map(|index| table[index].1)
}

pub fn by_extension(extension: &str) -> Option<&'static str> {
    let lowered = crate::vendor::ruby_string::downcase(extension);
    let key = lowered.strip_prefix('.').unwrap_or(&lowered);
    lookup_str(marcel_data::EXTENSIONS, key)
}

pub fn by_path(path: &str) -> Option<&'static str> {
    by_extension(extname(path))
}

fn extname(path: &str) -> &str {
    let component = path
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or_default();
    match component.rfind('.') {
        Some(0) | None => "",
        Some(index) => &component[index..],
    }
}

pub fn by_magic(data: &[u8]) -> Option<&'static str> {
    marcel_data::MAGIC
        .iter()
        .find(|(_, matches)| matches_any(data, matches))
        .map(|(type_name, _)| *type_name)
}

/// `Marcel::Magic.match_regex`: the pattern is searched for in the 256 bytes at the offset; no
/// bytes there is no match.
fn regex_match(data: &[u8], offset: usize, pattern: &'static str) -> bool {
    static COMPILED: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashMap<&'static str, regex::bytes::Regex>>,
    > = std::sync::OnceLock::new();

    if offset >= data.len() {
        return false;
    }
    let window = &data[offset..data.len().min(offset + 256)];
    let mut compiled = COMPILED
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let regex = compiled.entry(pattern).or_insert_with(|| {
        regex::bytes::Regex::new(pattern).expect("the generated Marcel patterns compile")
    });
    regex.is_match(window)
}

fn matches_any(data: &[u8], matches: &[Match]) -> bool {
    matches.iter().any(|rule| {
        let hit = if let Some(pattern) = rule.regex {
            regex_match(data, rule.offset, pattern)
        } else if rule.value.is_empty() {
            false
        } else {
            match rule.offset_end {
                Some(end) => {
                    let window_end = end
                        .saturating_sub(rule.offset)
                        .saturating_add(rule.value.len())
                        .saturating_add(rule.offset);
                    data.get(rule.offset..window_end.min(data.len()))
                        .is_some_and(|window| contains(window, rule.value))
                }
                None => data
                    .get(rule.offset..rule.offset + rule.value.len())
                    .is_some_and(|slice| slice == rule.value),
            }
        };
        hit && (rule.children.is_empty() || matches_any(data, rule.children))
    })
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    if needle.is_empty() || needle.len() > haystack.len() {
        return needle.is_empty();
    }
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}

pub fn child_of(child: &str, parent: &str) -> bool {
    if child == parent {
        return true;
    }
    lookup_list(marcel_data::TYPE_PARENTS, child)
        .is_some_and(|parents| parents.iter().any(|next| child_of(next, parent)))
}

pub fn extensions_for(type_name: &str) -> &'static [&'static str] {
    lookup_list(marcel_data::TYPE_EXTS, type_name).unwrap_or(&[])
}

fn parse_media_type(content_type: &str) -> Option<String> {
    let lowered = crate::vendor::ruby_string::downcase(content_type);
    let head = lowered
        .split(|c: char| c == ';' || c == ',' || c.is_whitespace())
        .next()
        .unwrap_or_default();
    head.contains('/').then(|| head.to_owned())
}

pub fn mime_type_for(
    data: Option<&[u8]>,
    name: Option<&str>,
    extension: Option<&str>,
    declared_type: Option<&str>,
) -> String {
    let filename_type = name
        .and_then(by_path)
        .or_else(|| extension.and_then(by_extension));
    let magic_type = data
        .and_then(by_magic)
        .map(crate::vendor::ruby_string::downcase);
    let declared = declared_type
        .and_then(parse_media_type)
        .filter(|type_name| type_name != BINARY);

    let candidates: Vec<String> = [
        magic_type,
        declared,
        filename_type.map(str::to_owned),
        Some(BINARY.to_owned()),
    ]
    .into_iter()
    .flatten()
    .collect();

    most_specific_type(&candidates)
}

fn most_specific_type(candidates: &[String]) -> String {
    let mut unique: Vec<&str> = Vec::new();
    for candidate in candidates {
        if !unique.contains(&candidate.as_str()) {
            unique.push(candidate);
        }
    }
    let mut held = unique.first().copied().unwrap_or(BINARY);
    for candidate in unique.iter().skip(1) {
        if child_of(candidate, held) {
            held = candidate;
        }
    }
    held.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn magic_beats_a_lying_extension() {
        let png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR";
        assert_eq!(
            mime_type_for(Some(png), Some("evil.txt"), None, Some("text/plain")),
            "image/png"
        );
    }

    #[test]
    fn a_declared_binary_type_does_not_block_the_filename() {
        assert_eq!(
            mime_type_for(None, Some("a.png"), None, Some(BINARY)),
            "image/png"
        );
    }

    #[test]
    fn a_more_specific_candidate_replaces_a_generic_magic_hit() {
        assert!(child_of(
            "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
            "application/zip"
        ));
        assert!(!child_of("application/zip", "image/png"));
        assert!(child_of("image/png", "image/png"));
    }

    #[test]
    fn extension_lookup_strips_one_dot_and_downcases() {
        assert_eq!(by_extension("PNG"), Some("image/png"));
        assert_eq!(by_extension(".png"), Some("image/png"));
        assert_eq!(by_extension("..png"), None);
        assert_eq!(by_path("/a/b/photo.JPEG"), Some("image/jpeg"));
        assert_eq!(by_path("/a/.png"), None);
    }

    #[test]
    fn nothing_recognisable_is_binary() {
        assert_eq!(
            mime_type_for(Some(b"\x00\x01\x02"), None, None, None),
            BINARY
        );
        assert_eq!(mime_type_for(None, None, None, None), BINARY);
    }

    #[test]
    fn every_generated_pattern_compiles() {
        for (_, matches) in marcel_data::MAGIC {
            let mut stack: Vec<&Match> = matches.iter().collect();
            while let Some(rule) = stack.pop() {
                if let Some(pattern) = rule.regex {
                    assert!(regex::bytes::Regex::new(pattern).is_ok(), "{pattern}");
                }
                stack.extend(rule.children.iter());
            }
        }
    }

    #[test]
    fn a_regex_rule_matches_within_its_window() {
        assert!(regex_match(b"BZh9rest", 0, "(?-u)BZh[1-9]"));
        assert!(!regex_match(b"BZh0rest", 0, "(?-u)BZh[1-9]"));
        assert!(!regex_match(b"", 0, "(?-u)BZh[1-9]"));
        let mut far = vec![b' '; 300];
        far.extend_from_slice(b"BZh1");
        assert!(
            !regex_match(&far, 0, "(?-u)BZh[1-9]"),
            "only 256 bytes are read"
        );
    }

    #[test]
    fn a_range_offset_searches_the_window() {
        // Marcel 1.2.1 looks for `%PDF-1.` anywhere in bytes 1 to 512.
        let pdf_at = |offset: usize| {
            let mut data = vec![b' '; offset];
            data.extend_from_slice(b"%PDF-1.4");
            by_magic(&data)
        };
        assert_eq!(pdf_at(100), Some("application/pdf"));
        assert_eq!(pdf_at(500), Some("application/pdf"));
        assert_eq!(pdf_at(600), None);
    }
}
