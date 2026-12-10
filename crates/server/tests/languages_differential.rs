use mastodon::app::helpers::languages_helper as lh;
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/languages_differential.json"))
        .expect("valid fixture JSON")
}

fn opt(v: &Value) -> Option<String> {
    match v {
        Value::Null => None,
        Value::String(s) => Some(s.clone()),
        other => panic!("expected string or null, got {other:?}"),
    }
}

#[test]
fn value_helpers_match_ruby() {
    let fx = fixture();
    let generic_none = fx["generic_none"].as_str().unwrap();

    for case in fx["cases"].as_array().unwrap() {
        let input = case["input"].as_str();

        assert_eq!(
            lh::valid_locale(input),
            case["valid"].as_bool().unwrap(),
            "valid_locale({input:?})"
        );
        assert_eq!(
            lh::valid_locale_or_nil(input),
            opt(&case["valid_or_nil"]),
            "valid_locale_or_nil({input:?})"
        );
        assert_eq!(
            lh::native_locale_name(input, generic_none),
            case["native"].as_str().unwrap(),
            "native_locale_name({input:?})"
        );
        assert_eq!(
            lh::standard_locale_name(input, generic_none),
            case["standard"].as_str().unwrap(),
            "standard_locale_name({input:?})"
        );
    }
}

#[test]
fn cascade_matches_ruby() {
    let fx = fixture();
    for case in fx["cascades"].as_array().unwrap() {
        let inputs: Vec<String> = case["inputs"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(opt)
            .collect();
        let refs: Vec<Option<&str>> = case["inputs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str())
            .collect();
        assert_eq!(
            lh::valid_locale_cascade(refs.iter().copied()),
            opt(&case["result"]),
            "valid_locale_cascade({inputs:?})"
        );
    }
}

#[test]
fn sorting_matches_ruby_where_ruby_does_not_raise() {
    let fx = fixture();
    for case in fx["sorted"].as_array().unwrap() {
        let keys: Vec<String> = case["keys"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_string())
            .collect();
        let refs: Vec<&str> = keys.iter().map(String::as_str).collect();
        let got = lh::sorted_locale_keys(&refs);

        match &case["sorted"] {
            Value::String(err) => {
                assert_eq!(err, "!ERROR:ArgumentError", "unexpected error marker");
                assert!(is_permutation(&refs, &got), "port must not lose keys");
                assert_sorted_by_key(&got);
            }
            Value::Array(expected) => {
                let expected: Vec<&str> = expected.iter().map(|v| v.as_str().unwrap()).collect();
                assert!(is_permutation(&refs, &got), "port must be a permutation");
                let got_keys: Vec<String> =
                    got.iter().map(|k| lh::locale_name_for_sorting(k)).collect();
                let exp_keys: Vec<String> = expected
                    .iter()
                    .map(|k| lh::locale_name_for_sorting(k))
                    .collect();
                assert_eq!(got_keys, exp_keys, "sort-key sequence must match Ruby");
                assert_sorted_by_key(&got);
            }
            other => panic!("unexpected sorted value {other:?}"),
        }
    }
}

#[test]
fn sort_key_values_match_ruby() {
    let fx = fixture();
    for (locale, expected) in fx["sort_keys"].as_object().unwrap() {
        assert_eq!(
            &lh::locale_name_for_sorting(locale),
            expected.as_str().unwrap(),
            "locale_name_for_sorting({locale:?})"
        );
    }
}

#[test]
fn available_locale_or_nil_matches_ruby() {
    let fx = fixture();
    let available: Vec<&str> = fx["available_locales"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();

    for case in fx["available_cases"].as_array().unwrap() {
        let input = case["input"].as_str().unwrap();
        assert_eq!(
            lh::available_locale_or_nil(Some(input), &available),
            opt(&case["result"]),
            "available_locale_or_nil({input:?})"
        );
    }
}

fn is_permutation(a: &[&str], b: &[&str]) -> bool {
    let mut a: Vec<&str> = a.to_vec();
    let mut b: Vec<&str> = b.to_vec();
    a.sort_unstable();
    b.sort_unstable();
    a == b
}

fn assert_sorted_by_key(keys: &[&str]) {
    let sort_keys: Vec<String> = keys
        .iter()
        .map(|k| lh::locale_name_for_sorting(k))
        .collect();
    assert!(
        sort_keys.windows(2).all(|w| w[0] <= w[1]),
        "output not sorted by locale_name_for_sorting: {sort_keys:?}"
    );
}
