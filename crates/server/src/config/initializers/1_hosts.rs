use super::env::{self, Env, RailsEnv};

pub const DEFAULT_PORT: &str = "3000";

pub const STREAMING_DEV_PORT: u16 = 4000;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Hosts {
    pub local_domain: String,
    pub web_domain: String,
    pub use_https: bool,
    pub use_s3: bool,
    pub use_swift: bool,
    pub alternate_domains: Vec<String>,
    pub streaming_api_base_url: String,
}

impl Hosts {
    pub fn resolve(env: &Env, rails_env: RailsEnv) -> Self {
        let port = env::fetch(env, "PORT", DEFAULT_PORT);
        let default_host = format!("localhost:{port}");
        let local_domain = env::get(env, "LOCAL_DOMAIN")
            .unwrap_or(&default_host)
            .to_owned();
        let web_domain = env::get(env, "WEB_DOMAIN")
            .unwrap_or(&local_domain)
            .to_owned();
        let use_https = rails_env.is_production() || env::is_true(env, "LOCAL_HTTPS");

        let streaming_api_base_url = match env::get(env, "STREAMING_API_BASE_URL") {
            Some(url) => url.to_owned(),
            None if rails_env.is_production() => {
                let scheme = if use_https { "wss" } else { "ws" };
                format!("{scheme}://{web_domain}")
            }
            None => {
                let bare = local_domain.split(':').next().unwrap_or("");
                format!("ws://{bare}:{STREAMING_DEV_PORT}")
            }
        };

        Self {
            local_domain,
            web_domain,
            use_https,
            use_s3: env::is_true(env, "S3_ENABLED"),
            use_swift: env::is_true(env, "SWIFT_ENABLED"),
            alternate_domains: split_alternate_domains(env::fetch(env, "ALTERNATE_DOMAINS", "")),
            streaming_api_base_url,
        }
    }

    pub fn from_process() -> Self {
        let env = env::process();
        Self::resolve(env, RailsEnv::from_env(env))
    }
}

fn split_alternate_domains(raw: &str) -> Vec<String> {
    use std::sync::OnceLock;

    use regex::Regex;

    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r"[\t\n\x0B\x0C\r ]*,[\t\n\x0B\x0C\r ]*").expect("separator regex is valid")
    });

    let mut fields = Vec::new();
    let mut last = 0;
    for m in re.find_iter(raw) {
        fields.push(raw[last..m.start()].to_owned());
        last = m.end();
    }
    fields.push(raw[last..].to_owned());

    while fields.last().is_some_and(String::is_empty) {
        fields.pop();
    }
    fields
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::config::env::from_pairs as env;

    #[test]
    fn defaults_to_localhost_and_the_port() {
        let hosts = Hosts::resolve(&env(&[]), RailsEnv::Test);
        assert_eq!(hosts.local_domain, "localhost:3000");
        assert_eq!(hosts.web_domain, "localhost:3000");
        assert_eq!(hosts.streaming_api_base_url, "ws://localhost:4000");
    }

    #[test]
    fn production_implies_https_and_a_web_socket_url_over_web_domain() {
        let hosts = Hosts::resolve(
            &env(&[
                ("LOCAL_DOMAIN", "example.com"),
                ("WEB_DOMAIN", "w.example.com"),
            ]),
            RailsEnv::Production,
        );
        assert!(hosts.use_https);
        assert_eq!(hosts.streaming_api_base_url, "wss://w.example.com");
    }

    #[test]
    fn separator_whitespace_is_only_eaten_next_to_a_comma() {
        assert_eq!(
            split_alternate_domains(" a.com , b.com "),
            vec![" a.com", "b.com "]
        );
        assert_eq!(split_alternate_domains(""), Vec::<String>::new());
        assert_eq!(split_alternate_domains(",a.com"), vec!["", "a.com"]);
        assert_eq!(
            split_alternate_domains("a.com,,b.com"),
            vec!["a.com", "", "b.com"]
        );
    }
}
