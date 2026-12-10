use super::public_suffix_data::{RULE_INFO, RULE_VALUES};
use super::ruby_string;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Normal,
    Wildcard,
    Exception,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Rule {
    value: &'static str,
    kind: Kind,
    length: usize,
}

const DEFAULT_RULE: Rule = Rule {
    value: "",
    kind: Kind::Wildcard,
    length: 2,
};

fn lookup(query: &str, ignore_private: bool) -> Option<Rule> {
    let index = RULE_VALUES.position(query)? as usize;
    let value = RULE_VALUES.get(index)?;
    let (kind, length, private) = RULE_INFO[index];
    if ignore_private && private {
        return None;
    }
    Some(Rule {
        value,
        kind,
        length: usize::from(length),
    })
}

fn split_dot(value: &str) -> Vec<&str> {
    if value.is_empty() {
        return Vec::new();
    }
    let mut parts: Vec<&str> = value.split('.').collect();
    while parts.last().is_some_and(|part| part.is_empty()) {
        parts.pop();
    }
    parts
}

fn select(name: &str, ignore_private: bool) -> Vec<Rule> {
    let parts = split_dot(name);
    let Some(first) = parts.last() else {
        return Vec::new();
    };

    let reversed: Vec<&str> = parts.iter().rev().copied().collect();
    let mut query = (*first).to_owned();
    let mut rules = Vec::new();
    let mut index = 0usize;
    loop {
        if let Some(rule) = lookup(&query, ignore_private) {
            rules.push(rule);
        }
        index += 1;
        if index >= reversed.len() {
            break;
        }
        query = format!("{}.{query}", reversed[index]);
    }
    rules
}

fn find(name: &str, ignore_private: bool) -> Rule {
    find_listed(name, ignore_private).unwrap_or(DEFAULT_RULE)
}

/// `List#find(name, default: nil, ...)`: the matching rule, without the `*` fallback.
fn find_listed(name: &str, ignore_private: bool) -> Option<Rule> {
    let selected = select(name, ignore_private);
    let mut iter = selected.into_iter();
    let mut left = iter.next()?;
    for right in iter {
        if right.kind == Kind::Exception {
            return Some(right);
        }
        if right.length >= left.length {
            left = right;
        }
    }
    Some(left)
}

impl Rule {
    fn parts(&self) -> Vec<&str> {
        let all = split_dot(self.value);
        match self.kind {
            Kind::Exception => all.into_iter().skip(1).collect(),
            _ => all,
        }
    }

    fn decompose(&self, name: &str) -> Option<(String, String)> {
        let suffix = self.parts().join(".");
        name.split('\n')
            .find_map(|line| self.match_line(line, &suffix))
    }

    fn match_line(&self, line: &str, suffix: &str) -> Option<(String, String)> {
        match self.kind {
            Kind::Normal | Kind::Exception => {
                let head = line.strip_suffix(suffix)?;
                let head = head.strip_suffix('.')?;
                Some((head.to_owned(), suffix.to_owned()))
            }
            Kind::Wildcard if suffix.is_empty() => {
                let dot = line.rfind('.')?;
                Some((line[..dot].to_owned(), line[dot + 1..].to_owned()))
            }
            Kind::Wildcard => {
                let pinned = line.strip_suffix(suffix)?;
                let pinned = pinned.strip_suffix('.')?;
                let dot = pinned.rfind('.')?;
                Some((line[..dot].to_owned(), line[dot + 1..].to_owned()))
            }
        }
    }
}

fn normalize(name: &str) -> Option<String> {
    let stripped = ruby_string::strip(name);
    let chomped = stripped.strip_suffix('.').unwrap_or(stripped);
    let normalized = ruby_string::downcase(chomped);

    if normalized.is_empty() || normalized.starts_with('.') || normalized.contains("://") {
        return None;
    }
    Some(normalized)
}

struct Domain {
    tld: String,
    sld: Option<String>,
}

fn decompose(name: &str, rule: &Rule) -> Option<Domain> {
    let (left, right) = rule.decompose(name)?;
    let mut parts = split_dot(&left);
    let sld = parts.pop().map(str::to_owned);
    Some(Domain { tld: right, sld })
}

pub fn domain(name: &str, ignore_private: bool) -> Option<String> {
    let normalized = normalize(name)?;
    let rule = find(&normalized, ignore_private);
    let decomposed = decompose(&normalized, &rule)?;
    let sld = decomposed.sld?;
    Some(format!("{sld}.{}", decomposed.tld))
}

/// The `tld` of `PublicSuffix.parse(name, ignore_private:, default_rule: nil)`, or `None`
/// where that raises `DomainInvalid` (no listed rule) or `DomainNotAllowed`.
pub fn parse_listed_tld(name: &str, ignore_private: bool) -> Option<String> {
    let normalized = normalize(name)?;
    let rule = find_listed(&normalized, ignore_private)?;
    let (_, tld) = rule.decompose(&normalized)?;
    Some(tld)
}

pub fn is_valid(name: &str, ignore_private: bool) -> bool {
    let Some(normalized) = normalize(name) else {
        return false;
    };
    let rule = find(&normalized, ignore_private);
    rule.decompose(&normalized).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_generated_table_is_sorted_and_regex_safe() {
        assert!(RULE_VALUES.len() > 9000);
        assert_eq!(RULE_VALUES.len(), RULE_INFO.len());
        let values: Vec<&str> = (0..RULE_VALUES.len())
            .map(|index| RULE_VALUES.get(index).expect("packed rule"))
            .collect();
        for window in values.windows(2) {
            assert!(window[0] < window[1], "unsorted at {:?}", window[0]);
        }
        for value in &values {
            assert!(
                !value.contains(|c| "\\^$*+?()[]{}|".contains(c)),
                "rule value {value:?} would be interpreted as a pattern"
            );
        }
    }

    #[test]
    fn ordinary_domains() {
        assert_eq!(
            domain("www.example.com", true).as_deref(),
            Some("example.com")
        );
        assert_eq!(domain("example.com", true).as_deref(), Some("example.com"));
        assert_eq!(
            domain("example.co.uk", true).as_deref(),
            Some("example.co.uk")
        );
        assert_eq!(
            domain("a.b.example.co.uk", true).as_deref(),
            Some("example.co.uk")
        );
    }

    #[test]
    fn a_bare_suffix_has_no_domain() {
        assert_eq!(domain("com", true), None);
        assert_eq!(domain("co.uk", true), None);
    }

    #[test]
    fn normalization_is_strip_then_chomp_one_dot_then_downcase() {
        assert_eq!(domain("EXAMPLE.COM", true).as_deref(), Some("example.com"));
        assert_eq!(
            domain("  example.com  ", true).as_deref(),
            Some("example.com")
        );
        assert_eq!(domain("example.com.", true).as_deref(), Some("example.com"));
        assert_eq!(domain("example.com..", true), None);
        assert_eq!(domain(".example.com", true), None);
        assert_eq!(domain("", true), None);
        assert_eq!(domain("http://example.com", true), None);
    }

    #[test]
    fn a_leading_nbsp_survives_normalization() {
        assert_eq!(
            domain("\u{a0}example.com", true).as_deref(),
            Some("\u{a0}example.com")
        );
    }

    #[test]
    fn an_unlisted_tld_falls_back_to_the_star_rule() {
        assert_eq!(
            domain("a.b.example.invalidtld", true).as_deref(),
            Some("example.invalidtld")
        );
        assert_eq!(domain("invalidtld", true), None);
    }

    #[test]
    fn wildcard_rules_consume_an_extra_label() {
        assert_eq!(
            domain("www.example.ck", true).as_deref(),
            Some("www.example.ck")
        );
        assert_eq!(domain("example.ck", true), None);
    }

    #[test]
    fn exception_rules_win_over_the_wildcard() {
        assert_eq!(domain("www.ck", true).as_deref(), Some("www.ck"));
        assert_eq!(domain("a.www.ck", true).as_deref(), Some("www.ck"));
    }

    #[test]
    fn ignoring_private_rules_rolls_subdomains_up() {
        assert_eq!(
            domain("foo.blogspot.com", true).as_deref(),
            Some("blogspot.com")
        );
        assert_eq!(
            domain("foo.blogspot.com", false).as_deref(),
            Some("foo.blogspot.com")
        );
    }

    #[test]
    fn an_interior_newline_matches_one_line_only() {
        assert_eq!(
            domain("a\nb.example.com", true).as_deref(),
            Some("example.com")
        );
        assert_eq!(
            domain("example.com\nnot a domain", true).as_deref(),
            Some("example.com")
        );
    }

    #[test]
    fn validity_is_reported_separately_from_the_domain() {
        assert!(is_valid("example.com", true));
        assert!(is_valid("www.example.com", true));
        assert!(!is_valid("com", true));
        assert!(!is_valid("http://example.com", true));
    }
}
