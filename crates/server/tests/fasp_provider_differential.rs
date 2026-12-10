use mastodon::app::lib::validation_error_formatter::ToEntry;
use mastodon::models::fasp::capability::{self, Capability, Values};
use mastodon::models::fasp::provider::{self, Provider};
use serde_json::Value;

fn document() -> Value {
    serde_json::from_str(include_str!("fixtures/fasp_provider.json")).expect("valid JSON")
}

fn blank_provider() -> Provider {
    Provider {
        id: 0,
        base_url: String::new(),
        confirmed: false,
        contact_email: None,
        created_at: chrono::NaiveDateTime::default(),
        delivery_last_failed_at: None,
        fediverse_account: None,
        name: String::new(),
        privacy_policy: None,
        provider_public_key_pem: String::new(),
        remote_identifier: String::new(),
        server_private_key_pem: String::new(),
        sign_in_url: None,
        updated_at: chrono::NaiveDateTime::default(),
    }
}

#[test]
fn the_provider_decisions_match_ruby() {
    let document = document();

    assert_eq!(
        provider::retry_interval().num_seconds(),
        document["retry_interval_seconds"]
            .as_i64()
            .expect("interval")
    );

    let with_private = Provider {
        server_private_key_pem: document["private_key_pem"]
            .as_str()
            .expect("private key")
            .to_owned(),
        ..blank_provider()
    };
    assert_eq!(
        with_private.server_public_key_base64().as_deref(),
        document["server_public_key_base64"].as_str()
    );

    let with_public = Provider {
        provider_public_key_pem: document["public_key_pem"]
            .as_str()
            .expect("public key")
            .to_owned(),
        ..blank_provider()
    };
    assert_eq!(
        with_public.provider_public_key_fingerprint().as_deref(),
        document["provider_public_key_fingerprint"].as_str()
    );
    assert_eq!(
        with_public.provider_public_key_raw().map(|raw| raw.len()),
        Some(32)
    );

    let from_base64 = &document["from_base64"];
    assert_eq!(
        provider::provider_public_key_pem_from_base64(
            from_base64["input"].as_str().expect("input")
        )
        .as_deref(),
        from_base64["pem"].as_str()
    );
    assert_eq!(
        provider::provider_public_key_pem_from_base64(""),
        None,
        "a blank assignment leaves the pem untouched"
    );
    assert!(from_base64["blank_input_pem"].is_null());

    for row in document["validation"].as_array().expect("validation") {
        let got: Vec<String> = provider::validate(
            row["name"].as_str(),
            row["base_url"].as_str(),
            row["provider_public_key_pem"].as_str(),
            row["remote_identifier"].as_str(),
        )
        .iter()
        .map(|error| error.message())
        .collect();
        let want: Vec<&str> = row["messages"]
            .as_array()
            .expect("messages")
            .iter()
            .map(|message| message.as_str().expect("message"))
            .collect();
        assert_eq!(got, want, "validation for {:?}", row["base_url"]);
    }

    for row in document["enabled_capabilities"]
        .as_array()
        .expect("enabled capabilities")
    {
        let capabilities: Vec<Capability> = row["capabilities"]
            .as_array()
            .expect("capabilities")
            .iter()
            .map(|capability| Capability {
                id: capability[0].as_i64().expect("id"),
                name: capability[1].as_str().expect("name").to_owned(),
                version: capability[2].as_str().expect("version").to_owned(),
                enabled: capability[3].as_bool().expect("enabled"),
                fasp_provider_id: 0,
                created_at: chrono::NaiveDateTime::default(),
                updated_at: chrono::NaiveDateTime::default(),
            })
            .collect();
        let want: Vec<i64> = row["enabled"]
            .as_array()
            .expect("enabled")
            .iter()
            .map(|id| id.as_i64().expect("id"))
            .collect();
        assert_eq!(
            provider::enabled_capabilities(&capabilities),
            want,
            "{:?}",
            row["capabilities"]
        );
    }

    for row in document["remote_capability"]
        .as_array()
        .expect("remote capability")
    {
        let version = row["version"].as_str().expect("version");
        assert_eq!(
            capability::major_version(version),
            row["major_version"].as_str(),
            "major version of {version:?}"
        );
        let values = Values {
            enabled: row["after"].as_bool(),
            name: row["name"].as_str().map(str::to_owned),
            version: Some(version.to_owned()),
        };
        let calls: Vec<Value> = capability::remote_capability_request(
            row["before"].as_bool().expect("before"),
            &values,
        )
        .expect("request")
        .into_iter()
        .map(|(verb, path)| serde_json::json!([verb, path]))
        .collect();
        assert_eq!(Value::Array(calls), row["calls"], "{row}");
    }
}
