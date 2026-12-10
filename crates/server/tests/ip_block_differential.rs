use std::net::IpAddr;

use mastodon::app::lib::fast_ip_map::FastIpMap;
use mastodon::models::ip_block::Severity;
use mastodon::models::ip_block::{
    blocked, blocked_ips_map, to_cidr, CACHE_KEY, EXPIRATION_DURATIONS,
};
use mastodon::vendor::cidr::Cidr;

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/");

fn rows(name: &str) -> Vec<Vec<String>> {
    crate::support::corpus::tsv(&format!("{FIXTURES}{name}"))
        .into_iter()
        .skip(1)
        .collect()
}

fn ip(text: &str) -> IpAddr {
    text.parse().expect("valid address")
}

#[test]
fn cache_key_matches_the_ruby_constant() {
    assert_eq!(CACHE_KEY, "blocked_ips");
}

#[test]
fn expiration_durations_match_the_real_model() {
    for row in rows("ip_block_expiration_durations.tsv") {
        let index: usize = row[0].parse().unwrap();
        let seconds: i64 = row[1].parse().unwrap();
        assert_eq!(
            EXPIRATION_DURATIONS[index], seconds,
            "EXPIRATION_DURATIONS[{index}]"
        );
    }
    assert_eq!(
        EXPIRATION_DURATIONS.len(),
        rows("ip_block_expiration_durations.tsv").len()
    );
}

#[test]
fn severity_enum_matches_ipblock_severities() {
    let fixture = rows("ip_block_severities.tsv");
    assert_eq!(fixture.len(), Severity::ALL.len());

    for row in &fixture {
        let name = &row[0];
        let value: i32 = row[1].parse().unwrap();

        let severity = Severity::from_name(name)
            .unwrap_or_else(|| panic!("no Severity for Ruby name {name:?}"));
        assert_eq!(severity.value(), value, "{name}'s value");
        assert_eq!(severity.name(), name, "round trip for {name}");
        assert_eq!(
            Severity::from_value(value),
            Some(severity),
            "from_value({value})"
        );
    }
}

#[test]
fn severity_out_of_range_does_not_crash_on_assignment() {
    let row = &rows("ip_block_severity_out_of_range.tsv")[0];
    let assigned_value: i32 = row[0].parse().unwrap();
    let valid: bool = row[2].parse().unwrap();

    assert_eq!(assigned_value, 1234);
    assert!(
        !valid,
        "1234 is outside the declared severities, so IpBlock#valid? is false"
    );
    assert_eq!(Severity::from_value(assigned_value), None);
}

#[test]
fn to_cidr_matches_real_ipaddr_over_ipv4_and_ipv6() {
    let fixture = rows("ip_block_to_cidr.tsv");
    assert!(
        fixture.len() >= 25,
        "expected the full IPv4+IPv6 matrix, got {}",
        fixture.len()
    );

    for row in fixture {
        let input = &row[0];
        let expected_to_s = &row[1];
        let prefix: u8 = row[2].parse().unwrap();
        let expected_to_cidr = &row[3];

        let cidr = Cidr::parse(input).unwrap_or_else(|e| panic!("{input}: {e:?}"));
        assert_eq!(cidr.prefix(), prefix, "prefix for {input}");

        let got = to_cidr(cidr.network(), prefix);
        assert_eq!(&got, expected_to_cidr, "to_cidr({input})");

        assert_eq!(
            got.trim_end_matches(&format!("/{prefix}")),
            expected_to_s,
            "ip.to_s half of to_cidr({input})"
        );
    }
}

#[test]
fn blocked_delegates_to_fast_ip_map() {
    let no_access = ["20.4.0.0/16", "145.22.30.0/24", "189.45.86.3"]
        .iter()
        .map(|e| Cidr::parse(e).unwrap());
    let map: FastIpMap = blocked_ips_map(no_access);

    assert!(blocked(&map, ip("189.45.86.3")));
    assert!(blocked(&map, ip("20.4.45.7")));
    assert!(!blocked(&map, ip("145.22.40.64")));

    let empty = blocked_ips_map(std::iter::empty());
    assert!(!blocked(&empty, ip("1.2.3.4")));
}

#[test]
fn persistence_facts_agree_with_this_crates_own_cidr_contains() {
    let facts = rows("ip_block_persistence_facts.tsv");
    let by_scenario = |name: &str| facts.iter().find(|r| r[0] == name).unwrap().clone();

    let default_row = by_scenario("new_record_default_severity_is_nil");
    assert_eq!(default_row[1], "nil");
    assert_eq!(Severity::from_value(0), None);

    let masked = by_scenario("masked_write_192_0_2_5_slash_24");
    assert_eq!(masked[1], masked[2]);
    let c = Cidr::parse("192.0.2.5/24").unwrap();
    assert_eq!(to_cidr(c.network(), c.prefix()), masked[1]);

    let host = by_scenario("bare_host_write_192_0_2_9");
    assert_eq!(host[1], "192.0.2.9/32");
    let hc = Cidr::parse("192.0.2.9").unwrap();
    assert_eq!(to_cidr(hc.network(), hc.prefix()), host[1]);

    let containing = by_scenario("containing_operator");
    assert_eq!(containing[1], "true");
    assert_eq!(containing[2], "false");
    let range = Cidr::parse("203.0.113.16/28").unwrap();
    assert!(range.contains(ip("203.0.113.20")));
    assert!(!range.contains(ip("203.0.113.40")));

    let contained_by = by_scenario("contained_by_operator");
    assert_eq!(contained_by[1], "true");
    assert_eq!(contained_by[2], "false");
    let wider = Cidr::parse("203.0.113.0/24").unwrap();
    let narrower = Cidr::parse("203.0.113.16/29").unwrap();
    assert!(wider.contains(range.network()) && range.prefix() >= wider.prefix());
    assert!(!(narrower.contains(range.network()) && range.prefix() >= narrower.prefix()));
}
