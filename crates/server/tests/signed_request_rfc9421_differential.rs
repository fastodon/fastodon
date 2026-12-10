use std::collections::HashMap;

use mastodon::app::lib::signed_request::{
    self, HttpMessageSignature, SignatureError, SignatureRequest, SignedRequest,
};
use mastodon::vendor::linzer::{ComponentName, RackRequest};
use mastodon::vendor::starry::Value;
use serde_json::Value as Json;

fn fixture() -> Json {
    let raw = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/signed_request_rfc9421.json"
    ))
    .expect("fixture missing — run the gen_signed_request_rfc9421_fixture.rb generator");
    serde_json::from_str(&raw).expect("fixture is not valid JSON")
}

fn rack_request(case: &Json) -> RackRequest {
    let mut env = HashMap::new();
    for (key, value) in case["env"].as_object().expect("env object") {
        env.insert(key.clone(), value.as_str().expect("env value").to_string());
    }
    let mut params = indexmap::IndexMap::new();
    for (name, value) in case["params"].as_object().expect("params object") {
        params.insert(
            name.clone(),
            match value.as_str() {
                Some(text) => mastodon::vendor::linzer::ParamValue::Flat(text.to_string()),
                None => mastodon::vendor::linzer::ParamValue::Nested,
            },
        );
    }
    RackRequest { env, params }
}

fn encode_value(value: Option<&Value>) -> Json {
    match value {
        None => Json::Null,
        Some(Value::Integer(n)) => serde_json::json!({ "i": n.to_string() }),
        Some(Value::Decimal(f)) => {
            let mut s = format!("{f}");
            if !s.contains('.') {
                s.push_str(".0");
            }
            serde_json::json!({ "f": s })
        }
        Some(Value::Token(t)) => serde_json::json!({ "t": t }),
        Some(Value::String(s)) => serde_json::json!({ "s": s }),
        Some(Value::ByteSequence(b)) => {
            serde_json::json!({ "b": mastodon::vendor::base64::strict_encode64(b) })
        }
        Some(Value::Boolean(b)) => serde_json::json!({ "q": b }),
    }
}

fn encode_component(component: &ComponentName) -> Json {
    match component {
        ComponentName::Value(value) => encode_value(Some(value)),
        ComponentName::Serialized(text) => serde_json::json!({ "s": text }),
    }
}

fn encode_result<T: Into<Json>>(result: Result<T, SignatureError>) -> Json {
    match result {
        Ok(value) => serde_json::json!({ "ok": value.into() }),
        Err(SignatureError::Verification(m)) => serde_json::json!({ "error": m }),
        Err(SignatureError::MalformedHeader(m)) => serde_json::json!({ "malformed": m }),
    }
}

fn is_crash(row: &Json) -> bool {
    row.get("crash").is_some()
}

struct Report {
    divergences: Vec<String>,
    fixed_crashes: usize,
}

impl Report {
    fn compare(&mut self, case: &str, field: &str, expected: &Json, actual: Json) {
        if expected.is_null() {
            return;
        }
        if is_crash(expected) {
            self.fixed_crashes += 1;
            return;
        }
        if &actual != expected {
            self.divergences.push(format!(
                "{case}.{field}:\n  ruby: {expected}\n  rust: {actual}"
            ));
        }
    }
}

#[test]
fn matches_the_real_signed_request_over_the_rfc9421_corpus() {
    let fixture = fixture();
    let now = fixture["now"].as_i64().expect("now");
    let public_keys = &fixture["public_keys"];
    let cases = fixture["cases"].as_array().expect("cases");
    assert!(cases.len() >= 50, "corpus shrank: {} cases", cases.len());

    let mut report = Report {
        divergences: Vec::new(),
        fixed_crashes: 0,
    };
    let mut verified_true = 0;

    for case in cases {
        let name = case["name"].as_str().expect("name");
        let rack = rack_request(case);
        let body = case["body"].as_str().expect("body").as_bytes();
        let headers = signed_request::action_dispatch_headers(&rack.env);
        let draft_view = SignatureRequest {
            method: rack
                .env
                .get("REQUEST_METHOD")
                .map(String::as_str)
                .unwrap_or(""),
            original_fullpath: "",
            path: "",
            headers: &headers,
            body,
        };

        let built = SignedRequest::new(&draft_view, &rack);
        let new_row = &case["new"];
        match (&built, is_crash(new_row)) {
            (Ok(_), true) => report.divergences.push(format!(
                "{name}.new: ruby CRASHES ({}), port constructed a signature",
                new_row["crash"]
            )),
            (Err(_), true) => report.fixed_crashes += 1,
            (Err(e), false) => report.divergences.push(format!(
                "{name}.new: ruby built a signature, port failed: {e:?}"
            )),
            (Ok(_), false) => {}
        }
        let Ok(signed) = built else { continue };

        let scheme = match &signed {
            SignedRequest::Draft(_) => "HttpSignature",
            SignedRequest::HttpMessage(_) => "HttpMessageSignature",
        };
        assert_eq!(
            Some(scheme),
            case["scheme"].as_str(),
            "{name}: dispatched to the wrong scheme"
        );

        // The keypair's type picks the verification key (`Keypair#linzer_public_key`).
        let key_type = case["key_type"].as_str().expect("key_type");
        let public_key_pem = public_keys[key_type].as_str().expect("public key");
        let key_type = match key_type {
            "rsa" => mastodon::models::keypair::TYPE_RSA,
            "ed25519" => mastodon::models::keypair::TYPE_ED25519,
            "ml-dsa-44" => mastodon::models::keypair::TYPE_ML_DSA_44,
            other => panic!("{name}: unknown key type {other}"),
        };
        let verified = signed.verified(&draft_view, &rack, public_key_pem, key_type, now);
        if verified == Ok(true) {
            verified_true += 1;
        }
        if is_crash(&case["verified"]) {
            assert_ne!(
                verified,
                Ok(true),
                "{name}: ruby crashes here ({}), the port must not accept the signature",
                case["verified"]["crash"]
            );
        }
        report.compare(name, "verified", &case["verified"], encode_result(verified));

        let SignedRequest::HttpMessage(signature) = &signed else {
            continue;
        };

        compare_http_message_signature(&mut report, name, case, signature, &rack, body);
    }

    assert!(
        report.divergences.is_empty(),
        "{} divergence(s):\n{}",
        report.divergences.len(),
        report.divergences.join("\n")
    );
    assert!(
        verified_true >= 8,
        "only {verified_true} rows verified — the corpus lost its positive cases"
    );
    assert!(
        report.fixed_crashes >= 10,
        "only {} upstream crashes were exercised",
        report.fixed_crashes
    );
}

fn compare_http_message_signature(
    report: &mut Report,
    name: &str,
    case: &Json,
    signature: &HttpMessageSignature,
    rack: &RackRequest,
    body: &[u8],
) {
    report.compare(
        name,
        "key_id",
        &case["key_id"],
        serde_json::json!({ "ok": encode_value(signature.key_id()) }),
    );

    let missing: Json = match signature.missing_signature_parameters() {
        Some(params) => serde_json::json!(params.to_vec()),
        None => Json::Null,
    };
    report.compare(
        name,
        "missing_signature_parameters",
        &case["missing_signature_parameters"],
        serde_json::json!({ "ok": missing }),
    );

    report.compare(
        name,
        "algorithm_supported",
        &case["algorithm_supported"],
        serde_json::json!({ "ok": signature.algorithm_supported() }),
    );

    report.compare(
        name,
        "created_time",
        &case["created_time"],
        encode_result(signature.created_time()),
    );

    let expires: Json = match signature.expires_time() {
        Ok(Some(value)) => serde_json::json!({ "ok": value }),
        Ok(None) => serde_json::json!({ "ok": Json::Null }),
        Err(SignatureError::Verification(m)) => serde_json::json!({ "error": m }),
        Err(SignatureError::MalformedHeader(m)) => serde_json::json!({ "malformed": m }),
    };
    report.compare(name, "expires_time", &case["expires_time"], expires);

    let strength = match signature.verify_signature_strength(rack) {
        Ok(()) => serde_json::json!({ "ok": Json::Null }),
        Err(SignatureError::Verification(m)) => serde_json::json!({ "error": m }),
        Err(SignatureError::MalformedHeader(m)) => serde_json::json!({ "malformed": m }),
    };
    report.compare(
        name,
        "verify_signature_strength",
        &case["verify_signature_strength"],
        strength,
    );

    let digest = match signature.verify_body_digest(rack, body) {
        Ok(()) => serde_json::json!({ "ok": Json::Null }),
        Err(SignatureError::Verification(m)) => serde_json::json!({ "error": m }),
        Err(SignatureError::MalformedHeader(m)) => serde_json::json!({ "malformed": m }),
    };
    report.compare(
        name,
        "verify_body_digest",
        &case["verify_body_digest"],
        digest,
    );

    let signed_headers: Vec<Json> = signature
        .signed_headers()
        .iter()
        .map(encode_component)
        .collect();
    report.compare(
        name,
        "signed_headers",
        &case["signed_headers"],
        serde_json::json!({ "ok": signed_headers }),
    );

    let components: Vec<Json> = signature
        .components()
        .iter()
        .map(encode_component)
        .collect();
    if !case["components"].is_null() {
        assert_eq!(
            Json::Array(components),
            case["components"],
            "{name}: components diverged"
        );
    }

    report.compare(
        name,
        "signature_base",
        &case["signature_base"],
        encode_result(signature.signature_base(rack)),
    );
}

#[test]
fn token_components_are_kept_as_signed_headers() {
    let fixture = fixture();
    let case = fixture["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "token_component")
        .expect("token_component row");
    assert_eq!(
        case["signed_headers"]["ok"],
        serde_json::json!([{ "t": "foo" }]),
        "the oracle no longer produces a Symbol component"
    );
}
