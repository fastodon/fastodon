use mastodon::vendor::active_model::{cast, cast_value, Value as BooleanValue};
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/active_model.json")).expect("valid JSON")
}

#[test]
fn complete_value_domain_matches_ruby() {
    let fixture = fixture();
    let cases = fixture["typed_cases"].as_array().unwrap();
    assert_eq!(cases.len(), 14);

    for case in cases {
        let value = match case["type"].as_str().unwrap() {
            "nil" => BooleanValue::Nil,
            "boolean" => BooleanValue::Bool(case["input"].as_bool().unwrap()),
            "integer" => BooleanValue::Integer(case["input"].as_i64().unwrap()),
            "float" => BooleanValue::Float(case["input"].as_f64().unwrap()),
            "symbol" => BooleanValue::Symbol(case["input"].as_str().unwrap()),
            "array" | "hash" => BooleanValue::Other,
            kind => panic!("unknown fixture kind {kind}"),
        };
        let expected = case["cast"].as_bool();
        assert_eq!(cast_value(value), expected, "{case}");
    }
}

#[test]
fn cast_matches_ruby() {
    let fixture = fixture();
    let cases = fixture["cases"].as_array().unwrap();
    assert!(!cases.is_empty());
    for case in cases {
        let input = case["input"].as_str();
        let want = match &case["cast"] {
            Value::Null => None,
            v => Some(v.as_bool().unwrap()),
        };
        assert_eq!(cast(input), want, "cast({input:?})");
    }
}

#[test]
fn integer_matches_ruby() {
    use mastodon::vendor::active_model::{
        cast_integer, serialize_integer, CastInteger, RangeError,
    };

    let fixture = fixture();
    let cases = fixture["integer_cases"].as_array().unwrap();
    assert!(!cases.is_empty());

    let mut saw_range_error = 0;
    let mut saw_cast_serialize_disagreement = 0;

    for case in cases {
        let input = case["input"].as_str().unwrap();

        let cast_spec = &case["cast"];
        assert!(
            cast_spec["raised"].is_null(),
            "cast never raises: {input:?}"
        );
        let got_cast = cast_integer(input);
        match cast_spec["value"].as_i64() {
            Some(want) => assert_eq!(got_cast, Some(CastInteger::In(want)), "cast({input:?})"),
            None if cast_spec["value"].is_null() => {
                assert_eq!(got_cast, None, "cast({input:?})");
            }
            None => assert_eq!(
                got_cast,
                Some(CastInteger::OutOfRange),
                "cast({input:?}) should be out of range"
            ),
        }

        let serialize_spec = &case["serialize"];
        let got = serialize_integer(input);
        if let Some(raised) = serialize_spec["raised"].as_str() {
            assert_eq!(raised, "ActiveModel::RangeError", "{input:?}");
            assert_eq!(got, Err(RangeError), "serialize({input:?})");
            saw_range_error += 1;
        } else {
            let want = serialize_spec["value"].as_i64();
            assert_eq!(got, Ok(want), "serialize({input:?})");
        }

        if matches!(got_cast, Some(CastInteger::In(_))) && matches!(got, Ok(None)) {
            saw_cast_serialize_disagreement += 1;
        }
    }

    assert!(saw_range_error >= 3, "the out-of-range rows are gone");
    assert!(
        saw_cast_serialize_disagreement >= 4,
        "the corpus no longer separates cast from serialize"
    );
}
