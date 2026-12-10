use mastodon::vendor::linzer::{self, OutboundRequest};
use serde_json::Value;

fn document() -> Value {
    serde_json::from_str(include_str!("fixtures/linzer_sign.json")).expect("valid JSON")
}

#[test]
fn the_signature_base_and_headers_match_the_linzer_gem() {
    let document = document();
    let private_key = document["private_key_pem"].as_str().expect("private key");
    let public_key = document["public_key_pem"].as_str().expect("public key");
    let key_id = document["key_id"].as_str().expect("key id");
    let created = document["created"].as_i64().expect("created");
    let components: Vec<&str> = document["components"]
        .as_array()
        .expect("components")
        .iter()
        .map(|component| component.as_str().expect("component"))
        .collect();

    let cases = document["cases"].as_array().expect("cases");
    assert!(cases.len() >= 9, "corpus shrank: {}", cases.len());

    for case in cases {
        let verb = case["verb"].as_str().expect("verb");
        let url = case["url"].as_str().expect("url");
        let digest = case["content_digest"].as_str().expect("digest");

        let request = OutboundRequest::new(verb, url)
            .header("accept", "application/json")
            .header("content-type", "application/json")
            .header("content-digest", digest);

        let serialized: Vec<String> = components
            .iter()
            .map(|component| {
                linzer::FieldId::new(component)
                    .serialize()
                    .expect("serialize")
            })
            .collect();
        let mut parameters = mastodon::vendor::starry::Parameters::new();
        parameters.insert(
            "created".to_owned(),
            mastodon::vendor::starry::Value::Integer(created),
        );
        parameters.insert(
            "keyid".to_owned(),
            mastodon::vendor::starry::Value::String(key_id.to_owned()),
        );

        let base = linzer::signature_base(&request, &serialized, &parameters).expect("base");
        assert_eq!(
            base,
            case["base"].as_str().expect("base"),
            "signature base for {verb} {url}"
        );

        let headers = linzer::sign_ed25519(
            private_key,
            Some(key_id),
            &request,
            &components,
            created,
            linzer::DEFAULT_LABEL,
        )
        .expect("signs");

        assert_eq!(
            headers.signature_input,
            case["signature_input"].as_str().expect("signature input"),
            "signature-input for {verb} {url}"
        );
        assert_eq!(
            headers.signature,
            case["signature"].as_str().expect("signature"),
            "signature for {verb} {url}"
        );

        let signature = linzer::ed25519_sign(private_key, base.as_bytes()).expect("signs");
        assert!(
            linzer::ed25519_verify(public_key, &signature, base.as_bytes()),
            "the port verifies its own ed25519 signature for {verb} {url}"
        );
    }
}

#[test]
fn a_covered_component_the_request_does_not_carry_is_refused() {
    let request = OutboundRequest::new("post", "https://fasp.example/x");
    assert!(linzer::sign_ed25519(
        "-----BEGIN PRIVATE KEY-----\nMC4CAQAwBQYDK2VwBCIEIOXSddvNW4BwkjJ3zm17Io4EMkw1v/SRWnY+6Di5+4jv\n-----END PRIVATE KEY-----\n",
        Some("k"),
        &request,
        &["@method", "content-digest"],
        1,
        linzer::DEFAULT_LABEL,
    )
    .is_err());
}
