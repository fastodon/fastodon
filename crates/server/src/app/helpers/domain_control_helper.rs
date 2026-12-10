use crate::config::MastodonConfig;
use crate::error::AppResult;
use crate::models::{domain_allow, domain_block};
use crate::vendor::addressable_uri::{Error, Uri};
use crate::vendor::ruby_string::is_blank;

pub fn extract_domain(uri_or_domain: &str) -> Result<Option<String>, Error> {
    if uri_or_domain.contains("://") {
        Ok(Uri::parse_str(uri_or_domain)?.host().map(str::to_owned))
    } else {
        Ok(Some(uri_or_domain.to_owned()))
    }
}

pub fn domain_not_allowed(
    uri_or_domain: &str,
    limited_federation_mode: bool,
    allowed: impl FnOnce(Option<&str>) -> bool,
    blocked: impl FnOnce(Option<&str>) -> bool,
) -> Result<bool, Error> {
    if is_blank(uri_or_domain) {
        return Ok(false);
    }

    let domain = extract_domain(uri_or_domain)?;

    Ok(if limited_federation_mode {
        !allowed(domain.as_deref())
    } else {
        blocked(domain.as_deref())
    })
}

pub async fn domain_not_allowed_db(
    pool: &sqlx::PgPool,
    config: &MastodonConfig,
    uri_or_domain: &str,
) -> AppResult<bool> {
    if is_blank(uri_or_domain) {
        return Ok(false);
    }

    let domain = extract_domain(uri_or_domain)?;

    if config.limited_federation_mode {
        Ok(!domain_allow::allowed_db(pool, domain.as_deref()).await?)
    } else {
        domain_block::is_suspended_db(pool, domain.as_deref()).await
    }
}

pub fn limited_federation_mode(config: &MastodonConfig) -> bool {
    config.limited_federation_mode
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blank_is_always_allowed() {
        assert_eq!(domain_not_allowed("", true, |_| false, |_| true), Ok(false));
        assert_eq!(
            domain_not_allowed("   ", false, |_| false, |_| true),
            Ok(false)
        );
    }

    #[test]
    fn bare_domain_is_passed_through() {
        assert_eq!(
            extract_domain("example.com").unwrap().as_deref(),
            Some("example.com")
        );
    }

    #[test]
    fn uri_yields_its_raw_host() {
        assert_eq!(
            extract_domain("https://Example.COM/path")
                .unwrap()
                .as_deref(),
            Some("Example.COM")
        );
    }

    #[test]
    fn limited_mode_default_denies() {
        assert_eq!(
            domain_not_allowed("example.com", true, |_| false, |_| false),
            Ok(true)
        );
        assert_eq!(
            domain_not_allowed("example.com", true, |_| true, |_| false),
            Ok(false)
        );
    }

    #[test]
    fn normal_mode_default_allows() {
        assert_eq!(
            domain_not_allowed("example.com", false, |_| false, |_| false),
            Ok(false)
        );
        assert_eq!(
            domain_not_allowed("example.com", false, |_| false, |_| true),
            Ok(true)
        );
    }
}
