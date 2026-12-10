use super::env::{self, Env};
use crate::app::lib::request::{Proxy, Transport};
use crate::vendor::ruby_uri;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    UnsupportedProxyType(String),
    NoProxyHost,
    BadUri(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::UnsupportedProxyType(scheme) => write!(f, "Unsupported proxy type: {scheme}"),
            Error::NoProxyHost => write!(f, "No proxy host"),
            Error::BadUri(uri) => write!(f, "bad URI {uri}"),
        }
    }
}

impl std::error::Error for Error {}

pub fn resolve(env: &Env) -> Result<Transport, Error> {
    Ok(Transport {
        access_to_hidden_service: env::is_true(env, "ALLOW_ACCESS_TO_HIDDEN_SERVICE"),
        proxy: parse(env::get(env, "http_proxy"))?,
        hidden_proxy: parse(env::get(env, "http_hidden_proxy"))?,
    })
}

pub fn from_process() -> Result<Transport, Error> {
    resolve(env::process())
}

fn parse(value: Option<&str>) -> Result<Option<Proxy>, Error> {
    let Some(value) = value.filter(|value| !value.trim().is_empty()) else {
        return Ok(None);
    };

    let uri = ruby_uri::parse(value).map_err(|_| Error::BadUri(value.to_owned()))?;
    let scheme = uri.scheme.clone().unwrap_or_default();
    if scheme != "http" && scheme != "https" {
        return Err(Error::UnsupportedProxyType(scheme));
    }

    let host = uri.host.clone().ok_or(Error::NoProxyHost)?;
    let address = match host.strip_prefix('[') {
        Some(rest) => rest.strip_suffix(']').unwrap_or(rest).to_owned(),
        None => host,
    };

    let default_port = if scheme == "https" { 443 } else { 80 };
    let (username, password) = credentials(uri.userinfo.as_deref());

    Ok(Some(Proxy {
        address,
        port: uri.port.unwrap_or(default_port) as u16,
        username,
        password,
    }))
}

fn credentials(userinfo: Option<&str>) -> (Option<String>, Option<String>) {
    match userinfo {
        None => (None, None),
        Some(userinfo) => match userinfo.split_once(':') {
            Some((user, password)) => (Some(user.to_owned()), Some(password.to_owned())),
            None => (Some(userinfo.to_owned()), None),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env_with(pairs: &[(&str, &str)]) -> Env {
        pairs
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect()
    }

    #[test]
    fn an_unset_proxy_is_absent() {
        let transport = resolve(&env_with(&[])).unwrap();
        assert_eq!(transport, Transport::default());
    }

    #[test]
    fn a_blank_proxy_is_absent() {
        let transport = resolve(&env_with(&[("http_proxy", "  ")])).unwrap();
        assert_eq!(transport.proxy, None);
    }

    #[test]
    fn a_proxy_without_a_port_takes_the_scheme_default() {
        let transport = resolve(&env_with(&[("http_proxy", "http://proxy.example")])).unwrap();
        assert_eq!(
            transport.proxy,
            Some(Proxy {
                address: "proxy.example".to_owned(),
                port: 80,
                username: None,
                password: None,
            })
        );

        let transport = resolve(&env_with(&[("http_proxy", "https://proxy.example")])).unwrap();
        assert_eq!(transport.proxy.unwrap().port, 443);
    }

    #[test]
    fn credentials_and_bracketed_ipv6_are_unwrapped() {
        let transport = resolve(&env_with(&[(
            "http_proxy",
            "http://user:secret@[2001:db8::1]:3128",
        )]))
        .unwrap();
        assert_eq!(
            transport.proxy,
            Some(Proxy {
                address: "2001:db8::1".to_owned(),
                port: 3128,
                username: Some("user".to_owned()),
                password: Some("secret".to_owned()),
            })
        );
    }

    #[test]
    fn the_hidden_proxy_is_read_separately() {
        let transport = resolve(&env_with(&[
            ("http_proxy", "http://proxy.example:3128"),
            ("http_hidden_proxy", "http://tor.example:9050"),
            ("ALLOW_ACCESS_TO_HIDDEN_SERVICE", "true"),
        ]))
        .unwrap();
        assert!(transport.access_to_hidden_service);
        assert_eq!(transport.proxy.unwrap().port, 3128);
        assert_eq!(transport.hidden_proxy.unwrap().port, 9050);
    }

    #[test]
    fn an_unsupported_scheme_is_refused() {
        assert_eq!(
            resolve(&env_with(&[("http_proxy", "socks5://proxy.example")])),
            Err(Error::UnsupportedProxyType("socks5".to_owned()))
        );
        assert_eq!(
            resolve(&env_with(&[("http_proxy", "proxy.example:3128")])),
            Err(Error::UnsupportedProxyType("proxy.example".to_owned()))
        );
        assert_eq!(
            resolve(&env_with(&[("http_proxy", "//proxy.example:3128")])),
            Err(Error::UnsupportedProxyType(String::new()))
        );
    }

    #[test]
    fn a_hostless_proxy_is_refused() {
        assert_eq!(
            resolve(&env_with(&[("http_proxy", "http:/path")])),
            Err(Error::NoProxyHost)
        );
    }

    #[test]
    fn only_a_full_credential_pair_authenticates() {
        assert_eq!(
            Proxy {
                address: "proxy.example".to_owned(),
                port: 3128,
                username: Some("user".to_owned()),
                password: None,
            }
            .authorization(),
            None
        );
        assert_eq!(
            Proxy {
                address: "proxy.example".to_owned(),
                port: 3128,
                username: Some("user".to_owned()),
                password: Some("secret".to_owned()),
            }
            .authorization()
            .as_deref(),
            Some("Basic dXNlcjpzZWNyZXQ=")
        );
    }
}
