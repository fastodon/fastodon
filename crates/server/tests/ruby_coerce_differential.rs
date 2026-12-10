use mastodon::vendor::ruby_coerce::{to_f, to_i};
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/ruby_coerce.json")).expect("valid JSON")
}

#[test]
fn to_i_and_to_f_match_ruby() {
    for case in fixture()["cases"].as_array().unwrap() {
        let input = case["in"].as_str().unwrap();
        assert_eq!(
            to_i(input),
            case["to_i"].as_i64().unwrap(),
            "to_i({input:?})"
        );
        let want: f64 = case["to_f"].as_str().unwrap().parse().unwrap();
        assert_eq!(to_f(input), want, "to_f({input:?})");
    }
}
