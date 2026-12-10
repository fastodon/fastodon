#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EnableStarttls {
    Always,
    Auto,
    False,
    Unset,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SmtpSettings {
    pub enable_starttls: EnableStarttls,
    pub authentication: Option<String>,
}

pub fn convert_smtp_settings(
    enable_starttls: Option<&str>,
    enable_starttls_auto: bool,
    tls: bool,
    ssl: bool,
    authentication: Option<&str>,
) -> SmtpSettings {
    let resolved = match enable_starttls {
        Some("always") => EnableStarttls::Always,
        Some("never") | Some("false") => EnableStarttls::False,
        Some("auto") => EnableStarttls::Auto,
        _ => {
            if tls || ssl {
                EnableStarttls::Unset
            } else if enable_starttls_auto {
                EnableStarttls::Auto
            } else {
                EnableStarttls::False
            }
        }
    };

    let auth = match authentication {
        Some("none") => None,
        Some(value) => Some(value.to_string()),
        None => Some("plain".to_string()),
    };

    SmtpSettings {
        enable_starttls: resolved,
        authentication: auth,
    }
}

use std::collections::BTreeMap;

pub type Env = BTreeMap<String, String>;

pub const DEFAULT_CA_FILE: &str = "/etc/ssl/certs/ca-certificates.crt";

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SmtpConfig {
    pub port: Option<i64>,
    pub address: Option<String>,
    pub user_name: Option<String>,
    pub password: Option<String>,
    pub domain: Option<String>,
    pub authentication: Option<String>,
    pub ca_file: String,
    pub openssl_verify_mode: Option<String>,
    pub enable_starttls: Option<String>,
    pub enable_starttls_auto: bool,
    pub tls: Option<bool>,
    pub ssl: Option<bool>,
    pub read_timeout: i64,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ResolvedSmtpConfig {
    pub port: Option<i64>,
    pub address: Option<String>,
    pub user_name: Option<String>,
    pub password: Option<String>,
    pub domain: Option<String>,
    pub authentication: Option<String>,
    pub ca_file: String,
    pub openssl_verify_mode: Option<String>,
    pub enable_starttls: EnableStarttls,
    pub tls: Option<bool>,
    pub ssl: Option<bool>,
    pub read_timeout: i64,
}

fn env_get<'a>(env: &'a Env, prefix: &str, key: &str) -> Option<&'a str> {
    env.get(&format!("{prefix}{key}")).map(String::as_str)
}

impl SmtpConfig {
    pub fn from_env(env: &Env, prefix: &str, local_domain: Option<&str>) -> Self {
        Self {
            port: env_get(env, prefix, "PORT").and_then(|value| value.parse().ok()),
            address: env_get(env, prefix, "SERVER").map(str::to_owned),
            user_name: env_get(env, prefix, "LOGIN").map(str::to_owned),
            password: env_get(env, prefix, "PASSWORD").map(str::to_owned),
            domain: env_get(env, prefix, "DOMAIN")
                .or(local_domain)
                .map(str::to_owned),
            authentication: Some(
                env_get(env, prefix, "AUTH_METHOD")
                    .unwrap_or("plain")
                    .to_owned(),
            ),
            ca_file: env_get(env, prefix, "CA_FILE")
                .unwrap_or(DEFAULT_CA_FILE)
                .to_owned(),
            openssl_verify_mode: env_get(env, prefix, "OPENSSL_VERIFY_MODE").map(str::to_owned),
            enable_starttls: env_get(env, prefix, "ENABLE_STARTTLS").map(str::to_owned),
            enable_starttls_auto: env_get(env, prefix, "ENABLE_STARTTLS_AUTO") != Some("false"),
            tls: (env_get(env, prefix, "TLS") == Some("true")).then_some(true),
            ssl: (env_get(env, prefix, "SSL") == Some("true")).then_some(true),
            read_timeout: 20,
        }
    }

    pub fn convert(&self) -> ResolvedSmtpConfig {
        let computed = convert_smtp_settings(
            self.enable_starttls.as_deref(),
            self.enable_starttls_auto,
            self.tls.unwrap_or(false),
            self.ssl.unwrap_or(false),
            self.authentication.as_deref(),
        );
        ResolvedSmtpConfig {
            port: self.port,
            address: self.address.clone(),
            user_name: self.user_name.clone(),
            password: self.password.clone(),
            domain: self.domain.clone(),
            authentication: computed.authentication,
            ca_file: self.ca_file.clone(),
            openssl_verify_mode: self.openssl_verify_mode.clone(),
            enable_starttls: computed.enable_starttls,
            tls: self.tls,
            ssl: self.ssl,
            read_timeout: self.read_timeout,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::config::env::from_pairs as env;

    fn resolve(pairs: &[(&str, &str)]) -> ResolvedSmtpConfig {
        SmtpConfig::from_env(&env(pairs), "SMTP_", None).convert()
    }

    #[test]
    fn full_transform_matches_rails() {
        let base = ResolvedSmtpConfig {
            port: None,
            address: None,
            user_name: None,
            password: None,
            domain: None,
            authentication: Some("plain".to_owned()),
            ca_file: DEFAULT_CA_FILE.to_owned(),
            openssl_verify_mode: None,
            enable_starttls: EnableStarttls::Auto,
            tls: None,
            ssl: None,
            read_timeout: 20,
        };
        assert_eq!(resolve(&[]), base);
        assert_eq!(
            resolve(&[
                ("SMTP_ENABLE_STARTTLS", "always"),
                ("SMTP_PORT", "587"),
                ("SMTP_SERVER", "smtp.x"),
                ("SMTP_AUTH_METHOD", "none"),
                ("SMTP_TLS", "true"),
            ]),
            ResolvedSmtpConfig {
                port: Some(587),
                address: Some("smtp.x".to_owned()),
                authentication: None,
                enable_starttls: EnableStarttls::Always,
                tls: Some(true),
                ..base.clone()
            }
        );
        assert_eq!(
            resolve(&[("SMTP_ENABLE_STARTTLS_AUTO", "false")]),
            ResolvedSmtpConfig {
                enable_starttls: EnableStarttls::False,
                ..base.clone()
            }
        );
        assert_eq!(
            resolve(&[
                ("SMTP_SSL", "true"),
                ("SMTP_LOGIN", "bob"),
                ("SMTP_PASSWORD", "pw")
            ]),
            ResolvedSmtpConfig {
                user_name: Some("bob".to_owned()),
                password: Some("pw".to_owned()),
                ssl: Some(true),
                enable_starttls: EnableStarttls::Unset,
                ..base.clone()
            }
        );
        assert_eq!(
            resolve(&[("SMTP_ENABLE_STARTTLS", "never")]),
            ResolvedSmtpConfig {
                enable_starttls: EnableStarttls::False,
                ..base.clone()
            }
        );
    }

    #[test]
    fn domain_falls_back_to_local_domain() {
        let cfg = SmtpConfig::from_env(&env(&[]), "SMTP_", Some("example.com"));
        assert_eq!(cfg.domain.as_deref(), Some("example.com"));
        let cfg = SmtpConfig::from_env(
            &env(&[("SMTP_DOMAIN", "mail.test")]),
            "SMTP_",
            Some("example.com"),
        );
        assert_eq!(cfg.domain.as_deref(), Some("mail.test"));
    }
}
