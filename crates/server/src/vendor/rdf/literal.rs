use std::collections::HashMap;
use std::sync::LazyLock;

use fancy_regex::Regex;

use super::literal_grammars::GRAMMAR_SOURCES;

#[derive(Debug)]
struct RawGrammar {
    source: String,
    extended: bool,
    ignorecase: bool,
    multiline: bool,
}

static GRAMMARS: LazyLock<HashMap<&'static str, Regex>> = LazyLock::new(|| {
    GRAMMAR_SOURCES
        .iter()
        .map(|&(datatype, source, extended, ignorecase, multiline)| {
            let grammar = RawGrammar {
                source: source.to_owned(),
                extended,
                ignorecase,
                multiline,
            };
            let compiled = Regex::new(&to_rust_regex(&grammar))
                .unwrap_or_else(|error| panic!("{datatype} grammar compiles: {error}"));
            (datatype, compiled)
        })
        .collect()
});

fn to_rust_regex(grammar: &RawGrammar) -> String {
    let mut flags = String::from("m");
    if grammar.extended {
        flags.push('x');
    }
    if grammar.ignorecase {
        flags.push('i');
    }
    if grammar.multiline {
        flags.push('s');
    }

    let mut out = format!("(?{flags})");
    let chars: Vec<char> = grammar.source.chars().collect();
    let mut index = 0;
    while index < chars.len() {
        if chars[index] == '(' && chars.get(index + 1) == Some(&'?') {
            if let Some(close) = (index..chars.len()).find(|&j| chars[j] == ':' || chars[j] == ')')
            {
                let inline: String = chars[index + 2..close].iter().collect();
                if !inline.is_empty() && inline.chars().all(|c| matches!(c, 'i' | 'm' | 'x' | '-'))
                {
                    out.push_str("(?");
                    out.push_str(&inline.replace('m', "s"));
                    out.push(chars[close]);
                    index = close + 1;
                    continue;
                }
            }
        }
        out.push(chars[index]);
        index += 1;
    }
    out
}

pub fn datatype_lexical_form_valid(datatype: &str, value: &str) -> bool {
    match GRAMMARS.get(datatype) {
        None => true,
        Some(grammar) => grammar.is_match(value).unwrap_or(false),
    }
}

pub fn language_tag_valid(tag: &str) -> bool {
    let parts: Vec<&str> = tag.split('-').collect();
    if parts.is_empty() {
        return false;
    }

    let is_alpha = |part: &str| part.chars().all(|c| c.is_ascii_alphabetic());
    let is_digit = |part: &str| part.chars().all(|c| c.is_ascii_digit());
    let is_alnum = |part: &str| part.chars().all(|c| c.is_ascii_alphanumeric());

    let language = parts[0];
    if !(is_alpha(language) && (2..=8).contains(&language.len())) {
        return false;
    }

    let mut index = 1;
    if language.len() <= 3 {
        let mut extlangs = 0;
        while extlangs < 3
            && parts
                .get(index)
                .is_some_and(|part| part.len() == 3 && is_alpha(part))
        {
            index += 1;
            extlangs += 1;
        }
    }
    if parts
        .get(index)
        .is_some_and(|part| part.len() == 4 && is_alpha(part))
    {
        index += 1;
    }
    if parts.get(index).is_some_and(|part| {
        (part.len() == 2 && is_alpha(part)) || (part.len() == 3 && is_digit(part))
    }) {
        index += 1;
    }
    while parts.get(index).is_some_and(|part| {
        ((5..=8).contains(&part.len()) && is_alnum(part))
            || (part.len() == 4 && part.starts_with(|c: char| c.is_ascii_digit()) && is_alnum(part))
    }) {
        index += 1;
    }
    while parts
        .get(index)
        .is_some_and(|part| part.len() == 1 && is_alnum(part) && !part.eq_ignore_ascii_case("x"))
    {
        index += 1;
        let mut seen = 0;
        while parts
            .get(index)
            .is_some_and(|part| (2..=8).contains(&part.len()) && is_alnum(part))
        {
            index += 1;
            seen += 1;
        }
        if seen == 0 {
            return false;
        }
    }
    if parts
        .get(index)
        .is_some_and(|part| part.eq_ignore_ascii_case("x"))
    {
        index += 1;
        let mut seen = 0;
        while parts
            .get(index)
            .is_some_and(|part| (1..=8).contains(&part.len()) && is_alnum(part))
        {
            index += 1;
            seen += 1;
        }
        if seen == 0 {
            return false;
        }
    }

    index == parts.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ruby_line_anchors_admit_a_trailing_newline() {
        let integer = "http://www.w3.org/2001/XMLSchema#integer";
        assert!(datatype_lexical_form_valid(integer, "1"));
        assert!(datatype_lexical_form_valid(integer, "1\n"));
        assert!(!datatype_lexical_form_valid(integer, "x"));
        assert!(!datatype_lexical_form_valid(integer, " 1"));
    }

    #[test]
    fn an_unregistered_datatype_has_no_grammar() {
        assert!(datatype_lexical_form_valid(
            "http://example.com/unknown",
            "anything at all"
        ));
    }
}
