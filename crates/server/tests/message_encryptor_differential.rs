use chrono::{TimeZone, Utc};
use mastodon::vendor::message_encryptor::{MessageEncryptor, RotatingEncryptor};
use mastodon::vendor::message_verifier::Metadata;
use serde_json::Value;

fn oracle() -> Value {
    serde_json::from_str(include_str!("fixtures/message_encryptor.json")).expect("fixture parses")
}

#[test]
fn the_encrypted_cookie_jar_matches_active_support() {
    let cases = oracle();
    let secret = cases["secret_key_base"].as_str().unwrap();
    let salt = cases["salt"].as_str().unwrap();
    let jar = RotatingEncryptor::for_rails_cookies(secret, salt);
    let now = Utc.with_ymd_and_hms(2026, 8, 5, 12, 0, 0).unwrap();

    for name in ["plain", "with_purpose", "session", "rotated", "not_expired"] {
        let case = &cases[name];
        let purpose = case["purpose"].as_str();
        assert_eq!(
            jar.decrypt_and_verify(case["message"].as_str().unwrap(), purpose, now)
                .unwrap()
                .as_deref(),
            case["value"].as_str(),
            "{name}"
        );
    }

    let expired = &cases["expired"];
    assert_eq!(
        jar.decrypt_and_verify(
            expired["message"].as_str().unwrap(),
            expired["purpose"].as_str(),
            now
        )
        .unwrap(),
        None
    );

    let with_purpose = &cases["with_purpose"];
    assert_eq!(
        jar.decrypt_and_verify(with_purpose["message"].as_str().unwrap(), None, now)
            .unwrap(),
        None
    );
    assert_eq!(
        jar.decrypt_and_verify(
            with_purpose["message"].as_str().unwrap(),
            Some("cookie.other"),
            now
        )
        .unwrap(),
        None
    );

    let tampered = with_purpose["message"]
        .as_str()
        .unwrap()
        .replacen('y', "z", 1);
    assert!(jar.decrypt_and_verify(&tampered, None, now).is_err());

    let encryptor = MessageEncryptor::for_rails(secret, salt);
    let metadata = Metadata {
        purpose: Some("cookie._mastodon_session".to_owned()),
        ..Metadata::default()
    };
    let round_trip = encryptor.encrypt_and_sign("round trip", &metadata, now);
    assert_eq!(
        jar.decrypt_and_verify(&round_trip, Some("cookie._mastodon_session"), now)
            .unwrap()
            .as_deref(),
        Some("round trip")
    );
    assert_eq!(round_trip.split("--").count(), 3);
}
