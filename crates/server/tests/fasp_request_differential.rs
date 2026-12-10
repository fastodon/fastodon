use mastodon::app::lib::fasp_request::{self as fasp_request, Error};
use serde_json::Value;

fn document() -> Value {
    serde_json::from_str(include_str!("fixtures/fasp_request.json")).expect("valid JSON")
}

#[test]
fn the_signed_request_matches_fasp_request() {
    let document = document();
    let private_key = document["private_key_pem"].as_str().expect("private key");
    let remote_identifier = document["remote_identifier"]
        .as_str()
        .expect("remote identifier");
    let created = document["created"].as_i64().expect("created");

    assert_eq!(
        fasp_request::COVERED_COMPONENTS.to_vec(),
        document["covered_components"]
            .as_array()
            .expect("components")
            .iter()
            .map(|component| component.as_str().expect("component"))
            .collect::<Vec<_>>()
    );

    for row in document["urls"].as_array().expect("urls") {
        assert_eq!(
            fasp_request::url(
                row["base_url"].as_str().expect("base"),
                row["path"].as_str().expect("path")
            ),
            row["url"].as_str().expect("url"),
            "url for {:?} + {:?}",
            row["base_url"],
            row["path"]
        );
    }

    for row in document["digests"].as_array().expect("digests") {
        assert_eq!(
            fasp_request::content_digest(row["body"].as_str().expect("body").as_bytes()),
            row["digest"].as_str().expect("digest"),
            "digest for a {} byte body",
            row["body"].as_str().expect("body").len()
        );
    }

    let requests = document["requests"].as_array().expect("requests");
    assert!(requests.len() >= 4, "corpus shrank: {}", requests.len());

    for row in requests {
        let verb = row["verb"].as_str().expect("verb");
        let url = row["url"].as_str().expect("url");
        let body = row["body"].as_str().expect("body");

        let headers = fasp_request::signed_headers(
            private_key,
            remote_identifier,
            verb,
            url,
            body.as_bytes(),
            created,
        )
        .expect("signs");

        let expected_headers = row["headers"].as_object().expect("headers");
        for (name, value) in expected_headers {
            assert_eq!(
                headers
                    .iter()
                    .find(|(key, _)| key == name)
                    .map(|(_, value)| value.as_str()),
                value.as_str(),
                "{name} for {verb} {url}"
            );
        }

        let get = |name: &str| {
            headers
                .iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.as_str())
                .unwrap_or_default()
        };
        assert_eq!(
            get("signature-input"),
            row["signature_input"].as_str().expect("signature input"),
            "signature-input for {verb} {url}"
        );
        assert_eq!(
            get("signature"),
            row["signature"].as_str().expect("signature"),
            "signature for {verb} {url}"
        );
    }
}

#[test]
fn the_response_gate_rejects_in_the_order_fasp_request_does() {
    let document = document();
    let public_key = document["public_key_pem"].as_str().expect("public key");
    let body = b"{}";
    let digest = fasp_request::content_digest(body);

    assert_eq!(
        fasp_request::validate(public_key, 500, &[], body, 0),
        Err(Error::UnexpectedResponse(500))
    );
    assert_eq!(
        fasp_request::validate(public_key, 400, &[], body, 0),
        Err(Error::UnexpectedResponse(400))
    );
    assert_eq!(
        fasp_request::validate(public_key, 200, &[], body, 0),
        Err(Error::SignatureVerification(
            "content-digest missing".into()
        ))
    );
    assert_eq!(
        fasp_request::validate(
            public_key,
            200,
            &[("content-digest".into(), "   ".into())],
            body,
            0
        ),
        Err(Error::SignatureVerification(
            "content-digest missing".into()
        ))
    );
    assert_eq!(
        fasp_request::validate(
            public_key,
            200,
            &[("Content-Digest".into(), "sha-256=:zzz:".into())],
            body,
            0
        ),
        Err(Error::SignatureVerification(
            "content-digest does not match".into()
        ))
    );
    assert_eq!(
        fasp_request::validate(
            public_key,
            200,
            &[("Content-Digest".into(), digest.clone())],
            body,
            0
        ),
        Err(Error::SignatureVerification(
            "signature-input is missing".into()
        ))
    );
    assert!(matches!(
        fasp_request::validate(
            public_key,
            200,
            &[
                ("content-digest".into(), digest),
                (
                    "signature-input".into(),
                    "sig1=(\"@status\");created=1".into()
                ),
                ("signature".into(), "sig1=:AAAA:".into()),
            ],
            body,
            1
        ),
        Err(Error::SignatureVerification(_))
    ));
}
