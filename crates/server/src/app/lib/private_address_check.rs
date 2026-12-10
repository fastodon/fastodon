use std::net::IpAddr;
use std::sync::OnceLock;

use crate::vendor::cidr::Cidr;

const CIDR_LIST: [&str; 24] = [
    "0.0.0.0/8",
    "100.64.0.0/10",
    "172.16.0.0/12",
    "192.0.0.0/24",
    "192.0.2.0/24",
    "192.88.99.0/24",
    "198.18.0.0/15",
    "198.51.100.0/24",
    "203.0.113.0/24",
    "224.0.0.0/4",
    "240.0.0.0/4",
    "255.255.255.255",
    "::/128",
    "64:ff9b::/96",
    "64:ff9b:1::/48",
    "100::/64",
    "2001::/32",
    "2001:10::/28",
    "2001:20::/28",
    "2001:db8::/32",
    "2002::/16",
    "fc00::/7",
    "3fff::/20",
    "ff00::/8",
];

fn cidr_list() -> &'static [Cidr] {
    static LIST: OnceLock<Vec<Cidr>> = OnceLock::new();
    LIST.get_or_init(|| {
        CIDR_LIST
            .iter()
            .map(|entry| Cidr::parse(entry).expect("CIDR_LIST entries are valid"))
            .collect()
    })
}

fn is_private(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(v4) => v4.is_private(),
        IpAddr::V6(v6) => (v6.segments()[0] & 0xfe00) == 0xfc00,
    }
}

fn is_loopback(address: IpAddr) -> bool {
    address.is_loopback()
}

fn is_link_local(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(v4) => v4.is_link_local(),
        IpAddr::V6(v6) => (v6.segments()[0] & 0xffc0) == 0xfe80,
    }
}

fn to_native(address: IpAddr) -> IpAddr {
    match address {
        IpAddr::V6(v6) => match v6.to_ipv4() {
            Some(v4) => IpAddr::V4(v4),
            None => address,
        },
        IpAddr::V4(_) => address,
    }
}

pub fn private_address(address: IpAddr) -> bool {
    let address = to_native(address);

    is_private(address)
        || is_loopback(address)
        || is_link_local(address)
        || cidr_list().iter().any(|cidr| cidr.contains(address))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(text: &str) -> IpAddr {
        text.parse().expect("valid address")
    }

    #[test]
    fn rspec_parity_private_addresses() {
        for address in [
            "192.168.1.7",
            "0.0.0.0",
            "127.0.0.1",
            "::ffff:0.0.0.1",
            "::192.168.1.1",
        ] {
            assert!(private_address(ip(address)), "{address} should be private");
        }
    }

    #[test]
    fn rfc1918_and_friends() {
        for address in [
            "10.0.0.1",
            "172.16.0.1",
            "172.31.255.255",
            "192.168.0.1",
            "127.0.0.1",
            "169.254.1.1",
            "100.64.0.1",
            "192.0.2.1",
            "198.18.0.1",
            "203.0.113.1",
            "224.0.0.1",
            "240.0.0.1",
            "255.255.255.255",
        ] {
            assert!(private_address(ip(address)), "{address} should be private");
        }
    }

    #[test]
    fn public_addresses_are_allowed() {
        for address in [
            "8.8.8.8",
            "1.1.1.1",
            "172.32.0.1",
            "192.169.0.1",
            "99.64.0.1",
            "2606:4700::1111",
        ] {
            assert!(!private_address(ip(address)), "{address} should be public");
        }
    }

    #[test]
    fn ipv6_ranges() {
        for address in [
            "::1",
            "::",
            "fc00::1",
            "fd00::1",
            "fe80::1",
            "2001:db8::1",
            "2002::1",
            "ff00::1",
            "64:ff9b::1",
            "100::1",
            "3fff::1",
        ] {
            assert!(private_address(ip(address)), "{address} should be private");
        }
    }

    #[test]
    fn ipv4_mapped_addresses_are_unwrapped_before_checking() {
        for address in [
            "::ffff:127.0.0.1",
            "::ffff:10.0.0.1",
            "::ffff:192.168.1.1",
            "::ffff:169.254.1.1",
            "::ffff:0.0.0.1",
        ] {
            assert!(
                private_address(ip(address)),
                "{address} should be private once unwrapped"
            );
        }

        assert!(!private_address(ip("::ffff:8.8.8.8")));
    }
}
