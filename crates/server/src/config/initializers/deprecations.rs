#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error("{0}")]
pub struct Error(pub String);

pub const WHITELIST_WARNING: &str = "The environment variable WHITELIST_MODE has been replaced with LIMITED_FEDERATION_MODE. Please update your configuration.";

pub fn validate(env: &crate::config::Env) -> Result<Option<&'static str>, Error> {
    if env.contains_key("REDIS_NAMESPACE") {
        let mut message = "The REDIS_NAMESPACE environment variable is no longer supported, and a migration is required. Please see https://github.com/mastodon/redis_namespace_migration".to_owned();
        let search_configured = crate::config::env::is_true(env, "ES_ENABLED")
            || crate::config::env::fetch(env, "ES_HOST", "localhost") != "localhost"
            || crate::config::env::fetch(env, "ES_PORT", "9200") != "9200"
            || crate::config::env::fetch(env, "ES_PASS", "password") != "password";
        if search_configured && !env.contains_key("ES_PREFIX") {
            message.push_str(&format!(
                ". Elasticsearch is configured; set ES_PREFIX to {:?}",
                crate::config::env::get(env, "REDIS_NAMESPACE").unwrap_or_default()
            ));
        }
        return Err(Error(message));
    }
    Ok(env
        .contains_key("WHITELIST_MODE")
        .then_some(WHITELIST_WARNING))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn obsolete_redis_namespaces_abort_and_whitelist_mode_warns() {
        let redis = [("REDIS_NAMESPACE".to_owned(), "old".to_owned())]
            .into_iter()
            .collect();
        assert!(validate(&redis)
            .unwrap_err()
            .0
            .contains("no longer supported"));
        let whitelist = [("WHITELIST_MODE".to_owned(), String::new())]
            .into_iter()
            .collect();
        assert_eq!(validate(&whitelist), Ok(Some(WHITELIST_WARNING)));
        assert_eq!(validate(&crate::config::Env::new()), Ok(None));
    }
}
