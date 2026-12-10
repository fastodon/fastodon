use mastodon::vendor::ruby_datetime::{
    datetime_iso8601, time_iso8601, time_iso8601_millis, GREGORIAN_REFORM_SECONDS,
};
use serde_json::Value;

#[test]
fn both_formatters_match_ruby() {
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/iso8601_format.json")).expect("fixture");
    let cases = fixture["cases"].as_array().expect("cases");
    assert!(cases.len() >= 20);
    let mut divergent = 0usize;

    for case in cases {
        let epoch = case["seconds"].as_i64().expect("seconds");
        let nanos = case["nsec"].as_u64().expect("nsec") as u32;
        let label = format!("{epoch}.{nanos:09}");

        assert_eq!(
            time_iso8601(epoch).as_deref(),
            case["time_iso8601"].as_str(),
            "{label}: Time#iso8601"
        );
        assert_eq!(
            time_iso8601_millis(epoch, nanos).as_deref(),
            case["time_iso8601_3"].as_str(),
            "{label}: Time#iso8601(3)"
        );
        if epoch < GREGORIAN_REFORM_SECONDS {
            assert_eq!(datetime_iso8601(epoch), None, "{label}: before the reform");
            assert_ne!(
                case["datetime_iso8601"].as_str(),
                case["time_iso8601"]
                    .as_str()
                    .map(|value| value.trim_end_matches('Z')),
                "{label}: the two formatters should disagree here"
            );
            divergent += 1;
        } else {
            assert_eq!(
                datetime_iso8601(epoch).as_deref(),
                case["datetime_iso8601"].as_str(),
                "{label}: DateTime#iso8601"
            );
        }
        assert_eq!(
            time_iso8601(epoch).as_deref(),
            case["time_with_zone_iso8601"].as_str(),
            "{label}: TimeWithZone#iso8601"
        );
    }
    assert!(divergent >= 3, "only {divergent} pre-reform rows");
}
