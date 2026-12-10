use mastodon::app::lib::activitypub::tag_manager::{self, LocalAccountKey, ResourceKind};
use mastodon::app::lib::ostatus::tag_manager::OStatusTagManager;
use mastodon::app::lib::tag_manager::TagManager;
use serde_json::Value;
use sqlx::PgPool;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/ap_tag_manager_reverse.json")).expect("fixture")
}

const DECLARED_DEVIATIONS: [&str; 2] = ["", "#frag"];

struct Seed<'a> {
    local_id: i64,
    remote_id: i64,
    status_id: i64,
    conversation_id: i64,
    collection_id: i64,
    legacy_id: i64,
    username: &'a str,
    remote_uri: &'a str,
    legacy_uri: &'a str,
}

impl<'a> Seed<'a> {
    fn from_fixture(seed: &'a Value) -> Self {
        Self {
            local_id: seed["local_account_id"].as_i64().unwrap(),
            remote_id: seed["remote_account_id"].as_i64().unwrap(),
            status_id: seed["status_id"].as_i64().unwrap(),
            conversation_id: seed["conversation_id"].as_i64().unwrap(),
            collection_id: seed["collection_id"].as_i64().unwrap(),
            legacy_id: seed["legacy_account_id"].as_i64().unwrap(),
            username: seed["local_username"].as_str().unwrap(),
            remote_uri: seed["remote_account_uri"].as_str().unwrap(),
            legacy_uri: seed["legacy_account_uri"].as_str().unwrap(),
        }
    }
}

fn id_of(value: &Value) -> Option<i64> {
    value.get("value").and_then(Value::as_i64)
}

#[tokio::test]
async fn the_reverse_direction_matches_rails() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    let fixture = fixture();
    let seed = Seed::from_fixture(&fixture["seed"]);
    let tag_manager = TagManager::new(
        fixture["local_domain"].as_str().unwrap(),
        fixture["web_domain"].as_str().unwrap(),
    );
    let ostatus = OStatusTagManager::new(fixture["local_domain"].as_str().unwrap());

    seed_rows(&pool, &seed).await;

    for row in fixture["account_keys"].as_array().unwrap() {
        let uri = row["uri"].as_str().unwrap();
        let expected = row["value"].as_array().map(|pair| {
            (
                pair[0].as_str().unwrap().to_owned(),
                pair[1].as_str().unwrap().to_owned(),
            )
        });
        let actual = tag_manager::local_account_key(uri, &tag_manager).map(|key| match key {
            LocalAccountKey::Username(username) => ("username".to_owned(), username),
            LocalAccountKey::Id(id) => ("id".to_owned(), id),
        });
        assert_eq!(actual, expected, "local_account_key({uri:?})");
    }

    for row in fixture["local_accounts"].as_array().unwrap() {
        let uris: Vec<&str> = row["uris"]
            .as_array()
            .unwrap()
            .iter()
            .map(|uri| uri.as_str().unwrap())
            .collect();
        let expected: Vec<i64> = row["ids"]
            .as_array()
            .unwrap()
            .iter()
            .map(|id| id.as_i64().unwrap())
            .collect();
        let actual = tag_manager::uris_to_local_accounts(&pool, &uris, &tag_manager)
            .await
            .expect("query");
        assert_eq!(actual, expected, "uris_to_local_accounts({uris:?})");
    }

    let mut deviations = 0usize;
    let mut hits = 0usize;
    for row in fixture["resolved"].as_array().unwrap() {
        let uri = row["uri"].as_str().unwrap();
        let kind = match row["kind"].as_str().unwrap() {
            "Account" => ResourceKind::Account,
            "Status" => ResourceKind::Status,
            "Conversation" => ResourceKind::Conversation,
            "Collection" => ResourceKind::Collection,
            other => panic!("unexpected kind {other}"),
        };
        let actual = tag_manager::uri_to_resource(&pool, Some(uri), kind, &tag_manager, &ostatus)
            .await
            .expect("query")
            .map(|resolved| resolved.id);

        if DECLARED_DEVIATIONS.contains(&uri) {
            if id_of(row).is_some() {
                deviations += 1;
                assert_eq!(
                    actual, None,
                    "{uri:?}/{kind:?}: upstream resolved an arbitrary local record; \
                     the port must resolve nothing (CLAUDE.md D47)"
                );
            }
            continue;
        }

        if actual.is_some() {
            hits += 1;
        }
        assert_eq!(actual, id_of(row), "uri_to_resource({uri:?}, {kind:?})");
    }

    for row in fixture["actors"].as_array().unwrap() {
        let uri = row["uri"].as_str().unwrap();
        if DECLARED_DEVIATIONS.contains(&uri) {
            continue;
        }
        let actual = tag_manager::uri_to_actor(&pool, Some(uri), &tag_manager, &ostatus)
            .await
            .expect("query")
            .map(|resolved| resolved.id);
        assert_eq!(actual, id_of(row), "uri_to_actor({uri:?})");
    }

    assert_eq!(
        tag_manager::uri_to_actor(&pool, None, &tag_manager, &ostatus)
            .await
            .expect("query"),
        None
    );

    assert!(hits >= 10, "only {hits} references resolved");
    assert!(
        deviations >= 3,
        "only {deviations} deviation rows exercised"
    );

    cleanup(&pool, &seed).await;
}

async fn seed_rows(pool: &PgPool, seed: &Seed<'_>) {
    cleanup(pool, seed).await;
    let Seed {
        local_id,
        remote_id,
        status_id,
        conversation_id,
        collection_id,
        legacy_id,
        username,
        remote_uri,
        legacy_uri,
    } = *seed;

    for (id, name, domain, uri) in [
        (local_id, username.to_owned(), None, String::new()),
        (
            remote_id,
            "remoteal".to_owned(),
            Some("other.example"),
            remote_uri.to_owned(),
        ),
        (
            legacy_id,
            "legacy".to_owned(),
            Some("legacy.example"),
            legacy_uri.to_owned(),
        ),
    ] {
        sqlx::query(
            "INSERT INTO accounts (id, username, domain, uri, created_at, updated_at) \
             VALUES ($1, $2, $3, NULLIF($4, ''), now(), now())",
        )
        .bind(id)
        .bind(&name)
        .bind(domain)
        .bind(&uri)
        .execute(pool)
        .await
        .expect("seed account");
    }

    sqlx::query(
        "INSERT INTO statuses (id, account_id, text, created_at, updated_at) \
         VALUES ($1, $2, 'reverse', now(), now())",
    )
    .bind(status_id)
    .bind(local_id)
    .execute(pool)
    .await
    .expect("seed status");

    sqlx::query(
        "INSERT INTO conversations (id, parent_account_id, created_at, updated_at) \
         VALUES ($1, $2, now(), now())",
    )
    .bind(conversation_id)
    .bind(local_id)
    .execute(pool)
    .await
    .expect("seed conversation");

    sqlx::query(
        "INSERT INTO collections (id, account_id, name, discoverable, local, sensitive, item_count, created_at, updated_at) \
         VALUES ($1, $2, 'c', false, true, false, 0, now(), now())",
    )
    .bind(collection_id)
    .bind(local_id)
    .execute(pool)
    .await
    .expect("seed collection");
}

async fn cleanup(pool: &PgPool, seed: &Seed<'_>) {
    for (table, id) in [
        ("collections", seed.collection_id),
        ("conversations", seed.conversation_id),
        ("statuses", seed.status_id),
    ] {
        let _ = sqlx::query(sqlx::AssertSqlSafe(format!(
            "DELETE FROM {table} WHERE id = $1"
        )))
        .bind(id)
        .execute(pool)
        .await;
    }
    for id in [seed.local_id, seed.remote_id, seed.legacy_id] {
        let _ = sqlx::query("DELETE FROM accounts WHERE id = $1")
            .bind(id)
            .execute(pool)
            .await;
    }
}
