use mastodon_streaming::utils::{
    first_param, fold_to_ascii, is_truthy_value, normalize_hashtag, parse_int_from_env_value,
};
use serde_json::Value;

#[test]
fn every_utils_export_matches_the_generated_javascript_fixture() {
    for (line_number, line) in include_str!("fixtures/utils.tsv").lines().enumerate() {
        let mut columns = line.splitn(3, '\t');
        let operation = columns.next().unwrap();
        let input: Value = serde_json::from_str(columns.next().unwrap()).unwrap();
        let expected: Value = serde_json::from_str(columns.next().unwrap()).unwrap();

        let actual = match operation {
            "truthy" => Value::Bool(is_truthy_value(&input)),
            "first" => first_param(&input)
                .map(Value::String)
                .unwrap_or(Value::Null),
            "integer" => {
                let input = input.as_str().unwrap();
                match parse_int_from_env_value(Some(input), 9, "PORT") {
                    Ok(value) => Value::from(value),
                    Err(error) => serde_json::json!({ "error": error }),
                }
            }
            "fold" => Value::String(fold_to_ascii(input.as_str().unwrap())),
            "normalize" => Value::String(normalize_hashtag(input.as_str().unwrap())),
            _ => panic!("unknown operation {operation:?}"),
        };

        assert_eq!(actual, expected, "fixture line {}", line_number + 1);
    }
}
