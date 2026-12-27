use chrono::NaiveDateTime;
use mastodon::app::lib::activitypub::tag_manager::Uris;
use mastodon::app::lib::ostatus::tag_manager::OStatusTagManager;
use mastodon::app::lib::tag_manager::TagManager;
use mastodon::config::Routes;
use mastodon::models::keypair::{self, Candidate, FromKeyid, Keypair, UriOriginUnreadable};
use mastodon::vendor::active_record_encryption as are;
use serde_json::Value;
use sqlx::PgPool;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/keypair.json")).expect("valid JSON")
}

fn config(fixture: &Value) -> are::Config {
    let keys = &fixture["active_record_encryption"];
    are::Config {
        primary_key: keys["primary_key"].as_str().expect("key").to_owned(),
        deterministic_key: keys["deterministic_key"].as_str().expect("key").to_owned(),
        key_derivation_salt: keys["key_derivation_salt"]
            .as_str()
            .expect("salt")
            .to_owned(),
    }
}

fn timestamp(value: &Value) -> NaiveDateTime {
    NaiveDateTime::parse_from_str(value.as_str().expect("timestamp"), "%Y-%m-%dT%H:%M:%S%.fZ")
        .expect("iso8601")
}

fn row_ids(fixture: &Value) -> Vec<i64> {
    fixture["rows"]
        .as_object()
        .expect("rows")
        .values()
        .map(|row| row["id"].as_i64().expect("id"))
        .collect()
}

async fn seed(pool: &PgPool, fixture: &Value) {
    let ids = row_ids(fixture);
    sqlx::query("DELETE FROM keypairs WHERE id = ANY($1)")
        .bind(&ids)
        .execute(pool)
        .await
        .expect("clear seeded keypairs");

    sqlx::query("DELETE FROM accounts WHERE username = ANY($1)")
        .bind(vec!["kplocal".to_owned(), "kpremote".to_owned()])
        .execute(pool)
        .await
        .expect("clear seeded accounts");

    for name in ["local", "remote"] {
        let account = &fixture["accounts"][name];
        sqlx::query(
            "INSERT INTO accounts (id, username, public_key, uri, inbox_url, domain, created_at, \
                                   updated_at) \
             VALUES ($1, $2, $3, NULLIF($4, ''), $5, $6, now(), now()) \
             ON CONFLICT (id) DO UPDATE SET public_key = EXCLUDED.public_key",
        )
        .bind(account["id"].as_i64().expect("id"))
        .bind(format!("kp{name}"))
        .bind(account["public_key"].as_str().unwrap_or(""))
        .bind(account["uri"].as_str())
        .bind(account["inbox_url"].as_str().unwrap_or(""))
        .bind(if name == "local" {
            None
        } else {
            Some("kp.example")
        })
        .execute(pool)
        .await
        .expect("seed account");
    }

    for row in fixture["rows"].as_object().expect("rows").values() {
        sqlx::query(
            "INSERT INTO keypairs (id, account_id, uri, local_fragment, public_key, private_key, \
                                   revoked, type, expires_at, created_at, updated_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)",
        )
        .bind(row["id"].as_i64().expect("id"))
        .bind(row["account_id"].as_i64().expect("account_id"))
        .bind(row["uri"].as_str())
        .bind(row["local_fragment"].as_str())
        .bind(row["public_key"].as_str().expect("public_key"))
        .bind(row["private_key_ciphertext"].as_str())
        .bind(row["revoked"].as_bool().expect("revoked"))
        .bind(row["type"].as_i64().expect("type") as i32)
        .bind(
            row["expires_at"].as_str().map(|at| {
                NaiveDateTime::parse_from_str(at, "%Y-%m-%dT%H:%M:%S%.fZ").expect("iso8601")
            }),
        )
        .bind(timestamp(&row["created_at"]))
        .bind(timestamp(&row["updated_at"]))
        .execute(pool)
        .await
        .expect("seed keypair");
    }
}

async fn cleanup(pool: &PgPool, fixture: &Value) {
    let ids = row_ids(fixture);
    sqlx::query("DELETE FROM keypairs WHERE id = ANY($1)")
        .bind(&ids)
        .execute(pool)
        .await
        .expect("clear seeded keypairs");
    sqlx::query("DELETE FROM accounts WHERE username = ANY($1)")
        .bind(vec!["kplocal".to_owned(), "kpremote".to_owned()])
        .execute(pool)
        .await
        .expect("clear seeded accounts");
}

async fn stored(pool: &PgPool, fixture: &Value, name: &str) -> Keypair {
    let row = &fixture["rows"][name];
    let id = row["id"].as_i64().expect("id");
    keypair::for_account(pool, row["account_id"].as_i64().expect("account_id"))
        .await
        .expect("read")
        .into_iter()
        .find(|keypair| keypair.id == id)
        .unwrap_or_else(|| panic!("missing row {name}"))
}

#[tokio::test]
async fn the_model_matches_rails_over_the_real_table() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    let fixture = fixture();
    seed(&pool, &fixture).await;

    let now = timestamp(&fixture["now"]);
    let ids = row_ids(&fixture);

    let mut unexpired: Vec<i64> = keypair::unexpired(&pool, now)
        .await
        .expect("unexpired")
        .into_iter()
        .filter(|row| ids.contains(&row.id))
        .map(|row| row.id)
        .collect();
    unexpired.sort_unstable();
    assert_eq!(
        unexpired,
        fixture["scopes"]["unexpired"]
            .as_array()
            .expect("unexpired")
            .iter()
            .map(|id| id.as_i64().expect("id"))
            .collect::<Vec<_>>()
    );

    let mut usable: Vec<i64> = keypair::usable(&pool, now)
        .await
        .expect("usable")
        .into_iter()
        .filter(|row| ids.contains(&row.id))
        .map(|row| row.id)
        .collect();
    usable.sort_unstable();
    assert_eq!(
        usable,
        fixture["scopes"]["usable"]
            .as_array()
            .expect("usable")
            .iter()
            .map(|id| id.as_i64().expect("id"))
            .collect::<Vec<_>>()
    );

    let boundary = &fixture["boundary_scopes"];
    let at = timestamp(&boundary["now"]);
    for (scope, rows) in [
        (
            "unexpired",
            keypair::unexpired(&pool, at).await.expect("scope"),
        ),
        ("usable", keypair::usable(&pool, at).await.expect("scope")),
    ] {
        let mut seen: Vec<i64> = rows
            .into_iter()
            .filter(|row| ids.contains(&row.id))
            .map(|row| row.id)
            .collect();
        seen.sort_unstable();
        assert_eq!(
            seen,
            boundary[scope]
                .as_array()
                .expect("scope")
                .iter()
                .map(|id| id.as_i64().expect("id"))
                .collect::<Vec<_>>(),
            "{scope} at the exact expires_at"
        );
    }
    let edge = stored(&pool, &fixture, "remote_boundary").await;
    assert_eq!(
        edge.expired(at),
        boundary["expired?"],
        "expired? at the edge"
    );
    assert_eq!(edge.usable(at), boundary["usable?"], "usable? at the edge");

    let web_domain = fixture["web_domain"].as_str().expect("web_domain");
    let local_domain = fixture["local_domain"].as_str().expect("local_domain");
    let use_https = fixture["use_https"].as_bool().expect("use_https");
    let uris = Uris::new(Routes::new(web_domain, use_https));
    let tag_manager = TagManager::new(local_domain, web_domain);
    let ostatus = OStatusTagManager::new(local_domain);

    let encryption = config(&fixture);
    let mut read = 0;
    for expected in fixture["predicates"].as_array().expect("predicates") {
        let name = expected["name"].as_str().expect("name");
        let row = stored(&pool, &fixture, name).await;

        assert_eq!(row.expires(), expected["expires?"], "{name} expires?");
        assert_eq!(row.expired(now), expected["expired?"], "{name} expired?");
        assert_eq!(row.usable(now), expected["usable?"], "{name} usable?");
        assert_eq!(
            row.account_id,
            expected["actor_id"].as_i64().expect("actor_id"),
            "{name} actor"
        );

        let account = mastodon::models::account::find_by_id(&pool, row.account_id)
            .await
            .expect("read account")
            .expect("account");
        let account_uri = keypair::account_uri(&uris, &account).unwrap_or_default();
        assert_eq!(
            row.full_uri(&account_uri),
            expected["full_uri"].as_str().expect("full_uri"),
            "{name} full_uri"
        );

        let private_key = row.private_key(&encryption).expect("decrypt");
        assert_eq!(
            private_key.as_deref(),
            expected["private_key"].as_str(),
            "{name} decrypted private_key"
        );

        let public_pem = row
            .public_key(&encryption)
            .expect("public key")
            .public_key_to_pem()
            .expect("pem");
        assert_eq!(
            String::from_utf8(public_pem).expect("ascii"),
            expected["keypair_public_pem"]["value"]
                .as_str()
                .expect("pem"),
            "{name} keypair.public_key"
        );

        let has_private = row.keypair(&encryption).is_ok();
        assert_eq!(
            has_private,
            expected["keypair_private?"]["value"]
                .as_bool()
                .expect("private?"),
            "{name} keypair.private?"
        );
        read += 1;
    }
    assert_eq!(read, fixture["predicates"].as_array().unwrap().len());

    let mut read = 0;
    for expected in fixture["from_keyid"].as_array().expect("from_keyid") {
        let uri = expected["uri"].as_str().expect("uri");
        let found = keypair::from_keyid(&pool, uri, &uris, &tag_manager, &ostatus)
            .await
            .unwrap_or_else(|error| panic!("{uri}: {error:?}"));

        match expected["value"].as_object() {
            None => assert!(matches!(found, FromKeyid::None), "{uri} must not resolve"),
            Some(value) => match found {
                FromKeyid::Stored(row) => {
                    assert_eq!(value["persisted"], true, "{uri} is not persisted upstream");
                    assert_eq!(row.id, value["id"].as_i64().expect("id"), "{uri} id");
                    assert_eq!(row.uri, value["uri"].as_str().expect("uri"), "{uri} uri");
                    assert_eq!(
                        row.account_id,
                        value["account_id"].as_i64().expect("account"),
                        "{uri} account"
                    );
                    assert_eq!(
                        row.public_key,
                        value["public_key"].as_str().expect("pem"),
                        "{uri} public_key"
                    );
                }
                FromKeyid::Legacy(row, _) => {
                    assert_eq!(value["persisted"], false, "{uri} is persisted upstream");
                    assert_eq!(row.uri, value["uri"].as_str().expect("uri"), "{uri} uri");
                    assert_eq!(
                        row.account_id,
                        value["account_id"].as_i64().expect("account"),
                        "{uri} account"
                    );
                    assert_eq!(
                        row.public_key,
                        value["public_key"].as_str().expect("pem"),
                        "{uri} public_key"
                    );
                    assert_eq!(
                        value["has_private_key"], false,
                        "{uri}: a legacy keypair has a private key upstream"
                    );
                    assert_eq!(
                        row.key_type,
                        value["type"].as_i64().expect("type") as i32,
                        "{uri} type"
                    );
                }
                FromKeyid::None => panic!("{uri} resolves upstream and not here"),
            },
        }
        read += 1;
    }
    assert_eq!(read, fixture["from_keyid"].as_array().unwrap().len());

    cleanup(&pool, &fixture).await;
}

#[test]
fn the_validation_matrix_matches_rails() {
    let fixture = fixture();
    let accounts = &fixture["accounts"];
    let mut read = 0;
    for case in fixture["validations"].as_array().expect("validations") {
        let name = case["name"].as_str().expect("name");
        let local = case["account"] == "local";
        let candidate = Candidate {
            uri: case["uri"].as_str(),
            local_fragment: case["local_fragment"].as_str(),
            public_key: case["public_key"].as_str(),
            private_key: case["private_key"].as_str(),
        };
        let outcome = keypair::validate(
            &candidate,
            local,
            accounts[case["account"].as_str().expect("account")]["uri"].as_str(),
        )
        .map(|errors| {
            errors
                .into_iter()
                .map(|error| error.detail())
                .collect::<Vec<_>>()
        });

        let expected = match case["value"].as_array() {
            Some(details) => Ok(details
                .iter()
                .map(|detail| {
                    (
                        detail[0].as_str().expect("attribute"),
                        detail[1].as_str().expect("error"),
                    )
                })
                // The unique indexes enforce these.
                .filter(|(_, error)| *error != "taken")
                .collect::<Vec<_>>()),
            None => {
                assert_eq!(case["raise"], "NoMethodError", "{name}");
                Err(UriOriginUnreadable)
            }
        };
        assert_eq!(outcome, expected, "{name}");
        read += 1;
    }
    assert_eq!(read, fixture["validations"].as_array().unwrap().len());
}
