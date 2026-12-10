use super::env::{self, Env};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CacheBusterConfig {
    pub enabled: bool,
    pub secret_header: Option<String>,
    pub secret: Option<String>,
    pub http_method: Option<String>,
}

impl CacheBusterConfig {
    pub fn enabled_from_process() -> bool {
        Self::from_env(super::env::process()).enabled
    }

    pub fn from_env(environment: &Env) -> Self {
        Self {
            enabled: env::fetch(environment, "CACHE_BUSTER_ENABLED", "false") == "true",
            secret_header: env::get(environment, "CACHE_BUSTER_SECRET_HEADER").map(str::to_owned),
            secret: env::get(environment, "CACHE_BUSTER_SECRET").map(str::to_owned),
            http_method: match env::fetch(environment, "CACHE_BUSTER_HTTP_METHOD", "GET") {
                "" => None,
                value => Some(value.to_owned()),
            },
        }
    }
}
