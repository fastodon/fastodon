use crate::vendor::ruby_string::is_blank;

pub const RESOLVE_TIMEOUT_SECS: u64 = 5;

pub async fn resolve_mx(domain: &str) -> Vec<String> {
    use hickory_resolver::proto::rr::RData;

    let Ok(builder) = hickory_resolver::TokioResolver::builder_tokio() else {
        return Vec::new();
    };
    let Ok(resolver) = builder.build() else {
        return Vec::new();
    };
    let Ok(Ok(records)) = tokio::time::timeout(
        std::time::Duration::from_secs(RESOLVE_TIMEOUT_SECS),
        resolver.mx_lookup(domain),
    )
    .await
    else {
        return Vec::new();
    };

    records
        .answers()
        .iter()
        .filter_map(|record| match &record.data {
            RData::MX(mx) => Some(mx.exchange.to_utf8().trim_end_matches('.').to_owned()),
            _ => None,
        })
        .filter(|exchange| !is_blank(exchange))
        .collect()
}

pub trait Resolver {
    fn mx_exchanges(&self, domain: &str, timeout_secs: u64) -> Vec<String>;
}

pub struct DomainResource<'a, R: Resolver> {
    domain: String,
    resolver: &'a R,
}

impl<'a, R: Resolver> DomainResource<'a, R> {
    pub fn new(domain: impl Into<String>, resolver: &'a R) -> Self {
        DomainResource {
            domain: domain.into(),
            resolver,
        }
    }

    pub fn domain(&self) -> &str {
        &self.domain
    }

    pub fn mx(&self) -> Vec<String> {
        self.resolver
            .mx_exchanges(&self.domain, RESOLVE_TIMEOUT_SECS)
            .into_iter()
            .filter(|exchange| !is_blank(exchange))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct StubResolver(Vec<String>);

    impl Resolver for StubResolver {
        fn mx_exchanges(&self, _domain: &str, timeout: u64) -> Vec<String> {
            assert_eq!(timeout, 5, "the resolver must be given RESOLVE_TIMEOUT");
            self.0.clone()
        }
    }

    fn mx(records: &[&str]) -> Vec<String> {
        let resolver = StubResolver(records.iter().map(|r| r.to_string()).collect());

        DomainResource::new("example.host", &resolver).mx()
    }

    #[test]
    fn returns_the_exchanges_in_resolver_order() {
        assert_eq!(mx(&["mx.host"]), vec!["mx.host"]);
        assert_eq!(mx(&["b.host", "a.host"]), vec!["b.host", "a.host"]);
    }

    #[test]
    fn blank_exchanges_are_dropped_including_unicode_whitespace() {
        assert_eq!(
            mx(&["a.host", "", "   ", "b.host"]),
            vec!["a.host", "b.host"]
        );
        assert!(mx(&["\u{a0}"]).is_empty());
        assert!(mx(&["\u{3000}"]).is_empty());
        assert!(mx(&["\u{2028}"]).is_empty());
        assert_eq!(mx(&["\u{200b}"]), vec!["\u{200b}"]);
    }

    #[test]
    fn a_root_exchange_is_kept() {
        assert_eq!(mx(&["."]), vec!["."]);
    }

    #[test]
    fn a_domain_that_does_not_resolve_yields_nothing() {
        assert!(mx(&[]).is_empty());
    }

    #[tokio::test]
    async fn production_resolver_treats_an_invalid_name_as_no_records() {
        assert!(resolve_mx("not a valid dns name").await.is_empty());
    }
}
