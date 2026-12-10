use mastodon::models::account::{self, AccountAttributes, AccountError, AccountRow};
use serde_json::Value;
use sqlx::PgPool;

const BASE: i64 = 9_702_000_000;

type Redis = redis::aio::ConnectionManager;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/account_model.json")).expect("fixture parses")
}

async fn connect() -> Option<(PgPool, Redis)> {
    crate::support::db::pg_and_redis("redis://127.0.0.1:6379").await
}

#[test]
fn username_normalization_matches_string_squish() {
    let fixture = fixture();
    for case in fixture["squish"].as_array().unwrap() {
        let input = case["input"].as_str().unwrap();
        let expected = case["output"].as_str().unwrap();
        assert_eq!(
            account::squish_username(input),
            expected,
            "squish({input:?})"
        );
    }
}

#[test]
fn the_validation_matrix_matches() {
    let fixture = fixture();
    for case in fixture["validations"].as_array().unwrap() {
        let attributes = case["attributes"].as_object().unwrap();
        let on_create = case["context"] == "create";

        let mut row = AccountRow::blank();
        let assigned = AccountAttributes {
            username: attributes
                .get("username")
                .and_then(Value::as_str)
                .map(str::to_owned),
            domain: attributes
                .get("domain")
                .and_then(Value::as_str)
                .map(|value| Some(value.to_owned())),
            display_name: attributes
                .get("display_name")
                .and_then(Value::as_str)
                .map(str::to_owned),
            note: attributes
                .get("note")
                .and_then(Value::as_str)
                .map(str::to_owned),
            uri: attributes
                .get("uri")
                .and_then(Value::as_str)
                .map(str::to_owned),
            actor_type: attributes
                .get("actor_type")
                .and_then(Value::as_str)
                .map(|value| Some(value.to_owned())),
            inbox_url: attributes
                .get("inbox_url")
                .and_then(Value::as_str)
                .map(str::to_owned),
            followers_url: attributes
                .get("followers_url")
                .and_then(Value::as_str)
                .map(str::to_owned),
            ..AccountAttributes::default()
        };
        let changes = row.assign(&assigned);

        assert_eq!(
            row.username,
            case["username_after_normalization"].as_str().unwrap(),
            "the `squish` normalizer runs on ASSIGNMENT, before validation: {attributes:?}"
        );

        let errors = row.validate(
            on_create,
            changes,
            case["username_taken"].as_bool().unwrap(),
            case["username_reserved"].as_bool().unwrap(),
            false,
        );

        let mut observed: Vec<(String, String)> = errors
            .iter()
            .map(|AccountError { attribute, kind }| {
                ((*attribute).to_owned(), kind.name().to_owned())
            })
            .collect();
        observed.sort();
        observed.dedup();

        let mut expected: Vec<(String, String)> = case["errors"]
            .as_array()
            .unwrap()
            .iter()
            .map(|pair| {
                (
                    pair[0].as_str().unwrap().to_owned(),
                    pair[1].as_str().unwrap().to_owned(),
                )
            })
            .collect();
        expected.sort();
        expected.dedup();

        assert_eq!(observed, expected, "validating {attributes:?}");
        assert_eq!(
            errors.is_empty(),
            case["valid"].as_bool().unwrap(),
            "validity of {attributes:?}"
        );
    }
}

#[test]
fn fields_attributes_carries_verification_by_value() {
    let fixture = fixture();
    for case in fixture["fields_attributes"].as_array().unwrap() {
        let mut row = AccountRow::blank();
        row.fields = Some(case["existing"].clone());

        let attributes: Vec<(String, String)> = case["attributes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| {
                (
                    entry["name"].as_str().unwrap_or_default().to_owned(),
                    entry["value"].as_str().unwrap_or_default().to_owned(),
                )
            })
            .collect();

        row.set_fields_attributes(&attributes);

        assert_eq!(
            row.fields.as_ref().unwrap(),
            &case["result"],
            "fields_attributes= over {:?}",
            case["existing"]
        );
    }
}

#[test]
fn build_fields_pads_from_the_raw_column() {
    let fixture = fixture();
    for case in fixture["build_fields"].as_array().unwrap() {
        let mut row = AccountRow::blank();
        row.fields = match &case["existing"] {
            Value::Null => None,
            other => Some(other.clone()),
        };

        row.build_fields();

        let observed = row.fields.clone().unwrap_or(Value::Null);
        assert_eq!(
            observed, case["result"],
            "build_fields over {:?}",
            case["existing"]
        );
    }
}

#[test]
fn the_inverse_aliases_cast_and_negate() {
    let fixture = fixture();
    for case in fixture["inverse_alias"].as_array().unwrap() {
        let input = match &case["input"] {
            Value::Null => None,
            Value::Bool(value) => Some(if *value { "true" } else { "false" }),
            Value::String(value) => Some(value.as_str()),
            other => panic!("unexpected input {other:?}"),
        };

        let mut row = AccountRow::blank();
        row.set_show_collections(input);
        assert_eq!(
            row.hide_collections,
            Some(case["hide_collections"].as_bool().unwrap()),
            "show_collections= {input:?}"
        );
        assert_eq!(
            row.show_collections(),
            case["show_collections"].as_bool().unwrap()
        );

        let mut other = AccountRow::blank();
        other.set_unlocked(input);
        assert_eq!(
            other.locked,
            case["locked"].as_bool().unwrap(),
            "unlocked= {input:?}"
        );
        assert_eq!(other.unlocked(), case["unlocked"].as_bool().unwrap());
    }

    for case in fixture["inverse_alias_readers"].as_array().unwrap() {
        let mut row = AccountRow::blank();
        row.hide_collections = case["hide_collections"].as_bool();
        assert_eq!(
            row.show_collections(),
            case["show_collections"].as_bool().unwrap(),
            "hide_collections = {:?}",
            case["hide_collections"]
        );
    }
}

#[test]
fn the_mention_scan_splits_with_a_limit_and_dedupes_pairs() {
    let fixture = fixture();
    for case in fixture["mention_scan"].as_array().unwrap() {
        let text = case["text"].as_str().unwrap();

        let scanned: Vec<Vec<String>> = account::scan_mentions(text)
            .into_iter()
            .map(|handle| match handle.split_once('@') {
                Some((username, domain)) => vec![username.to_owned(), domain.to_owned()],
                None => vec![handle],
            })
            .collect();

        let expected: Vec<Vec<String>> = case["scanned"]
            .as_array()
            .unwrap()
            .iter()
            .map(|pair| {
                pair.as_array()
                    .unwrap()
                    .iter()
                    .map(|value| value.as_str().unwrap().to_owned())
                    .collect()
            })
            .collect();

        assert_eq!(scanned, expected, "scanning {text:?}");
    }
}

#[tokio::test]
async fn merge_with_moves_rows_and_skips_collisions() {
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    let fixture = fixture();
    let expected = &fixture["merge"];

    let survivor_id = BASE + 20;
    let duplicate_id = BASE + 21;
    let bystander_id = BASE + 22;
    let ids = vec![survivor_id, duplicate_id, bystander_id];

    cleanup(&pool, &ids).await;
    for (id, username) in [
        (survivor_id, "merge_survivor"),
        (duplicate_id, "merge_duplicate"),
        (bystander_id, "merge_bystander"),
    ] {
        sqlx::query(
            "INSERT INTO accounts (id, username, created_at, updated_at) \
             VALUES ($1, $2, (now() AT TIME ZONE 'UTC'), (now() AT TIME ZONE 'UTC'))",
        )
        .bind(id)
        .bind(username)
        .execute(&pool)
        .await
        .unwrap();
    }

    sqlx::query(
        "INSERT INTO statuses (id, account_id, text, created_at, updated_at) \
         VALUES ($1, $2, 'moved', (now() AT TIME ZONE 'UTC'), (now() AT TIME ZONE 'UTC'))",
    )
    .bind(BASE + 30)
    .bind(duplicate_id)
    .execute(&pool)
    .await
    .unwrap();

    for (account_id, target_account_id) in [
        (duplicate_id, bystander_id),
        (survivor_id, bystander_id),
        (bystander_id, duplicate_id),
    ] {
        sqlx::query(
            "INSERT INTO follows (account_id, target_account_id, created_at, updated_at) \
             VALUES ($1, $2, (now() AT TIME ZONE 'UTC'), (now() AT TIME ZONE 'UTC'))",
        )
        .bind(account_id)
        .bind(target_account_id)
        .execute(&pool)
        .await
        .unwrap();
    }

    let survivor = account::find(&pool, survivor_id).await.unwrap();
    let report = survivor
        .merge_with(&pool, &mut redis, duplicate_id)
        .await
        .unwrap();
    assert!(report.skipped > 0, "the colliding follow must be SKIPPED");

    let statuses_on_survivor: i64 =
        sqlx::query_scalar("SELECT count(*) FROM statuses WHERE account_id = $1")
            .bind(survivor_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(
        statuses_on_survivor,
        expected["statuses_on_survivor"].as_i64().unwrap()
    );

    let statuses_on_duplicate: i64 =
        sqlx::query_scalar("SELECT count(*) FROM statuses WHERE account_id = $1")
            .bind(duplicate_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(
        statuses_on_duplicate,
        expected["statuses_on_duplicate"].as_i64().unwrap()
    );

    let from_duplicate: Vec<i64> =
        sqlx::query_scalar("SELECT target_account_id FROM follows WHERE account_id = $1")
            .bind(duplicate_id)
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(from_duplicate, vec![bystander_id]);

    let to_survivor: Vec<i64> =
        sqlx::query_scalar("SELECT account_id FROM follows WHERE target_account_id = $1")
            .bind(survivor_id)
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(to_survivor, vec![bystander_id]);

    let to_duplicate: Vec<i64> =
        sqlx::query_scalar("SELECT account_id FROM follows WHERE target_account_id = $1")
            .bind(duplicate_id)
            .fetch_all(&pool)
            .await
            .unwrap();
    assert!(to_duplicate.is_empty());

    cleanup(&pool, &ids).await;
}

#[tokio::test]
async fn the_appeal_reattribution_is_not_performed() {
    let Some((pool, mut redis)) = connect().await else {
        return;
    };

    let survivor_id = BASE + 23;
    let duplicate_id = BASE + 24;
    let ids = vec![survivor_id, duplicate_id];
    cleanup(&pool, &ids).await;

    for (id, username) in [
        (survivor_id, "appeal_survivor"),
        (duplicate_id, "appeal_dup"),
    ] {
        sqlx::query(
            "INSERT INTO accounts (id, username, created_at, updated_at) \
             VALUES ($1, $2, (now() AT TIME ZONE 'UTC'), (now() AT TIME ZONE 'UTC'))",
        )
        .bind(id)
        .bind(username)
        .execute(&pool)
        .await
        .unwrap();
    }

    sqlx::query(
        "INSERT INTO account_warnings (id, account_id, target_account_id, action, created_at, updated_at) \
         VALUES ($1, $2, $2, 0, (now() AT TIME ZONE 'UTC'), (now() AT TIME ZONE 'UTC'))",
    )
    .bind(duplicate_id)
    .bind(duplicate_id)
    .execute(&pool)
    .await
    .unwrap();

    sqlx::query(
        "INSERT INTO appeals (account_id, account_warning_id, text, created_at, updated_at) \
         VALUES ($1, $2, 'please', (now() AT TIME ZONE 'UTC'), (now() AT TIME ZONE 'UTC'))",
    )
    .bind(duplicate_id)
    .bind(duplicate_id)
    .execute(&pool)
    .await
    .unwrap();

    let survivor = account::find(&pool, survivor_id).await.unwrap();
    survivor
        .merge_with(&pool, &mut redis, duplicate_id)
        .await
        .expect("the merge completes rather than raising InvalidForeignKey");

    let (account_id, warning_id): (i64, i64) = sqlx::query_as(
        "SELECT account_id, account_warning_id FROM appeals WHERE account_warning_id = $1",
    )
    .bind(duplicate_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(account_id, survivor_id, "the appeal moved by account_id");
    assert_eq!(
        warning_id, duplicate_id,
        "its warning is NOT repointed at the surviving account"
    );

    let _ = sqlx::query("DELETE FROM appeals WHERE account_id = ANY($1)")
        .bind(&ids)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM account_warnings WHERE id = $1")
        .bind(duplicate_id)
        .execute(&pool)
        .await;
    cleanup(&pool, &ids).await;
}

#[tokio::test]
async fn the_followers_hashes_match() {
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    let fixture = fixture();
    let expected = &fixture["followers_hash"];

    let target_id = BASE + 25;
    let mut ids = vec![target_id];
    let accounts = expected["accounts"].as_array().unwrap();
    for (index, _) in accounts.iter().enumerate() {
        ids.push(BASE + 26 + index as i64);
    }
    cleanup(&pool, &ids).await;

    sqlx::query(
        "INSERT INTO accounts (id, username, created_at, updated_at) \
         VALUES ($1, 'hash_target', (now() AT TIME ZONE 'UTC'), (now() AT TIME ZONE 'UTC'))",
    )
    .bind(target_id)
    .execute(&pool)
    .await
    .unwrap();

    for account in accounts {
        let id = account["id"].as_i64().unwrap();
        ids.push(id);
        sqlx::query(
            "INSERT INTO accounts (id, username, domain, uri, id_scheme, created_at, updated_at) \
             VALUES ($1, $2, $3, NULLIF($4, ''), $5, (now() AT TIME ZONE 'UTC'), (now() AT TIME ZONE 'UTC'))",
        )
        .bind(id)
        .bind(account["username"].as_str().unwrap())
        .bind(account["domain"].as_str())
        .bind(account["uri"].as_str().unwrap_or(""))
        .bind(if account["id_scheme"] == "numeric_ap_id" {
            1_i32
        } else {
            0_i32
        })
        .execute(&pool)
        .await
        .unwrap();

        sqlx::query(
            "INSERT INTO follows (account_id, target_account_id, created_at, updated_at) \
             VALUES ($1, $2, (now() AT TIME ZONE 'UTC'), (now() AT TIME ZONE 'UTC'))",
        )
        .bind(id)
        .bind(target_id)
        .execute(&pool)
        .await
        .unwrap();
    }

    let target = account::find(&pool, target_id).await.unwrap();

    for key in [
        format!("followers_hash:{target_id}:local"),
        format!("followers_hash:{target_id}:https://peer.example/"),
        format!("followers_hash:{target_id}:https://other.example/"),
        format!("followers_hash:{target_id}:https://nobody.example/"),
    ] {
        mastodon::config::cache::delete(&mut redis, &key)
            .await
            .unwrap();
    }

    let uris =
        mastodon::app::lib::activitypub::tag_manager::Uris::new(routes_from_fixture(expected));
    let local = target
        .local_followers_hash(&pool, &mut redis, &uris)
        .await
        .unwrap();
    assert_eq!(
        local,
        expected["local"].as_str().unwrap(),
        "local_followers_hash"
    );

    let peer = target
        .remote_followers_hash(&pool, &mut redis, "https://peer.example/users/ra")
        .await
        .unwrap();
    assert_eq!(peer.as_deref(), expected["remote_peer"].as_str());

    let other = target
        .remote_followers_hash(&pool, &mut redis, "https://other.example/users/ro")
        .await
        .unwrap();
    assert_eq!(other.as_deref(), expected["remote_other"].as_str());

    let unknown = target
        .remote_followers_hash(&pool, &mut redis, "https://nobody.example/users/x")
        .await
        .unwrap();
    assert_eq!(unknown.as_deref(), expected["remote_unknown"].as_str());

    let garbage = target
        .remote_followers_hash(&pool, &mut redis, "not a url")
        .await
        .unwrap();
    assert_eq!(garbage, None, "a prefix-less url returns nil");
    assert!(expected["remote_garbage"].is_null());

    cleanup(&pool, &ids).await;
}

fn routes_from_fixture(expected: &Value) -> mastodon::config::Routes {
    let sample = expected["uri_for_local_named"].as_str().unwrap();
    let without_scheme = sample.split("://").nth(1).unwrap();
    let host = without_scheme.split('/').next().unwrap();
    let scheme = sample.split("://").next().unwrap();
    mastodon::config::Routes::new(host, scheme == "https")
}

async fn cleanup(pool: &PgPool, ids: &[i64]) {
    for table in [
        "follows",
        "follow_requests",
        "blocks",
        "mutes",
        "account_pins",
    ] {
        let _ = sqlx::query(sqlx::AssertSqlSafe(format!(
            "DELETE FROM {table} WHERE account_id = ANY($1) OR target_account_id = ANY($1)"
        )))
        .bind(ids)
        .execute(pool)
        .await;
    }
    for table in ["statuses", "account_stats", "canonical_email_blocks"] {
        let column = if table == "canonical_email_blocks" {
            "reference_account_id"
        } else {
            "account_id"
        };
        let _ = sqlx::query(sqlx::AssertSqlSafe(format!(
            "DELETE FROM {table} WHERE {column} = ANY($1)"
        )))
        .bind(ids)
        .execute(pool)
        .await;
    }
    let _ = sqlx::query("DELETE FROM accounts WHERE id = ANY($1)")
        .bind(ids)
        .execute(pool)
        .await;
}
