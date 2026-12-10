use mastodon::models::account_reach_filter::{
    self, AccountReachFilter, BATCH_SIZE, BLOOM_FILTER_TARGET_CAPACITIES,
    TARGET_FALSE_POSITIVE_RATE,
};
use mastodon::vendor::bloom_fit::BloomFit;
use mastodon::vendor::{hex, msgpack};
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/account_reach_filter.json")).expect("valid JSON")
}

fn summary(filters: &[BloomFit]) -> Value {
    filters
        .iter()
        .map(|filter| serde_json::json!([filter.m(), filter.k(), filter.set_bits()]))
        .collect()
}

fn reach_filter() -> AccountReachFilter {
    AccountReachFilter {
        id: 1,
        account_id: 1,
        salt: "abcd".to_owned(),
        saturated: false,
        bloom_filters: Vec::new(),
    }
}

fn hosts(count: usize) -> Vec<String> {
    (0..count)
        .map(|index| format!("host{index}.example"))
        .collect()
}

#[test]
fn bloom_fit_matches_the_gem() {
    let fixture = fixture();
    for (size, capacity) in fixture["sizes"]
        .as_array()
        .unwrap()
        .iter()
        .zip(BLOOM_FILTER_TARGET_CAPACITIES)
    {
        let filter = BloomFit::new(capacity, TARGET_FALSE_POSITIVE_RATE).unwrap();
        assert_eq!(size["capacity"], capacity);
        assert_eq!(size["m"], filter.m());
        assert_eq!(size["k"], filter.k());
        assert_eq!(size["bytes"], filter.bitmap().len());
    }

    let bloom = &fixture["bloom"];
    let mut filter = BloomFit::new(50, 0.0001).unwrap();
    for key in bloom["keys"].as_array().unwrap() {
        filter.add(key.as_str().unwrap());
    }
    assert_eq!(hex::lower(filter.bitmap()), bloom["bitmap"]);
    assert_eq!(bloom["set_bits"], filter.set_bits());
    for (key, expected) in bloom["probes"].as_object().unwrap() {
        assert_eq!(filter.include(key), expected.as_bool().unwrap(), "{key}");
    }
    let packed = msgpack::pack(&filter.marshal_dump());
    assert_eq!(hex::lower(&packed), bloom["msgpack"]);

    let legacy = account_reach_filter::load_bloom_filters(Some(&packed)).unwrap();
    assert_eq!(summary(&legacy), fixture["legacy_filters"]);
}

#[test]
fn adding_hosts_grows_and_saturates_like_the_model() {
    let fixture = fixture();
    for case in fixture["reach"].as_array().unwrap() {
        let count = case["hosts"].as_u64().unwrap() as usize;
        let mut filter = reach_filter();
        for batch in hosts(count).chunks(BATCH_SIZE) {
            filter.add(batch);
        }
        assert_eq!(case["saturated"], filter.saturated, "{count}");
        assert_eq!(summary(&filter.bloom_filters), case["filters"], "{count}");
        let dump = account_reach_filter::dump_bloom_filters(&filter.bloom_filters);
        let digest = dump.map(|bytes| hex::lower(&openssl::sha::sha256(&bytes)));
        assert_eq!(
            digest.map_or(Value::Null, Value::String),
            case["dump_sha256"],
            "{count}"
        );
        for (host, expected) in case["probes"].as_object().unwrap() {
            assert_eq!(
                filter.include(host),
                expected.as_bool().unwrap(),
                "{count} {host}"
            );
        }
    }

    let mut small = reach_filter();
    small.add(&hosts(3));
    let dump = account_reach_filter::dump_bloom_filters(&small.bloom_filters).unwrap();
    assert_eq!(hex::lower(&dump), fixture["small_dump"]);
    assert_eq!(
        account_reach_filter::load_bloom_filters(Some(&dump)).unwrap(),
        small.bloom_filters
    );
}
