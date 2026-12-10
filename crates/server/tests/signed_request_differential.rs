use std::collections::{BTreeMap, HashMap};

use mastodon::app::lib::signed_request::{
    algorithm_supported, build_signed_string, created_time, expires_time, key_id,
    missing_signature_parameters, signature_algorithm, signature_params, signed_headers,
    verify_body_digest, verify_signature_strength, SignatureRequest, SignatureVerificationError,
};
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/signed_request.json")).expect("valid JSON")
}

fn assert_outcome(
    label: &str,
    node: &Value,
    result: Result<String, SignatureVerificationError>,
    fixed_error: Option<&str>,
) {
    if let Some(ok) = node.get("ok") {
        let expected = ok.as_str().unwrap_or("<unit>");
        match result {
            Ok(actual) => assert_eq!(actual, expected, "{label}: ok value"),
            Err(e) => panic!("{label}: expected ok {expected:?}, got error {:?}", e.0),
        }
    } else if let Some(err) = node.get("error") {
        match result {
            Err(e) => assert_eq!(e.0, err.as_str().unwrap(), "{label}: error message"),
            Ok(actual) => panic!("{label}: expected error, got ok {actual:?}"),
        }
    } else if node.get("crash").is_some() {
        let fixed = fixed_error.expect("crash cases need an expected fixed error");
        match result {
            Err(e) => assert_eq!(e.0, fixed, "{label}: fixed rejection"),
            Ok(actual) => panic!("{label}: expected fixed rejection, got ok {actual:?}"),
        }
    } else {
        panic!("{label}: fixture node has neither ok/error/crash: {node}");
    }
}

fn params_from(node: &Value) -> BTreeMap<String, String> {
    node.as_object()
        .unwrap()
        .iter()
        .map(|(k, v)| (k.clone(), v.as_str().unwrap().to_string()))
        .collect()
}

#[test]
fn matches_ruby() {
    let fixture = fixture();
    let cases = fixture["cases"].as_array().unwrap();
    assert!(!cases.is_empty());

    for (i, case) in cases.iter().enumerate() {
        let input = &case["input"];
        let raw_signature = input["signature_header"].as_str().unwrap();
        let sp = &case["signature_params"];

        let parsed = signature_params(raw_signature);
        if let Some(err) = sp.get("error") {
            match parsed {
                Err(e) => assert_eq!(
                    e.0,
                    err.as_str().unwrap(),
                    "case {i}: signature_params error"
                ),
                Ok(_) => panic!("case {i}: expected signature_params error"),
            }
            continue;
        }

        let params =
            parsed.unwrap_or_else(|e| panic!("case {i}: signature_params errored: {:?}", e.0));
        assert_eq!(
            params,
            params_from(&sp["ok"]),
            "case {i}: signature_params contents"
        );

        assert_eq!(key_id(&params), case["key_id"].as_str(), "case {i}: key_id");
        assert_eq!(
            signature_algorithm(&params),
            case["signature_algorithm"].as_str().unwrap(),
            "case {i}: signature_algorithm"
        );
        assert_eq!(
            algorithm_supported(&params),
            case["algorithm_supported"].as_bool().unwrap(),
            "case {i}: algorithm_supported"
        );
        let expected_missing = case["missing_signature_parameters"].as_array().map(|a| {
            a.iter()
                .map(|v| v.as_str().unwrap().to_string())
                .collect::<Vec<_>>()
        });
        let actual_missing = missing_signature_parameters(&params)
            .map(|arr| arr.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(actual_missing, expected_missing, "case {i}: missing params");

        let expected_headers: Vec<String> = case["signed_headers"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_string())
            .collect();
        assert_eq!(
            signed_headers(&params),
            expected_headers,
            "case {i}: signed_headers"
        );

        let headers: HashMap<String, String> = input["headers"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(k, v)| (k.clone(), v.as_str().unwrap().to_string()))
            .collect();
        let body = input["body"].as_str().unwrap().as_bytes();
        let request = SignatureRequest {
            method: input["method"].as_str().unwrap(),
            original_fullpath: input["original_fullpath"].as_str().unwrap(),
            path: input["path"].as_str().unwrap(),
            headers: &headers,
            body,
        };

        assert_outcome(
            &format!("case {i}: build_with_query"),
            &case["build_with_query"],
            build_signed_string(&params, &request, true),
            None,
        );
        assert_outcome(
            &format!("case {i}: build_without_query"),
            &case["build_without_query"],
            build_signed_string(&params, &request, false),
            None,
        );

        assert_outcome(
            &format!("case {i}: verify_signature_strength"),
            &case["verify_signature_strength"],
            verify_signature_strength(&params, &request).map(|()| "<unit>".to_string()),
            None,
        );

        let given = request
            .headers
            .get("Digest")
            .and_then(|h| h.split(',').next())
            .and_then(|d| d.split_once('=').map(|(_, v)| v))
            .unwrap_or("");
        let fixed = format!(
            "Invalid Digest value. The provided Digest value is not a SHA-256 digest. Given digest: {given}"
        );
        assert_outcome(
            &format!("case {i}: verify_body_digest"),
            &case["verify_body_digest"],
            verify_body_digest(&params, &request).map(|()| "<unit>".to_string()),
            Some(&fixed),
        );

        let expires = expires_time(&params);
        match case["expires_time"].get("ok") {
            Some(v) => assert_eq!(expires, Some(v.as_i64().unwrap()), "case {i}: expires_time"),
            None => assert_eq!(expires, None, "case {i}: expires_time nil"),
        }

        if signature_algorithm(&params) == "hs2019"
            && params.get("created").is_some_and(|c| !c.trim().is_empty())
        {
            let never = |_: &str| -> Option<i64> { panic!("httpdate must not be called here") };
            let created = created_time(&params, &request, never).unwrap();
            let expected = case["created_time"]["ok"].as_i64();
            assert_eq!(created, expected, "case {i}: created_time (numeric)");
        }
    }
}
