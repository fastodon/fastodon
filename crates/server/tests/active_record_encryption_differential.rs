use mastodon::vendor::active_record_encryption as are;
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/active_record_encryption.json"))
        .expect("fixture parses")
}

fn config(fixture: &Value) -> are::Config {
    are::Config {
        primary_key: fixture["config"]["primary_key"]
            .as_str()
            .unwrap()
            .to_owned(),
        deterministic_key: fixture["config"]["deterministic_key"]
            .as_str()
            .unwrap()
            .to_owned(),
        key_derivation_salt: fixture["config"]["key_derivation_salt"]
            .as_str()
            .unwrap()
            .to_owned(),
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[test]
fn the_cipher_geometry_matches() {
    let fixture = fixture();
    assert_eq!(fixture["cipher"]["type"], "aes-256-gcm");
    assert_eq!(
        fixture["cipher"]["key_length"].as_u64().unwrap() as usize,
        are::KEY_LENGTH
    );
    assert_eq!(
        fixture["cipher"]["iv_length"].as_u64().unwrap() as usize,
        are::IV_LENGTH
    );
    assert_eq!(
        fixture["config"]["store_key_references"],
        Value::Bool(false)
    );
    assert_eq!(
        fixture["config"]["hash_digest_class"],
        "OpenSSL::Digest::SHA256"
    );
}

#[test]
fn the_key_derivation_matches() {
    let fixture = fixture();
    let config = config(&fixture);

    assert_eq!(
        hex(&config.encryption_key()),
        fixture["derived_encryption_key_hex"].as_str().unwrap()
    );
    assert_eq!(
        hex(&config.deterministic_key()),
        fixture["derived_deterministic_key_hex"].as_str().unwrap()
    );
    assert_ne!(
        config.encryption_key(),
        config.deterministic_key(),
        "the two keys must not be interchangeable"
    );

    let iterations = fixture["key_derivation_iterations"].as_object().unwrap();
    assert_eq!(
        iterations[&are::KEY_DERIVATION_ITERATIONS.to_string()],
        Value::Bool(true)
    );
    for (count, matches) in iterations {
        if count != &are::KEY_DERIVATION_ITERATIONS.to_string() {
            assert_eq!(
                matches,
                &Value::Bool(false),
                "{count} iterations must NOT reproduce the key"
            );
        }
    }
}

#[test]
fn every_ruby_written_message_decrypts() {
    let fixture = fixture();
    let key = config(&fixture).encryption_key();

    let messages = fixture["messages"].as_array().unwrap();
    assert!(!messages.is_empty());

    for row in messages {
        let plaintext = row["plaintext"].as_str().unwrap();
        let message = row["message"].as_str().unwrap();

        assert_eq!(
            are::decrypt(message, &key).as_deref(),
            Ok(plaintext),
            "decrypting the message for {plaintext:?}"
        );
    }
}

#[test]
fn every_message_is_a_plain_json_envelope() {
    let fixture = fixture();
    for row in fixture["messages"].as_array().unwrap() {
        let message = row["message"].as_str().unwrap();
        let parsed: Value = serde_json::from_str(message)
            .unwrap_or_else(|_| panic!("{message} should be plain JSON"));
        assert!(parsed["p"].is_string());
        assert!(parsed["h"]["iv"].is_string());
        assert!(parsed["h"]["at"].is_string());
        assert!(
            parsed["h"]["k"].is_null(),
            "store_key_references is false, so there is no key reference header"
        );
    }
}

#[test]
fn the_port_round_trips_and_is_non_deterministic() {
    let fixture = fixture();
    let key = config(&fixture).encryption_key();

    for row in fixture["messages"].as_array().unwrap() {
        let plaintext = row["plaintext"].as_str().unwrap();
        let ours = are::encrypt(plaintext, &key).unwrap();
        assert_eq!(are::decrypt(&ours, &key).as_deref(), Ok(plaintext));
        assert_ne!(
            ours,
            row["message"].as_str().unwrap(),
            "a fresh IV means the documents differ"
        );
    }
}

#[test]
fn a_wrong_key_is_refused() {
    let fixture = fixture();
    let wrong = are::Config {
        primary_key: "some_other_primary_key".into(),
        deterministic_key: fixture["config"]["deterministic_key"]
            .as_str()
            .unwrap()
            .to_owned(),
        key_derivation_salt: fixture["config"]["key_derivation_salt"]
            .as_str()
            .unwrap()
            .to_owned(),
    }
    .encryption_key();

    for row in fixture["messages"].as_array().unwrap() {
        let message = row["message"].as_str().unwrap();
        assert_eq!(
            are::decrypt(message, &wrong),
            Err(are::Error::AuthenticationFailed),
            "the GCM tag must be verified"
        );
    }
}
