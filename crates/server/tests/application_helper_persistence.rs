use mastodon::app::helpers::application_helper as helper;
use serde_json::Value;
use sqlx::PgPool;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/application_helper.json")).expect("fixture")
}

#[test]
fn initial_state_text_matches_rails() {
    let fixture = fixture();
    let mut with_empty = 0;

    for row in fixture["db"]["initial_state_text"].as_array().unwrap() {
        let title = row["title"].as_str();
        let text = row["text"].as_str();
        let url = row["url"].as_str();
        let expected = row["joined"].as_str().unwrap();

        if [title, text, url]
            .iter()
            .flatten()
            .any(|part| part.is_empty())
        {
            with_empty += 1;
        }

        assert_eq!(
            helper::initial_state_text(title, text, url),
            expected,
            "initial_state_text({title:?}, {text:?}, {url:?})"
        );
    }

    assert!(
        with_empty >= 3,
        "`.compact` drops only nil — an EMPTY parameter must still contribute a \
         separator, and only {with_empty} rows exercise that"
    );
}

#[tokio::test]
async fn the_database_backed_helpers_match_rails() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    let fixture = fixture();
    let db = &fixture["db"];
    let seed = &db["seed"];
    let int = |key: &str| seed[key].as_i64().expect(key);
    let ids = |key: &str| -> Vec<i64> {
        seed[key]
            .as_array()
            .expect(key)
            .iter()
            .map(|value| value.as_i64().expect("an id"))
            .collect()
    };

    seed_rows(&pool, &fixture).await;

    let expected: Vec<i64> = db["recent_tag_users"]
        .as_array()
        .unwrap()
        .iter()
        .map(|id| id.as_i64().unwrap())
        .collect();

    assert_eq!(
        helper::recent_tag_users(&pool, int("tag_id"))
            .await
            .expect("query"),
        expected,
        "recent_tag_users"
    );
    assert_eq!(expected.len(), 3, "the limit must be 3");
    assert!(
        expected[0] == expected[1],
        "an account posting twice must fill two slots — `map(&:account)` does \
         not deduplicate, and a corpus without a repeat could not see that"
    );
    let excluded = [int("suspended_id"), int("silenced_id")];
    assert!(
        !expected.iter().any(|id| excluded.contains(id)),
        "a suspended or silenced account must not appear"
    );

    assert_eq!(
        helper::single_user_owner(&pool).await.expect("query"),
        db["single_user_owner"].as_i64(),
        "Account.local.without_suspended.without_internal.first"
    );
    let instance_actor =
        sqlx::query_scalar::<_, Option<i64>>("SELECT id FROM accounts WHERE id = -99")
            .fetch_optional(&pool)
            .await
            .expect("query")
            .flatten();
    if instance_actor.is_some() {
        assert_ne!(
            helper::single_user_owner(&pool).await.expect("query"),
            Some(-99),
            "the instance actor must be excluded"
        );
    }

    assert_eq!(
        helper::web_settings_data(&pool, -424_242)
            .await
            .expect("query"),
        serde_json::json!({})
    );

    let seeded: Vec<i64> = sqlx::query_scalar(
        "SELECT status_id FROM statuses_tags WHERE tag_id = $1 ORDER BY status_id",
    )
    .bind(int("tag_id"))
    .fetch_all(&pool)
    .await
    .expect("query");
    let mut expected_ids = ids("status_ids");
    expected_ids.sort_unstable();
    assert_eq!(seeded, expected_ids);

    cleanup(&pool, &fixture).await;
}

async fn seed_rows(pool: &PgPool, fixture: &Value) {
    cleanup(pool, fixture).await;
    let seed = &fixture["db"]["seed"];
    let int = |key: &str| seed[key].as_i64().expect(key);

    if let Some(owner_id) = fixture["db"]["single_user_owner"].as_i64() {
        let _ = sqlx::query("DELETE FROM accounts WHERE id = $1")
            .bind(owner_id)
            .execute(pool)
            .await;
        sqlx::query(
            "INSERT INTO accounts (id, username, domain, uri, created_at, updated_at) \
             VALUES ($1, 'apphelpowner', NULL, NULL, now(), now())",
        )
        .bind(owner_id)
        .execute(pool)
        .await
        .expect("seed single_user_owner");
    }

    for (id, username, suspended, silenced) in [
        (int("poster_id"), "apphelpa", false, false),
        (int("other_id"), "apphelpb", false, false),
        (int("suspended_id"), "apphelpsus", true, false),
        (int("silenced_id"), "apphelpsil", false, true),
    ] {
        sqlx::query(
            "INSERT INTO accounts (id, username, domain, uri, suspended_at, silenced_at, created_at, updated_at) \
             VALUES ($1, $2, NULL, NULL, CASE WHEN $3 THEN now() END, CASE WHEN $4 THEN now() END, now(), now())",
        )
        .bind(id)
        .bind(username)
        .bind(suspended)
        .bind(silenced)
        .execute(pool)
        .await
        .expect("seed account");
    }

    sqlx::query("INSERT INTO tags (id, name, created_at, updated_at) VALUES ($1, 'apphelptag', now(), now())")
        .bind(int("tag_id"))
        .execute(pool)
        .await
        .expect("seed tag");

    let status_ids: Vec<i64> = seed["status_ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(|id| id.as_i64().unwrap())
        .collect();
    let visibilities: Vec<i64> = seed["status_visibilities"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_i64().unwrap())
        .collect();
    let account_ids: Vec<i64> = seed["status_account_ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(|id| id.as_i64().unwrap())
        .collect();

    for index in 0..status_ids.len() {
        sqlx::query(
            "INSERT INTO statuses (id, account_id, text, visibility, created_at, updated_at) \
             VALUES ($1, $2, 'seed', $3, now(), now())",
        )
        .bind(status_ids[index])
        .bind(account_ids[index])
        .bind(visibilities[index] as i32)
        .execute(pool)
        .await
        .expect("seed status");

        sqlx::query("INSERT INTO statuses_tags (status_id, tag_id) VALUES ($1, $2)")
            .bind(status_ids[index])
            .bind(int("tag_id"))
            .execute(pool)
            .await
            .expect("seed status tag");
    }
}

async fn cleanup(pool: &PgPool, fixture: &Value) {
    let seed = &fixture["db"]["seed"];
    let int = |key: &str| seed[key].as_i64().expect(key);

    for username in [
        "apphelpa",
        "apphelpb",
        "apphelpsus",
        "apphelpsil",
        "apphelpowner",
    ] {
        let _ = sqlx::query(
            "DELETE FROM statuses_tags WHERE status_id IN \
             (SELECT id FROM statuses WHERE account_id IN (SELECT id FROM accounts WHERE username = $1))",
        )
        .bind(username)
        .execute(pool)
        .await;
        let _ = sqlx::query(
            "DELETE FROM statuses WHERE account_id IN (SELECT id FROM accounts WHERE username = $1)",
        )
        .bind(username)
        .execute(pool)
        .await;
        let _ = sqlx::query("DELETE FROM accounts WHERE username = $1")
            .bind(username)
            .execute(pool)
            .await;
    }

    let _ = sqlx::query("DELETE FROM statuses_tags WHERE tag_id = $1")
        .bind(int("tag_id"))
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM tags WHERE name = 'apphelptag'")
        .execute(pool)
        .await;
}
