use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::OnceLock;

use regex::Regex;

use crate::env::Env;

pub const DEFAULT_TRUSTED_PROXIES: &str = "loopback,uniquelocal";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrustedProxy {
    Loopback,
    LinkLocal,
    UniqueLocal,
    Address(IpAddr),
    Cidr { address: IpAddr, prefix: u8 },
}

fn separator_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?:\s*,\s*|\s+)").expect("separator regex is valid"))
}

pub fn trusted_proxies(env: &Env) -> Result<Vec<TrustedProxy>, String> {
    let raw = match env.get("TRUSTED_PROXY_IP") {
        Some(value) if !value.is_empty() => value,
        _ => DEFAULT_TRUSTED_PROXIES,
    };

    separator_regex().split(raw).map(parse_entry).collect()
}

fn parse_entry(entry: &str) -> Result<TrustedProxy, String> {
    match entry {
        "loopback" => return Ok(TrustedProxy::Loopback),
        "linklocal" => return Ok(TrustedProxy::LinkLocal),
        "uniquelocal" => return Ok(TrustedProxy::UniqueLocal),
        _ => {}
    }

    if let Some((address, range)) = entry.rsplit_once('/') {
        let address = address
            .parse::<IpAddr>()
            .map_err(|_| format!("Invalid trusted proxy address: {address}"))?;
        let max = if address.is_ipv4() { 32 } else { 128 };
        let prefix = if range.chars().all(|character| character.is_ascii_digit()) {
            range
                .parse::<u8>()
                .map_err(|_| format!("Invalid trusted proxy range: {entry}"))?
        } else if address.is_ipv4() {
            range
                .parse::<Ipv4Addr>()
                .ok()
                .and_then(ipv4_netmask_prefix)
                .ok_or_else(|| format!("Invalid trusted proxy range: {entry}"))?
        } else {
            return Err(format!("Invalid trusted proxy range: {entry}"));
        };
        if prefix == 0 || prefix > max {
            return Err(format!("Invalid trusted proxy range: {entry}"));
        }
        return Ok(TrustedProxy::Cidr { address, prefix });
    }

    let address = entry
        .parse::<IpAddr>()
        .map_err(|_| format!("Invalid trusted proxy address: {entry}"))?;
    Ok(TrustedProxy::Address(normalize_mapped(address)))
}

fn ipv4_netmask_prefix(mask: Ipv4Addr) -> Option<u8> {
    let mask = u32::from(mask);
    let prefix = mask.leading_ones() as u8;
    let expected = if prefix == 0 {
        0
    } else {
        u32::MAX << (32 - prefix)
    };
    (mask == expected).then_some(prefix)
}

fn normalize_mapped(address: IpAddr) -> IpAddr {
    match address {
        IpAddr::V6(address) => address
            .to_ipv4_mapped()
            .map(IpAddr::V4)
            .unwrap_or(IpAddr::V6(address)),
        address => address,
    }
}

fn in_cidr(address: IpAddr, network: IpAddr, prefix: u8) -> bool {
    match (address, network) {
        (IpAddr::V4(address), IpAddr::V4(network)) => {
            if prefix > 32 {
                return false;
            }
            let mask = if prefix == 0 {
                0
            } else {
                u32::MAX << (32 - prefix)
            };
            u32::from(address) & mask == u32::from(network) & mask
        }
        (IpAddr::V6(address), IpAddr::V6(network)) => {
            if prefix > 128 {
                return false;
            }
            let mask = if prefix == 0 {
                0
            } else {
                u128::MAX << (128 - prefix)
            };
            u128::from(address) & mask == u128::from(network) & mask
        }
        (IpAddr::V6(address), IpAddr::V4(network)) => address
            .to_ipv4_mapped()
            .is_some_and(|address| in_cidr(IpAddr::V4(address), IpAddr::V4(network), prefix)),
        (IpAddr::V4(address), IpAddr::V6(network)) => in_cidr(
            IpAddr::V6(address.to_ipv6_mapped()),
            IpAddr::V6(network),
            prefix,
        ),
    }
}

fn is_unique_local(address: IpAddr) -> bool {
    match normalize_mapped(address) {
        IpAddr::V4(address) => {
            let [first, second, _, _] = address.octets();
            first == 10
                || first == 172 && (16..32).contains(&second)
                || first == 192 && second == 168
        }
        IpAddr::V6(address) => (address.segments()[0] & 0xfe00) == 0xfc00,
    }
}

fn is_link_local(address: IpAddr) -> bool {
    match normalize_mapped(address) {
        IpAddr::V4(address) => address.is_link_local(),
        IpAddr::V6(address) => (address.segments()[0] & 0xffc0) == 0xfe80,
    }
}

impl TrustedProxy {
    pub fn matches(&self, address: IpAddr) -> bool {
        match self {
            Self::Loopback => match address {
                IpAddr::V4(address) => address.octets()[0] == 127,
                IpAddr::V6(address) => {
                    address == Ipv6Addr::LOCALHOST
                        || address
                            .to_ipv4_mapped()
                            .is_some_and(|address| address.octets()[0] == 127)
                }
            },
            Self::LinkLocal => is_link_local(address),
            Self::UniqueLocal => is_unique_local(address),
            Self::Address(trusted) => *trusted == normalize_mapped(address),
            Self::Cidr {
                address: network,
                prefix,
            } => in_cidr(address, *network, *prefix),
        }
    }
}

pub fn client_address(
    peer: IpAddr,
    forwarded_for: Option<&str>,
    trusted: &[TrustedProxy],
) -> IpAddr {
    let is_trusted = |address: IpAddr| trusted.iter().any(|proxy| proxy.matches(address));

    if !is_trusted(peer) {
        return peer;
    }

    let Some(forwarded_for) = forwarded_for else {
        return peer;
    };

    let Ok(hops) = forwarded_for
        .split(',')
        .map(|hop| hop.trim().parse::<IpAddr>())
        .collect::<Result<Vec<_>, _>>()
    else {
        return peer;
    };

    for hop in hops.iter().rev() {
        if !is_trusted(*hop) {
            return *hop;
        }
    }

    hops.first().copied().unwrap_or(peer)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env<const N: usize>(vars: [(&str, &str); N]) -> Env {
        vars.into_iter().collect()
    }

    fn ip(address: &str) -> IpAddr {
        address.parse().expect("valid address")
    }

    #[test]
    fn defaults_to_loopback_and_uniquelocal() {
        assert_eq!(
            trusted_proxies(&env([])).unwrap(),
            vec![TrustedProxy::Loopback, TrustedProxy::UniqueLocal]
        );
        assert_eq!(
            trusted_proxies(&env([("TRUSTED_PROXY_IP", "")])).unwrap(),
            vec![TrustedProxy::Loopback, TrustedProxy::UniqueLocal]
        );
    }

    #[test]
    fn splits_on_commas_and_whitespace() {
        let expected = vec![
            TrustedProxy::Address(ip("10.0.0.1")),
            TrustedProxy::Address(ip("10.0.0.2")),
        ];
        for raw in [
            "10.0.0.1,10.0.0.2",
            "10.0.0.1, 10.0.0.2",
            "10.0.0.1 10.0.0.2",
            "10.0.0.1  ,  10.0.0.2",
        ] {
            assert_eq!(
                trusted_proxies(&env([("TRUSTED_PROXY_IP", raw)])).unwrap(),
                expected,
                "failed for {raw:?}"
            );
        }
    }

    #[test]
    fn parses_cidr_entries() {
        assert_eq!(
            trusted_proxies(&env([("TRUSTED_PROXY_IP", "10.0.0.0/8")])).unwrap(),
            vec![TrustedProxy::Cidr {
                address: ip("10.0.0.0"),
                prefix: 8
            }]
        );
    }

    #[test]
    fn loopback_matches_the_whole_127_range() {
        let proxy = TrustedProxy::Loopback;
        assert!(proxy.matches(ip("127.0.0.1")));
        assert!(proxy.matches(ip("127.1.2.3")));
        assert!(proxy.matches(ip("::1")));
        assert!(!proxy.matches(ip("10.0.0.1")));
        assert!(!proxy.matches(ip("8.8.8.8")));
    }

    #[test]
    fn uniquelocal_matches_private_ranges() {
        let proxy = TrustedProxy::UniqueLocal;
        for address in ["10.0.0.1", "172.16.0.1", "192.168.1.1", "fd00::1"] {
            assert!(
                proxy.matches(ip(address)),
                "{address} should be unique-local"
            );
        }
        for address in [
            "8.8.8.8",
            "1.1.1.1",
            "100.64.0.1",
            "169.254.1.1",
            "fe80::1",
            "2001:4860:4860::8888",
        ] {
            assert!(!proxy.matches(ip(address)), "{address} should not be");
        }
    }

    #[test]
    fn linklocal_and_ipv4_mapped_addresses_match_proxy_addr() {
        let linklocal = TrustedProxy::LinkLocal;
        assert!(linklocal.matches(ip("169.254.1.1")));
        assert!(linklocal.matches(ip("fe80::1")));
        assert!(linklocal.matches(ip("::ffff:169.254.1.1")));
        assert!(!linklocal.matches(ip("10.0.0.1")));

        let loopback = TrustedProxy::Loopback;
        assert!(loopback.matches(ip("::ffff:127.0.0.1")));
        let unique_local = TrustedProxy::UniqueLocal;
        assert!(unique_local.matches(ip("::ffff:10.0.0.1")));
        let address = TrustedProxy::Address(ip("127.0.0.1"));
        assert!(address.matches(ip("::ffff:127.0.0.1")));
    }

    #[test]
    fn accepts_ipv4_netmasks_and_rejects_invalid_entries() {
        assert_eq!(
            trusted_proxies(&env([("TRUSTED_PROXY_IP", "10.0.0.0/255.0.0.0")])).unwrap(),
            vec![TrustedProxy::Cidr {
                address: ip("10.0.0.0"),
                prefix: 8,
            }]
        );
        assert!(trusted_proxies(&env([("TRUSTED_PROXY_IP", "not-an-ip")])).is_err());
        assert!(trusted_proxies(&env([("TRUSTED_PROXY_IP", "10.0.0.0/0")])).is_err());
        assert!(trusted_proxies(&env([("TRUSTED_PROXY_IP", " 10.0.0.1")])).is_err());
    }

    #[test]
    fn cidr_matching() {
        let proxy = TrustedProxy::Cidr {
            address: ip("10.0.0.0"),
            prefix: 8,
        };
        assert!(proxy.matches(ip("10.1.2.3")));
        assert!(!proxy.matches(ip("11.0.0.1")));
        assert!(!proxy.matches(ip("::1")));
    }

    #[test]
    fn an_untrusted_peer_is_the_client() {
        let trusted = trusted_proxies(&env([])).unwrap();
        assert_eq!(
            client_address(ip("8.8.8.8"), Some("1.2.3.4"), &trusted),
            ip("8.8.8.8")
        );
    }

    #[test]
    fn walks_back_through_trusted_hops() {
        let trusted = trusted_proxies(&env([])).unwrap();
        assert_eq!(
            client_address(ip("127.0.0.1"), Some("203.0.113.7, 10.0.0.5"), &trusted),
            ip("203.0.113.7")
        );
    }

    #[test]
    fn a_forged_header_cannot_reach_past_the_client_hop() {
        let trusted = trusted_proxies(&env([])).unwrap();
        assert_eq!(
            client_address(ip("127.0.0.1"), Some("1.1.1.1, 203.0.113.7"), &trusted),
            ip("203.0.113.7")
        );
        assert_eq!(
            client_address(ip("127.0.0.1"), Some("not-an-address, 10.0.0.1"), &trusted),
            ip("127.0.0.1")
        );
    }

    #[test]
    fn falls_back_to_the_peer_without_a_header() {
        let trusted = trusted_proxies(&env([])).unwrap();
        assert_eq!(
            client_address(ip("127.0.0.1"), None, &trusted),
            ip("127.0.0.1")
        );
    }

    #[test]
    fn all_hops_trusted_yields_the_leftmost() {
        let trusted = trusted_proxies(&env([])).unwrap();
        assert_eq!(
            client_address(ip("127.0.0.1"), Some("10.0.0.1, 10.0.0.2"), &trusted),
            ip("10.0.0.1")
        );
    }
}
