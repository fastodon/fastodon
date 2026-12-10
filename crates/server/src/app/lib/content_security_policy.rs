use crate::vendor::ruby_string::is_blank;
use std::sync::OnceLock;

use regex::Regex;

use crate::config::env::{self, Env, RailsEnv};
use crate::config::hosts::Hosts;
use crate::vendor::addressable_uri::Uri;

#[derive(Debug, Clone, Default)]
pub struct Config<'a> {
    pub web_domain: Option<&'a str>,
    pub use_https: bool,
    pub asset_host: Option<&'a str>,
    pub s3_alias_host: Option<&'a str>,
    pub s3_cloudfront_host: Option<&'a str>,
    pub azure_alias_host: Option<&'a str>,
    pub s3_hostname: Option<&'a str>,
    pub swift_object_url: Option<&'a str>,
    pub paperclip_root_url: Option<&'a str>,
    pub extra_media_hosts: Option<&'a str>,
    pub s3_endpoint: Option<&'a str>,
    pub one_click_sso_login: bool,
    pub omniauth_only: bool,
    pub omniauth_providers: Vec<OmniauthProvider<'a>>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CasOptions<'a> {
    pub url: Option<&'a str>,
    pub host: Option<&'a str>,
    pub port: Option<&'a str>,
    pub ssl: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OmniauthProvider<'a> {
    Cas(CasOptions<'a>),
    Saml {
        idp_sso_target_url: Option<&'a str>,
    },
    OpenidConnect {
        authorization_endpoint: Option<&'a str>,
        issuer: Option<&'a str>,
    },
}

impl OmniauthProvider<'_> {
    pub fn name(&self) -> &'static str {
        match self {
            Self::Cas(_) => "cas",
            Self::Saml { .. } => "saml",
            Self::OpenidConnect { .. } => "openid_connect",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SsoHost {
    None,
    Url(String),
    Discover { issuer: Option<String> },
}

impl Config<'_> {
    fn host_protocol(&self) -> &'static str {
        if self.use_https {
            "https"
        } else {
            "http"
        }
    }

    pub fn base_host(&self) -> Option<&str> {
        self.web_domain
    }

    fn uri_from_configuration_and_string(&self, host_string: &str) -> Option<String> {
        let mut uri =
            Uri::parse_str(&format!("{}://{}", self.host_protocol(), host_string)).ok()?;
        append_trailing_slash(&mut uri);
        Some(uri.to_s())
    }

    fn host_to_url(&self, host_string: Option<&str>) -> Option<String> {
        let host_string = host_string?;
        if is_blank(host_string) {
            return None;
        }
        self.uri_from_configuration_and_string(host_string)
    }

    pub fn assets_host(&self) -> Option<String> {
        match self.asset_host {
            Some(host) => Some(host.to_owned()),
            None => self.host_to_url(self.web_domain),
        }
    }

    fn swift_object_url(&self) -> Option<String> {
        let url = self.swift_object_url?;
        if is_blank(url) || !url.starts_with("https://") {
            return None;
        }
        let mut url = url.to_owned();
        if !url.ends_with('/') {
            url.push('/');
        }
        Some(url)
    }

    fn cdn_host_value(&self) -> Option<String> {
        self.host_to_url(self.s3_alias_host)
            .or_else(|| self.host_to_url(self.s3_cloudfront_host))
            .or_else(|| self.host_to_url(self.azure_alias_host))
            .or_else(|| self.host_to_url(self.s3_hostname))
            .or_else(|| self.swift_object_url())
    }

    fn paperclip_root_url(&self) -> Option<String> {
        let root_url = self.paperclip_root_url?;
        if is_blank(root_url) {
            return None;
        }
        let base = Uri::parse_str(&self.assets_host()?).ok()?;
        let reference = Uri::parse_str(root_url).ok()?;
        let mut joined = base.join(&reference).ok()?;
        append_trailing_slash(&mut joined);
        Some(joined.to_s())
    }

    fn extra_media_hosts(&self) -> Vec<String> {
        split_media_hosts(self.extra_media_hosts.unwrap_or(""))
    }

    pub fn media_hosts(&self) -> Vec<String> {
        let mut out = Vec::new();
        out.extend(self.assets_host());
        out.extend(self.cdn_host_value());
        out.extend(self.paperclip_root_url());
        out.extend(self.extra_media_hosts());
        out
    }

    /// In the admin area we might need signed URLs that use this domain.
    pub fn admin_media_hosts(&self) -> Vec<String> {
        self.s3_endpoint.map(str::to_owned).into_iter().collect()
    }

    pub fn sso_host(&self) -> SsoHost {
        if !(self.one_click_sso_login && self.omniauth_only) {
            return SsoHost::None;
        }
        let [provider] = self.omniauth_providers.as_slice() else {
            return SsoHost::None;
        };

        match provider {
            OmniauthProvider::Cas(options) => match cas_url(options) {
                Some(url) => SsoHost::Url(url),
                None => SsoHost::None,
            },
            OmniauthProvider::Saml {
                idp_sso_target_url: url,
            } => match url {
                Some(url) => SsoHost::Url((*url).to_owned()),
                None => SsoHost::None,
            },
            OmniauthProvider::OpenidConnect {
                authorization_endpoint,
                issuer,
            } => match authorization_endpoint {
                Some(endpoint) => SsoHost::Url((*endpoint).to_owned()),
                None => SsoHost::Discover {
                    issuer: issuer.map(str::to_owned),
                },
            },
        }
    }
}

pub fn cas_url(options: &CasOptions) -> Option<String> {
    let (host, port, path, ssl) = match options.url {
        Some(url) => {
            let parsed = Uri::parse_str(url).ok()?;
            (
                parsed.host().map(str::to_owned),
                parsed.port().map(str::to_owned),
                Some(parsed.path().to_owned()),
                parsed.scheme() == Some("https"),
            )
        }
        None => (
            options.host.map(str::to_owned),
            options.port.map(str::to_owned),
            None,
            options.ssl.unwrap_or(true),
        ),
    };

    let host = host.filter(|host| !host.is_empty())?;
    let scheme = if ssl { "https" } else { "http" };
    let mut uri = Uri::parse_str(&format!("{scheme}://{host}")).ok()?;
    if let Some(port) = port.as_deref().filter(|port| !port.is_empty()) {
        uri = Uri::parse_str(&format!("{scheme}://{host}:{port}")).ok()?;
    }
    if let Some(path) = path.as_deref().filter(|path| !path.is_empty()) {
        uri.set_path(path);
    }
    Some(uri.to_s())
}

pub fn omniauth_providers(env: &Env) -> Vec<OmniauthProvider<'_>> {
    let mut providers = Vec::new();

    if env::is_true(env, "CAS_ENABLED") {
        providers.push(OmniauthProvider::Cas(CasOptions {
            url: env::get(env, "CAS_URL"),
            host: env::get(env, "CAS_HOST"),
            port: env::get(env, "CAS_PORT"),
            ssl: env::get(env, "CAS_SSL").map(|value| value == "true"),
        }));
    }

    if env::is_true(env, "SAML_ENABLED") {
        providers.push(OmniauthProvider::Saml {
            idp_sso_target_url: env::get(env, "SAML_IDP_SSO_TARGET_URL"),
        });
    }

    if env::is_true(env, "OIDC_ENABLED") {
        providers.push(OmniauthProvider::OpenidConnect {
            authorization_endpoint: env::get(env, "OIDC_AUTH_ENDPOINT"),
            issuer: env::get(env, "OIDC_ISSUER"),
        });
    }

    providers
}

impl<'a> Config<'a> {
    pub fn from_env(env: &'a Env, hosts: &'a Hosts, rails_env: RailsEnv) -> Self {
        let asset_host = match rails_env {
            RailsEnv::Production => env::presence(env, "CDN_HOST"),
            RailsEnv::Test => None,
        };

        Self {
            web_domain: Some(&hosts.web_domain),
            use_https: hosts.use_https,
            asset_host,
            s3_alias_host: env::get(env, "S3_ALIAS_HOST"),
            s3_cloudfront_host: env::get(env, "S3_CLOUDFRONT_HOST"),
            azure_alias_host: env::get(env, "AZURE_ALIAS_HOST"),
            s3_hostname: env::get(env, "S3_HOSTNAME"),
            swift_object_url: env::get(env, "SWIFT_OBJECT_URL"),
            paperclip_root_url: env::get(env, "PAPERCLIP_ROOT_URL"),
            extra_media_hosts: env::get(env, "EXTRA_MEDIA_HOSTS"),
            s3_endpoint: env::get(env, "S3_ENDPOINT"),
            one_click_sso_login: env::is_true(env, "ONE_CLICK_SSO_LOGIN"),
            omniauth_only: env::is_true(env, "OMNIAUTH_ONLY"),
            omniauth_providers: omniauth_providers(env),
        }
    }
}

fn append_trailing_slash(uri: &mut Uri) {
    let path = uri.path();
    if !(is_blank(path) || path.ends_with('/')) {
        let new_path = format!("{path}/");
        uri.set_path(&new_path);
    }
}

fn split_media_hosts(raw: &str) -> Vec<String> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r"[\t\n\x0B\x0C\r ]*,[\t\n\x0B\x0C\r ]*|[\t\n\x0B\x0C\r ]+")
            .expect("split regex is valid")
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

    fn base() -> Config<'static> {
        Config {
            web_domain: Some("host.example"),
            use_https: true,
            ..Default::default()
        }
    }

    #[test]
    fn assets_host_from_base() {
        assert_eq!(
            base().assets_host().as_deref(),
            Some("https://host.example")
        );
        let http = Config {
            use_https: false,
            ..base()
        };
        assert_eq!(http.assets_host().as_deref(), Some("http://host.example"));
    }

    #[test]
    fn configured_asset_host_wins() {
        let c = Config {
            asset_host: Some("https://assets.example"),
            ..base()
        };
        assert_eq!(c.assets_host().as_deref(), Some("https://assets.example"));
    }

    #[test]
    fn swift_requires_https() {
        let ok = Config {
            swift_object_url: Some("https://swift.example/c"),
            ..base()
        };
        assert_eq!(
            ok.media_hosts(),
            vec!["https://host.example", "https://swift.example/c/"]
        );
        let bad = Config {
            swift_object_url: Some("http://swift.example"),
            ..base()
        };
        assert_eq!(bad.media_hosts(), vec!["https://host.example"]);
    }

    fn env_of(pairs: &[(&str, &str)]) -> Env {
        pairs
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect()
    }

    #[test]
    fn from_env_takes_cdn_host_outside_test() {
        let env = env_of(&[("CDN_HOST", "https://cdn.example")]);
        let hosts = Hosts {
            web_domain: "host.example".to_owned(),
            use_https: true,
            ..Default::default()
        };

        let production = Config::from_env(&env, &hosts, RailsEnv::Production);
        assert_eq!(production.asset_host, Some("https://cdn.example"));
        assert_eq!(
            production.assets_host().as_deref(),
            Some("https://cdn.example")
        );

        let test = Config::from_env(&env, &hosts, RailsEnv::Test);
        assert_eq!(test.asset_host, None);
        assert_eq!(test.assets_host().as_deref(), Some("https://host.example"));

        let blank = env_of(&[("CDN_HOST", "  ")]);
        assert_eq!(
            Config::from_env(&blank, &hosts, RailsEnv::Production).asset_host,
            None
        );
    }

    #[test]
    fn omniauth_providers_follow_the_enable_flags_in_source_order() {
        assert!(omniauth_providers(&env_of(&[])).is_empty());
        assert!(omniauth_providers(&env_of(&[("SAML_ENABLED", "TRUE")])).is_empty());
        assert_eq!(
            omniauth_providers(&env_of(&[
                ("OIDC_ENABLED", "true"),
                ("CAS_ENABLED", "true"),
                ("CAS_URL", "https://cas.example"),
                ("OIDC_AUTH_ENDPOINT", "https://oidc.example/auth"),
            ])),
            vec![
                OmniauthProvider::Cas(CasOptions {
                    url: Some("https://cas.example"),
                    ..Default::default()
                }),
                OmniauthProvider::OpenidConnect {
                    authorization_endpoint: Some("https://oidc.example/auth"),
                    issuer: None,
                },
            ]
        );
    }

    #[test]
    fn two_providers_disable_the_form_action_allowance() {
        let env = env_of(&[
            ("ONE_CLICK_SSO_LOGIN", "true"),
            ("OMNIAUTH_ONLY", "true"),
            ("SAML_ENABLED", "true"),
            ("SAML_IDP_SSO_TARGET_URL", "https://idp.example/sso"),
            ("CAS_ENABLED", "true"),
            ("CAS_URL", "https://cas.example"),
        ]);
        let hosts = Hosts::default();
        assert_eq!(
            Config::from_env(&env, &hosts, RailsEnv::Production).sso_host(),
            SsoHost::None
        );
    }

    #[test]
    fn cas_only_resolves_end_to_end_from_the_environment() {
        let env = env_of(&[
            ("ONE_CLICK_SSO_LOGIN", "true"),
            ("OMNIAUTH_ONLY", "true"),
            ("CAS_ENABLED", "true"),
            ("CAS_HOST", "cas.example"),
            ("CAS_PORT", "8443"),
            ("CAS_SSL", "false"),
        ]);
        assert_eq!(
            Config::from_env(&env, &Hosts::default(), RailsEnv::Production).sso_host(),
            SsoHost::Url("http://cas.example:8443".to_owned())
        );
    }

    #[test]
    fn cas_url_prefers_the_url_over_host_parts() {
        assert_eq!(
            cas_url(&CasOptions {
                url: Some("http://from-url.example/cas"),
                host: Some("from-host.example"),
                port: Some("9999"),
                ssl: Some(true),
            })
            .as_deref(),
            Some("http://from-url.example/cas")
        );
        assert_eq!(cas_url(&CasOptions::default()), None);
        assert_eq!(
            cas_url(&CasOptions {
                host: Some("cas.example"),
                ..Default::default()
            })
            .as_deref(),
            Some("https://cas.example")
        );
    }

    #[test]
    fn split_keeps_leading_and_interior_empties_drops_trailing() {
        assert_eq!(split_media_hosts(""), Vec::<String>::new());
        assert_eq!(split_media_hosts("a,"), vec!["a"]);
        assert_eq!(split_media_hosts(",a"), vec!["", "a"]);
        assert_eq!(split_media_hosts("a,,b"), vec!["a", "", "b"]);
        assert_eq!(split_media_hosts("a\u{a0}b"), vec!["a\u{a0}b"]);
    }
}
