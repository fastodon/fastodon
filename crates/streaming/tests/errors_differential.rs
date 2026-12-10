use mastodon_streaming::errors::{
    extract_status_and_message, StreamingError, UNEXPECTED_ERROR_MESSAGE,
};

#[test]
fn errors_match_the_generated_javascript_fixture() {
    for line in include_str!("fixtures/errors.tsv").lines() {
        let (kind, expected) = line.split_once('\t').unwrap();
        let expected: serde_json::Value = serde_json::from_str(expected).unwrap();

        if kind == "constant" {
            assert_eq!(serde_json::json!(UNEXPECTED_ERROR_MESSAGE), expected);
            continue;
        }

        let error = match kind {
            "request" => Some(StreamingError::Request("Bad request".to_owned())),
            "authentication" => Some(StreamingError::Authentication("Bad token".to_owned())),
            "error" | "object" | "null" => None,
            _ => panic!("unknown fixture kind {kind}"),
        };
        let (status_code, error_message) = extract_status_and_message(error.as_ref());
        assert_eq!(
            serde_json::json!({
                "statusCode": status_code,
                "errorMessage": error_message,
            }),
            expected,
            "{kind}",
        );
    }
}
