use std::net::IpAddr;

use crate::vendor::cidr::Cidr;

pub const TRUSTED_PROXIES: [&str; 8] = [
    "127.0.0.0/8",
    "::1",
    "fc00::/7",
    "10.0.0.0/8",
    "172.16.0.0/12",
    "192.168.0.0/16",
    "169.254.0.0/16",
    "fe80::/10",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IpSpoofAttackError(pub String);

pub fn trusted_proxies() -> Vec<Cidr> {
    TRUSTED_PROXIES
        .iter()
        .filter_map(|proxy| Cidr::parse(proxy).ok())
        .collect()
}

pub fn trusted_proxies_for_env(env: &crate::config::Env) -> Result<Vec<Cidr>, IpSpoofAttackError> {
    let Some(configured) = crate::config::env::presence(env, "TRUSTED_PROXY_IP") else {
        return Ok(trusted_proxies());
    };
    configured
        .split([',', ' ', '\t', '\n', '\r'])
        .filter(|proxy| !proxy.is_empty())
        .map(|proxy| Cidr::parse(proxy).map_err(|error| IpSpoofAttackError(error.0)))
        .collect()
}

pub fn ips_from(header: Option<&str>) -> Vec<String> {
    let Some(header) = header else {
        return Vec::new();
    };
    header
        .trim()
        .split([',', ' ', '\t', '\n', '\r'])
        .filter(|part| !part.is_empty())
        .map(str::to_owned)
        .collect()
}

pub fn sanitize_ips(ips: Vec<String>) -> Vec<String> {
    ips.into_iter()
        .filter(|ip| Cidr::parse(ip).map(|cidr| cidr.is_host()).unwrap_or(false))
        .collect()
}

fn is_proxy(proxies: &[Cidr], ip: &str) -> bool {
    let Ok(address) = ip.parse::<IpAddr>() else {
        return false;
    };
    proxies.iter().any(|proxy| proxy.contains(address))
}

pub fn filter_proxies(proxies: &[Cidr], ips: &[String]) -> Vec<String> {
    ips.iter()
        .filter(|ip| !is_proxy(proxies, ip))
        .cloned()
        .collect()
}

pub fn for_headers(
    headers: &axum::http::HeaderMap,
    peer: Option<IpAddr>,
    env: &crate::config::Env,
) -> crate::error::AppResult<String> {
    let header = |name| {
        let values: Vec<&str> = headers
            .get_all(name)
            .iter()
            .filter_map(|value| value.to_str().ok())
            .collect();
        (!values.is_empty()).then(|| values.join(","))
    };
    let proxies = trusted_proxies_for_env(env).map_err(IpSpoofAttackError::into_app_error)?;
    let (client_ip, x_forwarded_for, forwarded) = (
        header("client-ip"),
        header("x-forwarded-for"),
        header("forwarded"),
    );
    calculate_ip(
        &peer.map_or_else(|| "127.0.0.1".to_owned(), |peer| peer.to_string()),
        &Headers {
            client_ip: client_ip.as_deref(),
            x_forwarded_for: x_forwarded_for.as_deref(),
            forwarded: forwarded.as_deref(),
        },
        true,
        &proxies,
    )
    .map_err(IpSpoofAttackError::into_app_error)
}

/// The request headers `GetIp` reads: `Client-Ip`, `X-Forwarded-For` and `Forwarded`.
#[derive(Debug, Clone, Copy, Default)]
pub struct Headers<'a> {
    pub client_ip: Option<&'a str>,
    pub x_forwarded_for: Option<&'a str>,
    pub forwarded: Option<&'a str>,
}

impl Headers<'_> {
    /// `@req.forwarded_for`, under Mastodon's `Rack::Request.forwarded_priority`.
    fn forwarded_for(&self) -> Option<Vec<Option<String>>> {
        crate::vendor::rack_request::forwarded_for(|key| match key {
            "HTTP_X_FORWARDED_FOR" => self.x_forwarded_for,
            "HTTP_FORWARDED" => self.forwarded,
            _ => None,
        })
    }

    /// `raise_spoofing_error`
    fn spoofing_error(&self) -> IpSpoofAttackError {
        let mut message = format!(
            "IP spoofing attack?! HTTP_CLIENT_IP={:?} HTTP_X_FORWARDED_FOR={:?}",
            self.client_ip, self.x_forwarded_for
        );
        if let Some(forwarded) = self.forwarded {
            message.push_str(&format!(" HTTP_FORWARDED={forwarded:?}"));
        }
        IpSpoofAttackError(message)
    }
}

/// `sanitize_ips` over parsed entries: one `split_authority` could not read is dropped, as
/// `IPAddr.new(nil)` is.
fn sanitize_parsed(ips: Vec<Option<String>>) -> Vec<String> {
    sanitize_ips(ips.into_iter().flatten().collect())
}

impl IpSpoofAttackError {
    pub fn into_app_error(self) -> crate::error::AppError {
        crate::error::AppError::Internal(self.0)
    }
}

/// `GetIp#calculate_ip` (actionpack 8.1.4.1, with Mastodon's `GetIpExtensions`).
pub fn calculate_ip(
    remote_addr: &str,
    headers: &Headers<'_>,
    check_ip: bool,
    proxies: &[Cidr],
) -> Result<String, IpSpoofAttackError> {
    let remote_addr = sanitize_ips(ips_from(Some(remote_addr)))
        .pop()
        .unwrap_or_default();

    let mut client_ips = sanitize_ips(ips_from(headers.client_ip));
    client_ips.reverse();
    let mut forwarded_ips = sanitize_parsed(headers.forwarded_for().unwrap_or_default());
    forwarded_ips.reverse();

    if check_ip {
        check_ips(headers, &client_ips, &forwarded_ips, proxies)?;
    }

    let last_client = client_ips.last().cloned();
    let last_forwarded = forwarded_ips.last().cloned();

    // Mastodon: a request carrying proxy headers must come from a trusted proxy.
    if check_ip
        && (last_forwarded.is_some() || last_client.is_some())
        && !is_proxy(proxies, &remote_addr)
    {
        return Err(IpSpoofAttackError(format!(
            "IP spoofing attack?! client {remote_addr} is not a trusted proxy \
             HTTP_CLIENT_IP={:?} \
             HTTP_X_FORWARDED_FOR={:?}",
            headers.client_ip, headers.x_forwarded_for
        )));
    }

    let mut ips = forwarded_ips;
    ips.extend(client_ips);

    let mut candidates = vec![remote_addr.clone()];
    candidates.extend(ips.iter().cloned());

    Ok(filter_proxies(proxies, &candidates)
        .into_iter()
        .next()
        .or_else(|| ips.last().cloned())
        .unwrap_or(remote_addr))
}

/// `check_ip`: `Client-Ip` must be among the forwarded addresses, and a `Forwarded` header
/// must name the same client as `X-Forwarded-For`.
fn check_ips(
    headers: &Headers<'_>,
    client_ips: &[String],
    forwarded_ips: &[String],
    proxies: &[Cidr],
) -> Result<(), IpSpoofAttackError> {
    if let (Some(last_client), Some(_)) = (client_ips.last(), forwarded_ips.last()) {
        if !forwarded_ips.contains(last_client) {
            return Err(headers.spoofing_error());
        }
    }

    if let (Some(_), Some(x_forwarded_for)) = (headers.forwarded, headers.x_forwarded_for) {
        let mut x_forwarded_ips = sanitize_parsed(crate::vendor::rack_request::x_forwarded_for(
            x_forwarded_for,
        ));
        x_forwarded_ips.reverse();
        let x_forwarded_client = filter_proxies(proxies, &x_forwarded_ips).into_iter().next();
        let forwarded_client = filter_proxies(proxies, forwarded_ips).into_iter().next();
        if x_forwarded_client.is_some() && x_forwarded_client != forwarded_client {
            return Err(headers.spoofing_error());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proxies() -> Vec<Cidr> {
        trusted_proxies()
    }

    #[test]
    fn header_maps_go_through_the_same_calculation() {
        let env = crate::config::Env::new();
        let mut headers = axum::http::HeaderMap::new();
        headers.insert("x-forwarded-for", "198.51.100.7".parse().unwrap());
        assert_eq!(
            for_headers(&headers, Some("127.0.0.1".parse().unwrap()), &env).unwrap(),
            "198.51.100.7"
        );
        assert!(for_headers(&headers, Some("198.51.100.8".parse().unwrap()), &env).is_err());
    }

    #[test]
    fn a_direct_request_uses_the_socket_address() {
        assert_eq!(
            calculate_ip("203.0.113.5", &Headers::default(), true, &proxies()).unwrap(),
            "203.0.113.5"
        );
    }

    #[test]
    fn a_proxied_request_uses_the_furthest_untrusted_forwarded_address() {
        assert_eq!(
            calculate_ip(
                "10.0.0.1",
                &Headers {
                    client_ip: None,
                    x_forwarded_for: Some("203.0.113.9, 10.0.0.2"),
                    forwarded: None
                },
                true,
                &proxies()
            )
            .unwrap(),
            "203.0.113.9"
        );
    }

    #[test]
    fn a_forwarded_header_from_an_untrusted_client_is_refused() {
        assert!(calculate_ip(
            "203.0.113.5",
            &Headers {
                client_ip: None,
                x_forwarded_for: Some("198.51.100.7"),
                forwarded: None
            },
            true,
            &proxies()
        )
        .is_err());
    }

    #[test]
    fn without_the_check_the_socket_address_still_wins_when_it_is_untrusted() {
        assert_eq!(
            calculate_ip(
                "203.0.113.5",
                &Headers {
                    client_ip: None,
                    x_forwarded_for: Some("198.51.100.7"),
                    forwarded: None
                },
                false,
                &proxies()
            )
            .unwrap(),
            "203.0.113.5"
        );
    }

    #[test]
    fn contradictory_client_ip_and_forwarded_for_are_refused() {
        assert!(calculate_ip(
            "10.0.0.1",
            &Headers {
                client_ip: Some("198.51.100.7"),
                x_forwarded_for: Some("203.0.113.9"),
                forwarded: None
            },
            true,
            &proxies()
        )
        .is_err());
    }

    #[test]
    fn agreeing_client_ip_and_forwarded_for_are_accepted() {
        assert_eq!(
            calculate_ip(
                "10.0.0.1",
                &Headers {
                    client_ip: Some("203.0.113.9"),
                    x_forwarded_for: Some("203.0.113.9"),
                    forwarded: None
                },
                true,
                &proxies()
            )
            .unwrap(),
            "203.0.113.9"
        );
    }

    #[test]
    fn the_forwarded_header_counts_when_x_forwarded_for_is_absent() {
        // Probed against actionpack 8.1.4.1 with `forwarded_priority = [:x_forwarded, :forwarded]`.
        assert_eq!(
            calculate_ip(
                "127.0.0.1",
                &Headers {
                    client_ip: None,
                    x_forwarded_for: None,
                    forwarded: Some("for=\"[2001:db8::2]:443\", for=10.0.0.1")
                },
                true,
                &proxies()
            )
            .unwrap(),
            "2001:db8::2"
        );
        assert_eq!(
            calculate_ip(
                "127.0.0.1",
                &Headers {
                    client_ip: None,
                    x_forwarded_for: Some("203.0.113.4"),
                    forwarded: Some("for=198.51.100.9")
                },
                true,
                &proxies()
            )
            .unwrap(),
            "203.0.113.4"
        );
        assert_eq!(
            calculate_ip(
                "127.0.0.1",
                &Headers {
                    client_ip: None,
                    x_forwarded_for: Some("198.51.100.7:4321"),
                    forwarded: None
                },
                true,
                &proxies()
            )
            .unwrap(),
            "198.51.100.7"
        );
        assert!(calculate_ip(
            "127.0.0.1",
            &Headers {
                client_ip: Some("198.51.100.7"),
                x_forwarded_for: None,
                forwarded: Some("for=198.51.100.8")
            },
            true,
            &proxies()
        )
        .is_err());
    }

    #[test]
    fn malformed_and_ranged_entries_are_dropped() {
        assert_eq!(
            sanitize_ips(vec![
                "not-an-ip".to_owned(),
                "10.0.0.0/8".to_owned(),
                "203.0.113.9".to_owned()
            ]),
            vec!["203.0.113.9".to_owned()]
        );
    }

    #[test]
    fn a_header_splits_on_commas_and_whitespace() {
        assert_eq!(
            ips_from(Some(" 203.0.113.9,10.0.0.2 \t10.0.0.3 ")),
            vec![
                "203.0.113.9".to_owned(),
                "10.0.0.2".to_owned(),
                "10.0.0.3".to_owned()
            ]
        );
        assert!(ips_from(None).is_empty());
    }

    #[test]
    fn an_all_proxy_chain_falls_back_to_the_last_forwarded_address() {
        assert_eq!(
            calculate_ip(
                "10.0.0.1",
                &Headers {
                    client_ip: None,
                    x_forwarded_for: Some("10.0.0.9, 10.0.0.2"),
                    forwarded: None
                },
                true,
                &proxies()
            )
            .unwrap(),
            "10.0.0.9"
        );
    }

    #[test]
    fn configured_proxies_replace_the_defaults() {
        let env = [(
            "TRUSTED_PROXY_IP".to_owned(),
            "203.0.113.0/24, 2001:db8::/32".to_owned(),
        )]
        .into_iter()
        .collect();
        let proxies = trusted_proxies_for_env(&env).unwrap();
        assert!(is_proxy(&proxies, "203.0.113.9"));
        assert!(is_proxy(&proxies, "2001:db8::9"));
        assert!(!is_proxy(&proxies, "127.0.0.1"));
    }

    #[test]
    fn an_invalid_configured_proxy_is_rejected() {
        let env = [("TRUSTED_PROXY_IP".to_owned(), "invalid".to_owned())]
            .into_iter()
            .collect();
        assert!(trusted_proxies_for_env(&env).is_err());
    }
}
