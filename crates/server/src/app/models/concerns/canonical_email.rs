use crate::vendor::ruby_string;

pub fn canonicalize_email(email: &str) -> String {
    let lower = ruby_string::downcase(email);
    match lower.split_once('@') {
        Some((local, domain)) => {
            format!("{}@{}", canonical_username(local), canonical_domain(domain))
        }
        None => format!("{}@", canonical_username(&lower)),
    }
}

/// `canonical_domain`. Upstream raises on a host Addressable rejects; that one is kept as is.
pub fn canonical_domain(domain: &str) -> String {
    crate::vendor::addressable_host::normalized_host(domain).unwrap_or_else(|_| domain.to_owned())
}

pub fn canonical_username(username: &str) -> String {
    let no_dots: String = username.chars().filter(|&c| c != '.').collect();
    match no_dots.split_once('+') {
        Some((before, _)) => before.to_owned(),
        None => no_dots,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collapses_case_dots_and_plus_tags() {
        assert_eq!(
            canonicalize_email("Foo.Bar+tag@Gmail.COM"),
            "foobar@gmail.com"
        );
        assert_eq!(canonicalize_email("user+a+b@x"), "user@x");
    }

    #[test]
    fn normalizes_the_domain() {
        assert_eq!(canonicalize_email("foo@gmail.com."), "foo@gmail.com");
        assert_eq!(canonicalize_email("foo@ｇｍａｉｌ.com"), "foo@gmail.com");
        assert_eq!(
            canonicalize_email("foo@bücher.example"),
            "foo@xn--bcher-kva.example"
        );
    }

    #[test]
    fn splits_only_on_the_first_at() {
        assert_eq!(canonicalize_email("a@b@c"), "a@b@c");
    }

    #[test]
    fn a_missing_or_empty_field_still_renders_the_at() {
        assert_eq!(canonicalize_email("noatsign"), "noatsign@");
        assert_eq!(canonicalize_email("+@x"), "@x");
        assert_eq!(canonicalize_email("@"), "@");
        assert_eq!(canonicalize_email("x@"), "x@");
    }
}
