use std::cell::RefCell;

use serde_json::Value;

use mastodon::app::lib::activitypub::linked_data_signature::{
    creator_uris, KeyMaterial, KeyResolver, LinkedDataSignature, SignError, SigningCreator,
    VerifyActor,
};
use mastodon::models::keypair::{TYPE_ED25519, TYPE_RSA};
use mastodon::vendor::json_ld::context::NoRemoteContexts;

const NOW: f64 = 1_700_000_000.0;

fn fixture() -> Value {
    let path = format!(
        "{}/tests/fixtures/linked_data_signature.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let text = std::fs::read_to_string(&path).unwrap_or_else(|_| panic!("missing fixture {path}"));
    serde_json::from_str(&text).unwrap_or_else(|error| panic!("{path}: {error}"))
}

struct Seeded {
    stored_key_uri: String,
    stored: Option<KeyMaterial>,
    accounts: Vec<(String, i64, String)>,
    fetched: RefCell<Vec<String>>,
}

impl KeyResolver for Seeded {
    fn find_by_keyid(&self, uris: &[&str]) -> Option<KeyMaterial> {
        if let Some(stored) = self.stored.as_ref() {
            if uris.contains(&self.stored_key_uri.as_str()) {
                return Some(stored.clone());
            }
        }
        let uri = uris.first()?;
        let without_fragment = uri.split('#').next().unwrap_or_default();
        let (_, id, public_key) = self
            .accounts
            .iter()
            .find(|(account_uri, _, _)| account_uri == without_fragment)?;
        if public_key.chars().all(char::is_whitespace) {
            return None;
        }
        Some(KeyMaterial {
            actor_id: *id,
            public_key: public_key.clone(),
            private_key: None,
            revoked: false,
            expires_at: None,
            key_type: TYPE_RSA,
        })
    }

    fn fetch_remote_key(&self, uris: &[&str]) -> Option<KeyMaterial> {
        self.fetched
            .borrow_mut()
            .push(uris.first().copied().unwrap_or_default().to_owned());
        None
    }
}

fn seeded(fixture: &Value, stored: Option<KeyMaterial>) -> Seeded {
    let accounts = fixture["accounts"]
        .as_object()
        .expect("accounts")
        .iter()
        .filter_map(|(name, account)| {
            Some((
                name.clone(),
                account["id"].as_i64()?,
                account["public_key"].as_str()?.to_owned(),
            ))
        })
        .filter_map(|(name, id, public_key)| {
            let uri = fixture["accounts"][&name]["uri"].as_str()?.to_owned();
            Some((uri, id, public_key))
        })
        .collect();
    Seeded {
        stored_key_uri: fixture["stored_key_uri"].as_str().expect("uri").to_owned(),
        stored,
        accounts,
        fetched: RefCell::new(Vec::new()),
    }
}

fn stored_key(
    fixture: &Value,
    public_key: &str,
    revoked: bool,
    expires_at: Option<f64>,
) -> KeyMaterial {
    KeyMaterial {
        actor_id: fixture["accounts"]["remote"]["id"].as_i64().expect("id"),
        public_key: public_key.to_owned(),
        private_key: None,
        revoked,
        expires_at,
        key_type: TYPE_RSA,
    }
}

fn observed(outcome: &VerifyActor) -> Value {
    match outcome {
        VerifyActor::Nil => serde_json::json!({ "nil": true }),
        VerifyActor::False => serde_json::json!({ "false": true }),
        VerifyActor::Actor(id) => serde_json::json!({ "actor_id": id }),
    }
}

fn expected(row: &Value) -> Value {
    row["value"].clone()
}

fn fetched(row: &Value) -> Vec<String> {
    row["fetched"]
        .as_array()
        .map(|uris| {
            uris.iter()
                .map(|uri| uri.as_str().unwrap_or_default().to_owned())
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn the_key_state_matrix_agrees() {
    let fixture = fixture();
    assert_eq!(
        fixture["now"].as_f64(),
        Some(NOW),
        "the fixture was signed at another time"
    );
    let public_key = fixture["public_key_pem"].as_str().expect("pem");
    let other_key = fixture["other_public_key_pem"].as_str().expect("pem");
    let signed = &fixture["signed"];

    let mut read = 0;
    for row in fixture["key_states"].as_array().expect("key_states") {
        let name = row["name"].as_str().expect("name");
        let (stored, document) = match name {
            "no_keypair_row_legacy_account" => (None, signed.clone()),
            "stored_usable" => (
                Some(stored_key(&fixture, public_key, false, None)),
                signed.clone(),
            ),
            "stored_revoked" => (
                Some(stored_key(&fixture, public_key, true, None)),
                signed.clone(),
            ),
            "stored_expired" => (
                Some(stored_key(
                    &fixture,
                    public_key,
                    false,
                    Some(NOW - 86_400.0),
                )),
                signed.clone(),
            ),
            "stored_unexpired" => (
                Some(stored_key(
                    &fixture,
                    public_key,
                    false,
                    Some(NOW + 86_400.0),
                )),
                signed.clone(),
            ),
            "stored_blank_public_key" => {
                (Some(stored_key(&fixture, "", false, None)), signed.clone())
            }
            "stored_wrong_public_key" => (
                Some(stored_key(&fixture, other_key, false, None)),
                signed.clone(),
            ),
            "stored_not_rsa" => (
                Some(KeyMaterial {
                    key_type: TYPE_ED25519,
                    ..stored_key(&fixture, public_key, false, None)
                }),
                signed.clone(),
            ),
            "account_without_public_key" => (
                Some(stored_key(&fixture, public_key, false, None)),
                fixture["nokey_signed"].clone(),
            ),
            other => panic!("unmapped key state {other}"),
        };

        let resolver = seeded(&fixture, stored);
        let outcome = LinkedDataSignature::new(document)
            .verify_actor(&resolver, &NoRemoteContexts, NOW)
            .unwrap_or_else(|error| panic!("{name}: {error:?}"));

        assert_eq!(observed(&outcome), expected(row), "key state {name}");

        let recorded = resolver.fetched.borrow().clone();
        assert_eq!(recorded, fetched(row), "key state {name} fetch calls");
        read += 1;
    }
    assert_eq!(read, fixture["key_states"].as_array().unwrap().len());
}

#[test]
fn the_document_matrix_agrees_and_the_upstream_crashes_fail_closed() {
    let fixture = fixture();
    let public_key = fixture["public_key_pem"].as_str().expect("pem");

    let mut crashes = 0;
    for row in fixture["documents"].as_array().expect("documents") {
        let name = row["name"].as_str().expect("name");
        let resolver = seeded(
            &fixture,
            Some(stored_key(&fixture, public_key, false, None)),
        );
        let signature = LinkedDataSignature::new(row["json"].clone());
        let outcome = signature.verify_actor(&resolver, &NoRemoteContexts, NOW);

        if let Some(raised) = row["raise"].as_str() {
            // Both are rescued by `actor_from_verified_ld_signature`.
            if raised.starts_with("JSON::LD::JsonLdError") || raised == "RDF::WriterError" {
                assert!(
                    outcome.is_err(),
                    "{name}: upstream raised {raised}, the port must too"
                );
                continue;
            }
            crashes += 1;
            assert_eq!(
                observed(&outcome.unwrap_or_else(|error| panic!("{name}: {error:?}"))),
                serde_json::json!({ "nil": true }),
                "{name}: upstream {raised} must become a refusal"
            );
            continue;
        }

        let outcome = outcome.unwrap_or_else(|error| panic!("{name}: {error:?}"));
        assert_eq!(observed(&outcome), expected(row), "document {name}");

        let recorded = resolver.fetched.borrow().clone();
        assert_eq!(recorded, fetched(row), "document {name} fetch calls");
    }
    assert!(crashes >= 6, "the crash corpus lost rows: {crashes}");
}

#[test]
fn the_document_hashes_agree() {
    let fixture = fixture();
    let mut read = 0;
    for row in fixture["hashes"].as_array().expect("hashes") {
        let hashed = mastodon::app::lib::activitypub::linked_data_signature::hash(
            &row["json"],
            &NoRemoteContexts,
        );
        match row["value"].as_str() {
            Some(expected) => assert_eq!(hashed.as_deref().ok(), Some(expected), "{}", row["json"]),
            None => assert!(hashed.is_err(), "{} must fail", row["json"]),
        }
        read += 1;
    }
    assert!(read >= 7, "the hash corpus lost rows: {read}");
}

#[test]
fn signing_reproduces_the_document_byte_for_byte() {
    let fixture = fixture();

    let mut read = 0;
    for row in fixture["signs"].as_array().expect("signs") {
        let name = row["name"].as_str().expect("name");
        let creator = SigningCreator {
            key_uri: row["key_uri"].as_str().expect("key_uri").to_owned(),
            public_key: row["public_key"].as_str().unwrap_or_default().to_owned(),
            private_key: row["private_key"].as_str().map(str::to_owned),
        };
        let created = row["value"]["signature"]["created"].as_str();

        let signed = LinkedDataSignature::new(row["json"].clone()).sign(
            &creator,
            None,
            created.unwrap_or("2023-11-14T22:13:20Z"),
            &NoRemoteContexts,
        );

        match row["raise"].as_str() {
            Some("ArgumentError") => {
                let error = signed.err().unwrap_or_else(|| panic!("{name} must fail"));
                assert!(
                    matches!(error, SignError::NoPrivateKey),
                    "{name}: {error:?}"
                );
            }
            Some(raised) if raised.starts_with("JSON::LD::JsonLdError") => {
                let error = signed.err().unwrap_or_else(|| panic!("{name} must fail"));
                assert!(matches!(error, SignError::JsonLd(_)), "{name}: {error:?}");
            }
            Some(raised) => panic!("{name}: unmapped upstream raise {raised}"),
            None => {
                let signed = signed.unwrap_or_else(|error| panic!("{name}: {error:?}"));
                assert_eq!(
                    serde_json::to_string(&signed).unwrap(),
                    serde_json::to_string(&row["value"]).unwrap(),
                    "sign {name}"
                );
            }
        }
        read += 1;
    }
    assert_eq!(read, fixture["signs"].as_array().unwrap().len());
}

#[test]
fn a_creator_is_a_string_or_a_list_of_strings() {
    use serde_json::json;
    assert_eq!(creator_uris(Some(&json!("a"))), Some(vec!["a"]));
    assert_eq!(creator_uris(Some(&json!(["a", "b"]))), Some(vec!["a", "b"]));
    assert_eq!(creator_uris(None), Some(Vec::new()));
    assert_eq!(creator_uris(Some(&json!(null))), Some(Vec::new()));
    assert_eq!(creator_uris(Some(&json!({ "id": "a" }))), None);
    assert_eq!(creator_uris(Some(&json!(1))), None);
    assert_eq!(creator_uris(Some(&json!(["a", 1]))), None);
}
