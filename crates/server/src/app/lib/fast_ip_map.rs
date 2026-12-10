use std::collections::HashSet;
use std::net::IpAddr;

use crate::vendor::cidr::Cidr;

#[derive(Debug, Clone, Default)]
pub struct FastIpMap {
    fast_lookup: HashSet<IpAddr>,
    ranges: Vec<Cidr>,
}

impl FastIpMap {
    pub fn new(addresses: impl IntoIterator<Item = Cidr>) -> Self {
        let mut fast_lookup = HashSet::new();
        let mut ranges = Vec::new();

        for address in addresses {
            if address.is_host() {
                fast_lookup.insert(address.network());
            } else {
                ranges.push(address);
            }
        }

        ranges.sort_by_key(|range| range.prefix());

        Self {
            fast_lookup,
            ranges,
        }
    }

    pub fn contains(&self, address: IpAddr) -> bool {
        self.fast_lookup.contains(&address)
            || self.ranges.iter().any(|range| range.contains(address))
    }
}

impl FromIterator<Cidr> for FastIpMap {
    fn from_iter<T: IntoIterator<Item = Cidr>>(iter: T) -> Self {
        Self::new(iter)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(entries: &[&str]) -> FastIpMap {
        FastIpMap::new(entries.iter().map(|e| Cidr::parse(e).expect("valid CIDR")))
    }

    fn ip(text: &str) -> IpAddr {
        text.parse().expect("valid address")
    }

    mod rspec_parity {
        use super::*;

        fn subject() -> FastIpMap {
            map(&["20.4.0.0/16", "145.22.30.0/24", "189.45.86.3"])
        }

        #[test]
        fn returns_true_for_an_exact_match() {
            assert!(subject().contains(ip("189.45.86.3")));
        }

        #[test]
        fn returns_true_for_a_range_match() {
            assert!(subject().contains(ip("20.4.45.7")));
        }

        #[test]
        fn returns_false_for_no_match() {
            assert!(!subject().contains(ip("145.22.40.64")));
        }
    }

    #[test]
    fn an_empty_map_matches_nothing() {
        assert!(!map(&[]).contains(ip("1.2.3.4")));
    }

    #[test]
    fn ranges_are_ordered_widest_first() {
        let map = map(&["10.0.0.0/24", "10.0.0.0/8", "10.0.0.0/16"]);
        let prefixes: Vec<_> = map.ranges.iter().map(|r| r.prefix()).collect();
        assert_eq!(prefixes, vec![8, 16, 24]);
    }

    #[test]
    fn host_routes_go_to_the_hash_and_ranges_to_the_list() {
        let map = map(&["1.2.3.4", "::1", "10.0.0.0/8", "fc00::/7"]);
        assert_eq!(map.fast_lookup.len(), 2);
        assert_eq!(map.ranges.len(), 2);
    }

    #[test]
    fn handles_both_families() {
        let map = map(&["2001:db8::/32", "192.168.0.0/16"]);
        assert!(map.contains(ip("2001:db8::1")));
        assert!(map.contains(ip("192.168.1.1")));
        assert!(!map.contains(ip("2001:db9::1")));
        assert!(!map.contains(ip("192.169.1.1")));
        assert!(!map.contains(ip("10.0.0.1")));
    }

    #[test]
    fn exact_and_range_paths_are_both_consulted() {
        let map = map(&["1.2.3.4", "5.6.7.0/24"]);
        assert!(map.contains(ip("1.2.3.4")));
        assert!(map.contains(ip("5.6.7.99")));
        assert!(!map.contains(ip("1.2.3.5")));
    }
}
