fn ascii_casecmp_eq(left: &str, right: &str) -> bool {
    left.len() == right.len() && left.eq_ignore_ascii_case(right)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagManager {
    pub local_domain: String,
    pub web_domain: String,
}

impl TagManager {
    pub fn new(local_domain: impl Into<String>, web_domain: impl Into<String>) -> Self {
        Self {
            local_domain: local_domain.into(),
            web_domain: web_domain.into(),
        }
    }

    pub fn web_domain(&self, domain: Option<&str>) -> bool {
        match domain {
            None => true,
            Some(domain) => ascii_casecmp_eq(delete_suffix_slash(domain), &self.web_domain),
        }
    }

    pub fn local_domain(&self, domain: Option<&str>) -> bool {
        match domain {
            None => true,
            Some(domain) => ascii_casecmp_eq(delete_suffix_slash(domain), &self.local_domain),
        }
    }
}

impl TagManager {
    pub fn local_url(&self, url: &str) -> bool {
        let Ok(uri) = crate::vendor::addressable_uri::Uri::parse_str(url) else {
            return false;
        };
        let Ok(normalized) = uri.normalize() else {
            return false;
        };

        let Some(host) = normalized.host() else {
            return false;
        };

        let domain = match normalized.port() {
            Some(port) => format!("{host}:{port}"),
            None => host.to_owned(),
        };

        self.web_domain(Some(&domain))
    }
}

fn delete_suffix_slash(domain: &str) -> &str {
    domain.strip_suffix('/').unwrap_or(domain)
}

#[cfg(test)]
mod local_url_tests {
    use super::*;

    fn manager() -> TagManager {
        TagManager::new("example.com", "example.com")
    }

    #[test]
    fn default_ports_are_dropped_per_scheme() {
        let manager = TagManager::new("example.com", "x.com");

        assert!(manager.local_url("http://x.com:80/"));
        assert!(manager.local_url("https://x.com:443/"));
        assert!(!manager.local_url("https://x.com:80/"));
        assert!(!manager.local_url("http://x.com:443/"));
    }

    #[test]
    fn userinfo_is_discarded_but_the_host_still_has_to_match() {
        assert!(manager().local_url("http://user:pass@example.com/x"));
    }

    #[test]
    fn ipv6_literals_survive() {
        let manager = TagManager::new("[::1]", "[::1]");

        assert!(manager.local_url("http://[::1]/x"));
        assert!(!manager.local_url("http://[::1]:8080/x"));
    }

    #[test]
    fn a_uri_without_a_host_is_never_local() {
        for url in ["mailto:a@b.com", "/relative", "relative", ""] {
            assert!(!manager().local_url(url), "{url:?}");
        }
    }

    #[test]
    fn a_bare_scheme_and_slashes_is_rejected_outright() {
        assert!(!TagManager::new("", "").local_url("http://"));
        assert!(crate::vendor::addressable_uri::Uri::parse_str("http://").is_err());
    }

    #[test]
    fn the_host_is_idna_normalized_before_comparison() {
        assert!(TagManager::new("x", "xn--exmple-cua.com").local_url("http://exämple.com/x"));
        assert!(manager().local_url("http://EXAMPLE.COM/x"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manager() -> TagManager {
        TagManager::new("example.com", "example.com")
    }

    #[test]
    fn matches_the_configured_domain_case_insensitively() {
        for domain in ["example.com", "EXAMPLE.COM", "Example.Com", "eXaMpLe.CoM"] {
            assert!(manager().local_domain(Some(domain)), "{domain}");
            assert!(manager().web_domain(Some(domain)), "{domain}");
        }
    }

    #[test]
    fn a_nil_domain_is_local() {
        assert!(manager().local_domain(None));
        assert!(manager().web_domain(None));
    }

    #[test]
    fn exactly_one_trailing_slash_is_ignored() {
        assert!(manager().local_domain(Some("example.com/")));
        assert!(!manager().local_domain(Some("example.com//")));
        assert!(!manager().local_domain(Some("example.com///")));
    }

    #[test]
    fn surrounding_whitespace_is_not_tolerated() {
        for domain in [" example.com", "example.com ", "\texample.com"] {
            assert!(!manager().local_domain(Some(domain)), "{domain}");
        }
    }

    #[test]
    fn rejects_other_domains() {
        for domain in [
            "other.com",
            "sub.example.com",
            "example.com.evil.com",
            "example.co",
            "xample.com",
            "",
        ] {
            assert!(!manager().local_domain(Some(domain)), "{domain}");
        }
    }

    #[test]
    fn folding_is_ascii_only() {
        let manager = TagManager::new("exämple.com", "exämple.com");

        assert!(manager.local_domain(Some("exämple.com")));
        assert!(manager.local_domain(Some("Exämple.com")));
        assert!(manager.local_domain(Some("exämple.COM")));
        assert!(!manager.local_domain(Some("EXÄMPLE.COM")));
    }

    #[test]
    fn length_is_compared_in_bytes_before_folding() {
        let manager = TagManager::new("ä.com", "ä.com");
        assert!(manager.local_domain(Some("ä.com")));
        assert!(!manager.local_domain(Some("a.com")));
    }
}
