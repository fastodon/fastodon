use crate::vendor::ruby_string::strip;

pub fn is_invalid(value: &str) -> bool {
    !is_valid(value)
}

pub fn is_valid(value: &str) -> bool {
    let value = strip(value);

    if value.contains('%') || value.contains(',') || value.contains('"') {
        return false;
    }

    match value.split_once('@') {
        None => is_local_dot_atom_text(value) && !has_encoded_word(value),
        Some((local, domain)) => {
            is_local_dot_atom_text(local)
                && is_domain(domain)
                && !has_encoded_word(local)
                && !has_encoded_word(domain)
        }
    }
}

fn encoded_value() -> &'static regex::Regex {
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    RE.get_or_init(|| regex::Regex::new(r"(?is)=\?[^?]+\?[QB]\?.*?\?=").expect("valid pattern"))
}

fn has_encoded_word(value: &str) -> bool {
    encoded_value().is_match(value)
}

fn is_atext(c: char) -> bool {
    c.is_ascii_alphanumeric()
        || matches!(
            c,
            '!' | '#'
                | '$'
                | '%'
                | '&'
                | '\''
                | '*'
                | '+'
                | '-'
                | '/'
                | '='
                | '?'
                | '^'
                | '_'
                | '`'
                | '{'
                | '|'
                | '}'
                | '~'
        )
        || !c.is_ascii()
}

fn is_local_dot_atom_text(value: &str) -> bool {
    !value.is_empty()
        && value.chars().all(|c| c == '.' || is_atext(c))
        && value.chars().any(is_atext)
}

fn is_domain(value: &str) -> bool {
    is_domain_dot_atom_text(value) || is_domain_literal(value) || is_obs_domain(value)
}

fn is_domain_dot_atom_text(value: &str) -> bool {
    is_local_dot_atom_text(value) && !value.ends_with('.')
}

fn is_obs_domain(value: &str) -> bool {
    let mut rest = value;
    loop {
        let atom_len = rest.find(|c: char| !is_atext(c)).unwrap_or(rest.len());
        if atom_len == 0 {
            return false;
        }
        rest = &rest[atom_len..];
        if rest.is_empty() {
            return true;
        }
        let after_fws = skip_fws(rest);
        let Some(after_dot) = after_fws.strip_prefix('.') else {
            return false;
        };
        rest = skip_fws(after_dot);
        if rest.is_empty() {
            return false;
        }
    }
}

fn is_domain_literal(value: &str) -> bool {
    let Some(inner) = value.strip_prefix('[').and_then(|v| v.strip_suffix(']')) else {
        return false;
    };

    let mut rest = inner;
    while !rest.is_empty() {
        let after_fws = skip_fws(rest);
        if after_fws.is_empty() {
            return true;
        }
        let mut chars = after_fws.chars();
        let c = chars.next().expect("non-empty");
        if c == '\\' {
            let Some(next) = chars.next() else {
                return false;
            };
            rest = &after_fws[c.len_utf8() + next.len_utf8()..];
        } else if is_dtext(c) {
            rest = &after_fws[c.len_utf8()..];
        } else {
            return false;
        }
    }
    true
}

fn is_dtext(c: char) -> bool {
    matches!(c, '\u{21}'..='\u{5a}' | '\u{5e}'..='\u{7e}')
        || matches!(c, '\u{01}'..='\u{08}' | '\u{0b}' | '\u{0c}' | '\u{0e}'..='\u{1f}' | '\u{7f}')
        || !c.is_ascii()
}

fn skip_fws(value: &str) -> &str {
    let bytes = value.as_bytes();
    let mut index = 0;
    let mut last_wsp = None;
    while index < bytes.len() {
        match bytes[index] {
            b' ' | b'\t' => {
                index += 1;
                last_wsp = Some(index);
            }
            b'\r' if bytes.get(index + 1) == Some(&b'\n') => {
                index += 2;
                if !matches!(bytes.get(index), Some(b' ' | b'\t')) {
                    break;
                }
            }
            _ => break,
        }
    }
    match last_wsp {
        Some(end) => &value[end..],
        None => value,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordinary_addresses_round_trip() {
        assert!(is_valid("a@b.com"));
        assert!(is_valid("A@B.COM"));
        assert!(is_valid("a.b@c.com"));
        assert!(is_valid("a@b"));
        assert!(is_valid("a!#$&'*+-/=?^_`{|}~@b.com"));
        assert!(is_valid("ünïcode@exämple.com"));
    }

    #[test]
    fn percent_comma_and_quote_are_always_invalid() {
        assert!(!is_valid("a%b@c.com"));
        assert!(!is_valid("a,b@c.com"));
        assert!(!is_valid("\"a b\"@c.com"));
        assert!(!is_valid("a@b.com%"));
    }

    #[test]
    fn nothing_that_is_reformatted_survives() {
        assert!(!is_valid("<a@b.com>"));
        assert!(!is_valid("Name <a@b.com>"));
        assert!(!is_valid("a@b.com (comment)"));
        assert!(!is_valid("a(c)@b.com"));
        assert!(!is_valid("a @b.com"));
        assert!(!is_valid("a@ b.com"));
        assert!(!is_valid("a@b.com;"));
    }

    #[test]
    fn surrounding_whitespace_and_nul_are_stripped() {
        assert!(is_valid("  a@b.com  "));
        assert!(is_valid("a@b.com\n"));
        assert!(is_valid("a@b.com\u{0}"));
    }

    #[test]
    fn a_bare_local_part_is_accepted() {
        assert!(is_valid("a"));
        assert!(is_valid("a."));
        assert!(is_valid(".a"));
        assert!(is_valid("a..b"));
        assert!(!is_valid("."));
        assert!(!is_valid(""));
    }

    #[test]
    fn the_domain_must_end_in_an_atom() {
        assert!(is_valid("a@.b"));
        assert!(is_valid("a@b..com"));
        assert!(!is_valid("a@b."));
        assert!(!is_valid("a@b.."));
        assert!(!is_valid("a@"));
        assert!(!is_valid("@b.com"));
    }

    #[test]
    fn folding_whitespace_inside_the_domain_survives() {
        assert!(is_valid("a@b .com"));
        assert!(is_valid("a@b . com"));
        assert!(!is_valid("a@b.co m"));
    }

    #[test]
    fn domain_literals_take_almost_anything() {
        assert!(is_valid("a@[]"));
        assert!(is_valid("a@[1.2.3.4]"));
        assert!(is_valid("a@[IPv6:::1]"));
        assert!(is_valid("a@[1.2 .3]"));
        assert!(is_valid("a@[x\\y]"));
        assert!(!is_valid("a@[[]]"));
        assert!(!is_valid("a@[a]b"));
        assert!(!is_valid("[a]@b"));
    }

    #[test]
    fn a_second_at_sign_is_not_a_domain() {
        assert!(!is_valid("a@@b.com"));
        assert!(!is_valid("a@b@c.com"));
    }
}
