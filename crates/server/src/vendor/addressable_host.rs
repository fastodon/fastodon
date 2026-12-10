//! `Addressable::URI.new.tap { |uri| uri.host = host }.normalized_host`, the way
//! `TagManager#normalize_domain`, `DomainBlock.rule_for` and `EmailDomainBlock` normalize a
//! domain.

pub use crate::vendor::addressable_uri::Error;
use crate::vendor::addressable_uri::{Components, Uri};
use crate::vendor::ruby_string::strip as ruby_strip;

/// Assigning the host validates it; normalizing it does not fail.
pub fn normalized_host(host: &str) -> Result<String, Error> {
    let uri = Uri::new(Components {
        host: Some(host.to_owned()),
        ..Components::default()
    })?;

    Ok(uri.normalized_host().unwrap_or_default())
}

/// `TagManager#normalize_domain`
pub fn normalize_domain(domain: Option<&str>) -> Result<Option<String>, Error> {
    let Some(domain) = domain else {
        return Ok(None);
    };

    let stripped = ruby_strip(domain);
    normalized_host(stripped.strip_suffix('/').unwrap_or(stripped)).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn normalized(domain: &str) -> String {
        normalize_domain(Some(domain))
            .unwrap_or_else(|err| panic!("{domain:?} should normalize, got {err:?}"))
            .expect("not nil")
    }

    #[test]
    fn lowercases_and_strips() {
        assert_eq!(normalized("Example.COM"), "example.com");
        assert_eq!(normalized(" example.com "), "example.com");
        assert_eq!(normalized("example.com/"), "example.com");
    }

    #[test]
    fn a_nil_domain_stays_nil() {
        assert_eq!(normalize_domain(None), Ok(None));
    }

    #[test]
    fn rejects_characters_the_setter_rejects() {
        for domain in [
            "a b.com", "a@b", "a/b", "a?b", "a#b", "a<b", "a>b", "a\"b", "a:b", "[a]",
        ] {
            assert_eq!(
                normalize_domain(Some(domain)),
                Err(Error::InvalidUri),
                "{domain:?} should be rejected"
            );
        }
    }

    #[test]
    fn a_domain_idna_rejects_is_kept_encoded() {
        assert_eq!(normalized("xn--ä.com"), "xn--%C3%A4.com");
    }

    #[test]
    fn an_empty_host_normalizes_to_empty() {
        assert_eq!(normalized(""), "");
        assert_eq!(normalized("   "), "");
    }
}
