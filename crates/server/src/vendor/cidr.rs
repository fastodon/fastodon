use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

pub const MAX_IPV4_PREFIX: u8 = 32;
pub const MAX_IPV6_PREFIX: u8 = 128;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Cidr {
    network: IpAddr,
    prefix: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError(pub String);

impl Cidr {
    pub fn new(address: IpAddr, prefix: u8) -> Self {
        match address {
            IpAddr::V4(v4) => {
                let prefix = prefix.min(MAX_IPV4_PREFIX);
                let bits = u32::from(v4);
                let masked = if prefix == 0 {
                    0
                } else {
                    bits & (!0u32 << (MAX_IPV4_PREFIX - prefix))
                };
                Self {
                    network: IpAddr::V4(Ipv4Addr::from(masked)),
                    prefix,
                }
            }
            IpAddr::V6(v6) => {
                let prefix = prefix.min(MAX_IPV6_PREFIX);
                let bits = u128::from(v6);
                let masked = if prefix == 0 {
                    0
                } else {
                    bits & (!0u128 << (MAX_IPV6_PREFIX - prefix))
                };
                Self {
                    network: IpAddr::V6(Ipv6Addr::from(masked)),
                    prefix,
                }
            }
        }
    }

    pub fn parse(text: &str) -> Result<Self, ParseError> {
        let (address, prefix) = match text.split_once('/') {
            Some((address, prefix)) => (address, Some(prefix)),
            None => (text, None),
        };

        let address: IpAddr = address
            .parse()
            .map_err(|_| ParseError(format!("invalid address in {text:?}")))?;

        let prefix = match prefix {
            None => match address {
                IpAddr::V4(_) => MAX_IPV4_PREFIX,
                IpAddr::V6(_) => MAX_IPV6_PREFIX,
            },
            Some(prefix) if prefix.contains(['.', ':']) => {
                let mask: IpAddr = prefix
                    .parse()
                    .map_err(|_| ParseError(format!("invalid prefix in {text:?}")))?;
                match (address, mask) {
                    (IpAddr::V4(_), IpAddr::V4(mask)) => {
                        let bits = u32::from(mask);
                        let leading = bits.leading_ones() as u8;
                        let expected = if leading == 0 {
                            0
                        } else {
                            u32::MAX << (MAX_IPV4_PREFIX - leading)
                        };
                        if bits != expected {
                            return Err(ParseError(format!("invalid prefix in {text:?}")));
                        }
                        leading
                    }
                    (IpAddr::V6(_), IpAddr::V6(mask)) => {
                        let bits = u128::from(mask);
                        let leading = bits.leading_ones() as u8;
                        let expected = if leading == 0 {
                            0
                        } else {
                            u128::MAX << (MAX_IPV6_PREFIX - leading)
                        };
                        if bits != expected {
                            return Err(ParseError(format!("invalid prefix in {text:?}")));
                        }
                        leading
                    }
                    _ => return Err(ParseError(format!("invalid prefix in {text:?}"))),
                }
            }
            Some(prefix) => {
                if prefix.len() > 1 && prefix.starts_with('0') {
                    return Err(ParseError(format!("invalid prefix in {text:?}")));
                }
                prefix
                    .parse::<u8>()
                    .map_err(|_| ParseError(format!("invalid prefix in {text:?}")))?
            }
        };

        let maximum = match address {
            IpAddr::V4(_) => MAX_IPV4_PREFIX,
            IpAddr::V6(_) => MAX_IPV6_PREFIX,
        };
        if prefix > maximum {
            return Err(ParseError(format!("invalid prefix in {text:?}")));
        }

        Ok(Self::new(address, prefix))
    }

    /// `IPAddr.new(text)`: like [`Cidr::parse`], but the address may also be a bracketed
    /// (`[::1]`) or zone-qualified (`fe80::1%eth0`) IPv6 address.
    pub fn parse_ipaddr(text: &str) -> Result<Self, ParseError> {
        let (mut address, prefix) = match text.split_once('/') {
            Some((address, prefix)) => (address, Some(prefix)),
            None => (text, None),
        };
        let mut ipv6_only = false;
        if let Some(inner) = address
            .strip_prefix('[')
            .and_then(|rest| rest.strip_suffix(']'))
            .filter(|inner| !inner.contains('\n'))
        {
            address = inner;
            ipv6_only = true;
        }
        if let Some((head, zone)) = address.rsplit_once('%') {
            if !zone.is_empty()
                && zone.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                && !head.contains('\n')
            {
                address = head;
                ipv6_only = true;
            }
        }
        if ipv6_only && address.parse::<Ipv6Addr>().is_err() {
            return Err(ParseError(format!("invalid address in {text:?}")));
        }
        match prefix {
            Some(prefix) => Self::parse(&format!("{address}/{prefix}")),
            None => Self::parse(address),
        }
    }

    pub fn prefix(self) -> u8 {
        self.prefix
    }

    pub fn network(self) -> IpAddr {
        self.network
    }

    pub fn is_host(self) -> bool {
        match self.network {
            IpAddr::V4(_) => self.prefix == MAX_IPV4_PREFIX,
            IpAddr::V6(_) => self.prefix == MAX_IPV6_PREFIX,
        }
    }

    pub fn contains(self, address: IpAddr) -> bool {
        match (self.network, address) {
            (IpAddr::V4(network), IpAddr::V4(address)) => {
                let shift = MAX_IPV4_PREFIX - self.prefix;
                shift == MAX_IPV4_PREFIX
                    || (u32::from(network) >> shift) == (u32::from(address) >> shift)
            }
            (IpAddr::V6(network), IpAddr::V6(address)) => {
                let shift = MAX_IPV6_PREFIX - self.prefix;
                shift == MAX_IPV6_PREFIX
                    || (u128::from(network) >> shift) == (u128::from(address) >> shift)
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(text: &str) -> IpAddr {
        text.parse().expect("valid address")
    }

    #[test]
    fn masks_host_bits_like_ipaddr_new() {
        let cidr = Cidr::parse("192.168.1.5/24").unwrap();
        assert_eq!(cidr.network(), ip("192.168.1.0"));
        assert_eq!(cidr.prefix(), 24);
    }

    #[test]
    fn a_bare_address_is_a_host_route() {
        assert!(Cidr::parse("189.45.86.3").unwrap().is_host());
        assert!(Cidr::parse("::1").unwrap().is_host());
        assert!(!Cidr::parse("20.4.0.0/16").unwrap().is_host());
        assert!(!Cidr::parse("fc00::/7").unwrap().is_host());
    }

    #[test]
    fn containment() {
        let cidr = Cidr::parse("20.4.0.0/16").unwrap();
        assert!(cidr.contains(ip("20.4.45.7")));
        assert!(cidr.contains(ip("20.4.0.0")));
        assert!(cidr.contains(ip("20.4.255.255")));
        assert!(!cidr.contains(ip("20.5.0.0")));
    }

    #[test]
    fn families_never_mix() {
        assert!(!Cidr::parse("0.0.0.0/8").unwrap().contains(ip("::1")));
        assert!(!Cidr::parse("fc00::/7").unwrap().contains(ip("10.0.0.1")));
    }

    #[test]
    fn a_zero_prefix_covers_everything_in_its_family() {
        let all = Cidr::parse("0.0.0.0/0").unwrap();
        assert!(all.contains(ip("1.2.3.4")));
        assert!(all.contains(ip("255.255.255.255")));
        assert!(!all.contains(ip("::1")));
    }
}
