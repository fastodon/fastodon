use crate::vendor::addressable_host;
use crate::vendor::ruby_string::is_blank;

pub const MAX_DOMAIN_LENGTH: usize = 256;
pub const MIN_LABEL_LENGTH: usize = 1;
pub const MAX_LABEL_LENGTH: usize = 63;

pub fn is_compliant(value: &str) -> bool {
    if is_blank(value) {
        return false;
    }

    let Ok(host) = addressable_host::normalized_host(value) else {
        return false;
    };

    if host.chars().count() >= MAX_DOMAIN_LENGTH {
        return false;
    }

    split_drop_trailing_empty(&host)
        .into_iter()
        .all(is_compliant_label)
}

fn is_compliant_label(label: &str) -> bool {
    let length = label.chars().count();

    (MIN_LABEL_LENGTH..=MAX_LABEL_LENGTH).contains(&length)
        && label
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}

fn split_drop_trailing_empty(value: &str) -> Vec<&str> {
    let mut segments: Vec<&str> = value.split('.').collect();

    while segments.last().is_some_and(|segment| segment.is_empty()) {
        segments.pop();
    }

    segments
}

pub fn is_compliant_acct(value: &str) -> Option<bool> {
    let mut fields = value.split('@');
    let _local = fields.next();
    let domain = fields.next().unwrap_or("");

    if is_blank(domain) {
        return None;
    }

    Some(is_compliant(domain))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordinary_domains_are_compliant() {
        for domain in [
            "example.com",
            "sub.example.com",
            "com",
            "a",
            "123.com",
            "a-b.com",
        ] {
            assert!(is_compliant(domain), "{domain:?}");
        }
    }

    #[test]
    fn a_blank_value_is_not_compliant() {
        for domain in ["", " ", "\t", "\u{a0}"] {
            assert!(!is_compliant(domain), "{domain:?}");
        }
    }

    #[test]
    fn an_underscore_is_rejected_though_the_uri_layer_allows_it() {
        assert_eq!(
            addressable_host::normalized_host("under_score.com"),
            Ok("under_score.com".into())
        );
        assert!(!is_compliant("under_score.com"));
    }

    #[test]
    fn characters_the_setter_permits_are_still_rejected_here() {
        for domain in ["a:b.com", "a|b.com", "a~b.com", "a!b.com", "a+b.com"] {
            assert!(!is_compliant(domain), "{domain:?}");
        }
    }

    #[test]
    fn unicode_is_validated_after_idna() {
        assert!(is_compliant("exämple.com"));
        assert!(is_compliant("日本.jp"));
        assert!(is_compliant("EXÄMPLE.COM"));
    }

    #[test]
    fn a_percent_escape_is_rejected() {
        assert!(!is_compliant("ex%20mple.com"));
        assert!(!is_compliant("ex%zzmple.com"));
    }

    #[test]
    fn label_length_is_bounded_at_63() {
        assert!(is_compliant(&format!("{}.com", "a".repeat(63))));
        assert!(!is_compliant(&format!("{}.com", "a".repeat(64))));
    }

    #[test]
    fn an_empty_label_fails_but_a_trailing_dot_is_normalized_away() {
        assert!(!is_compliant(".example.com"));
        assert!(!is_compliant("a..b.com"));
        assert!(is_compliant("example.com."));
    }

    #[test]
    fn the_acct_form_validates_the_second_field_only() {
        assert_eq!(is_compliant_acct("user@example.com"), Some(true));
        assert_eq!(is_compliant_acct("user@under_score.com"), Some(false));
        assert_eq!(is_compliant_acct("example.com"), None);
        assert_eq!(is_compliant_acct("user@"), None);
        assert_eq!(is_compliant_acct("a@example.com@junk"), Some(true));
    }
}
