use crate::support::corpus::unhex;
use chrono::{DateTime, Utc};
use mastodon::vendor::message_verifier::{self, MessageVerifier, Metadata};
use mastodon::vendor::ruby_json::{self, Node};
use mastodon::vendor::signed_global_id;
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/message_verifier.json")).expect("fixture")
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn wrapped(node: Option<&Node>) -> String {
    let inner = node.cloned().unwrap_or(Node::Null);
    ruby_json::generate(&Node::Array(vec![inner])).expect("generate")
}

fn verifier(fixture: &Value) -> MessageVerifier {
    let secret = String::from_utf8(unhex(
        fixture["keys"][0]["secret"].as_str().expect("secret"),
    ))
    .expect("utf8 secret");
    MessageVerifier::for_rails(&secret, "async_refreshes")
}

fn now() -> DateTime<Utc> {
    DateTime::parse_from_rfc3339("2026-01-01T00:00:00Z")
        .expect("timestamp")
        .with_timezone(&Utc)
}

#[test]
fn rails_signed_cookie_uses_the_current_sha256_key_derivation() {
    let secret = "0123456789abcdef".repeat(8);
    assert_eq!(
        hex(&message_verifier::generate_key_sha256(
            &secret,
            "signed cookie"
        )),
        "6066f5db2ba317ff4e9bbab1bfe56396094674ec24639d3607252e684f5cab03dc024564387dea863a0d7990a3f95e6474fb4207ffb281b23d5771886b774a71"
    );
    let message = "eyJfcmFpbHMiOnsiZGF0YSI6InNlc3Npb24tMTIzIiwiZXhwIjoiMjAyNy0wMS0wMVQwMDowMDowMC4wMDBaIiwicHVyIjoiY29va2llLl9zZXNzaW9uX2lkIn19--23b6d1488e46aafed584c2022006aac2b6a23cd7";
    let verifier = MessageVerifier::for_rails_sha256(&secret, "signed cookie");
    assert_eq!(
        verifier
            .verified_with(
                message,
                Some("cookie._session_id"),
                DateTime::parse_from_rfc3339("2026-08-03T00:00:00Z")
                    .unwrap()
                    .with_timezone(&Utc)
            )
            .unwrap(),
        Some(Node::Str("session-123".to_owned()))
    );
}

#[test]
fn the_derived_keys_match_rails_key_generator() {
    let fixture = fixture();
    let rows = fixture["keys"].as_array().expect("keys");
    assert_eq!(
        fixture["iterations"].as_u64(),
        Some(message_verifier::KEY_ITERATIONS as u64)
    );
    assert_eq!(
        fixture["key_size"].as_u64(),
        Some(message_verifier::KEY_SIZE as u64)
    );
    assert!(rows.len() >= 20, "corpus shrank to {}", rows.len());

    for row in rows {
        let secret =
            String::from_utf8(unhex(row["secret"].as_str().expect("secret"))).expect("utf8 secret");
        let salt =
            String::from_utf8(unhex(row["salt"].as_str().expect("salt"))).expect("utf8 salt");
        assert_eq!(
            hex(&message_verifier::generate_key(&secret, &salt)),
            row["key"].as_str().expect("key"),
            "generate_key({secret:?}, {salt:?})"
        );
    }
}

#[test]
fn generated_messages_are_byte_for_byte_the_rails_ones() {
    let fixture = fixture();
    let verifier = verifier(&fixture);
    let rows = fixture["generated"].as_array().expect("generated");
    assert!(rows.len() >= 19, "corpus shrank to {}", rows.len());

    for row in rows {
        let wrapper = ruby_json::parse(row["value"].as_str().expect("value")).expect("parse");
        let Node::Array(items) = wrapper else {
            panic!("the fixture wraps every value in a one-element array");
        };
        let value = items.into_iter().next().expect("one item");

        assert_eq!(
            verifier.generate(&value),
            row["message"].as_str().expect("message"),
            "generate({value:?})"
        );
        assert_eq!(
            verifier.is_valid_message(row["message"].as_str().expect("message")),
            row["valid"].as_bool().expect("valid")
        );
        let verified = verifier
            .verified(row["message"].as_str().expect("message"))
            .expect("no serialization error");
        assert_eq!(
            wrapped(verified.as_ref()),
            row["verified"].as_str().expect("verified"),
            "verified({:?})",
            row["message"]
        );
    }
}

#[test]
fn tampered_and_legacy_messages_get_the_rails_outcome() {
    let fixture = fixture();
    let verifier = verifier(&fixture);
    let rows = fixture["messages"].as_array().expect("messages");
    assert!(rows.len() >= 16, "corpus shrank to {}", rows.len());

    let mut valid = 0;
    let mut refused = 0;
    let mut raised = 0;

    for row in rows {
        let message = row["message"].as_str().expect("message");
        let expected_valid = row["valid"].as_bool().expect("valid");
        assert_eq!(
            verifier.is_valid_message(message),
            expected_valid,
            "valid_message?({message:?})"
        );

        let expected_verified = row["verified"].as_str().expect("verified");
        match verifier.verified(message) {
            Ok(node) => {
                assert!(
                    !expected_verified.starts_with('!'),
                    "{message:?} should have raised {expected_verified}"
                );
                assert_eq!(wrapped(node.as_ref()), expected_verified, "{message:?}");
            }
            Err(error) => {
                assert!(
                    expected_verified.starts_with('!'),
                    "{message:?} raised {error} where Rails returned {expected_verified}"
                );
                raised += 1;
            }
        }

        match row["raises"].as_str() {
            None => {
                assert!(verifier.verify(message).is_ok(), "verify({message:?})");
                valid += 1;
            }
            Some("ActiveSupport::MessageVerifier::InvalidSignature") => {
                assert_eq!(
                    verifier.verify(message),
                    Err(message_verifier::Error::InvalidSignature),
                    "verify({message:?})"
                );
                refused += 1;
            }
            Some(other) => {
                let error = verifier.verify(message).expect_err("must raise");
                assert!(
                    matches!(error, message_verifier::Error::Serialization(_)),
                    "verify({message:?}) gave {error} where Rails raised {other}"
                );
            }
        }
    }

    assert!(valid >= 3, "only {valid} rows verified");
    assert!(refused >= 10, "only {refused} rows were refused");
    assert!(
        raised >= 1,
        "no row exercised the re-raised serialization error"
    );
}

#[test]
fn the_metadata_envelope_matches_rails_on_both_sides() {
    let fixture = fixture();
    let verifier = verifier(&fixture);
    let rows = fixture["metadata"].as_array().expect("metadata");
    assert!(rows.len() >= 5, "corpus shrank to {}", rows.len());

    let mut expired = 0;

    for row in rows {
        let purpose = row["purpose"].as_str();
        let expires_at = row["expires_at"].as_str().map(|value| {
            DateTime::parse_from_rfc3339(value)
                .expect("timestamp")
                .with_timezone(&Utc)
        });
        let metadata = Metadata {
            purpose: purpose.map(str::to_owned),
            expires_at,
            expires_in: None,
        };

        let message =
            verifier.generate_with(&Node::Str("metadata payload".to_owned()), &metadata, now());
        assert_eq!(
            message,
            row["message"].as_str().expect("message"),
            "generate_with({metadata:?})"
        );

        for (key, expected_purpose) in [
            ("verified_without_purpose", None),
            ("verified_with_purpose", purpose),
            ("verified_with_other_purpose", Some("other")),
        ] {
            let verified = verifier
                .verified_with(&message, expected_purpose, now())
                .expect("no serialization error");
            assert_eq!(
                wrapped(verified.as_ref()),
                row[key].as_str().expect(key),
                "{key} for {metadata:?}"
            );
        }

        if expires_at.is_some_and(|at| at < now()) {
            expired += 1;
        }
    }

    assert!(expired >= 2, "only {expired} rows were already expired");
}

#[test]
fn signed_global_ids_match_rails_and_enforce_metadata() {
    let fixture = fixture();
    let row = &fixture["signed_global_id"];
    let generated_at = DateTime::parse_from_rfc3339(row["generated_at"].as_str().unwrap())
        .unwrap()
        .with_timezone(&Utc);
    let expires_at = DateTime::parse_from_rfc3339(row["expires_at"].as_str().unwrap())
        .unwrap()
        .with_timezone(&Utc);
    let message = signed_global_id::generate_at(
        row["secret_key_base"].as_str().unwrap(),
        row["model"].as_str().unwrap(),
        row["id"].as_i64().unwrap(),
        row["purpose"].as_str().unwrap(),
        expires_at,
        generated_at,
    );
    assert_eq!(message, row["message"]);
    assert_eq!(
        signed_global_id::locate(
            row["secret_key_base"].as_str().unwrap(),
            &message,
            row["purpose"].as_str().unwrap(),
            generated_at,
        )
        .unwrap(),
        Some(signed_global_id::GlobalId {
            app: "mastodon".to_owned(),
            model: row["model"].as_str().unwrap().to_owned(),
            id: row["id"].as_i64().unwrap(),
        })
    );
    assert_eq!(
        signed_global_id::locate(
            row["secret_key_base"].as_str().unwrap(),
            &message,
            "other",
            generated_at,
        )
        .unwrap(),
        None
    );
    assert_eq!(
        signed_global_id::locate(
            row["secret_key_base"].as_str().unwrap(),
            &message,
            row["purpose"].as_str().unwrap(),
            expires_at,
        )
        .unwrap(),
        None
    );
}
