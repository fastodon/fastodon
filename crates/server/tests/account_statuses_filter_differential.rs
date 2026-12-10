use std::time::Duration;

use mastodon::app::lib::account_statuses_filter::{results, results_for, Audience, Params};
use serde_json::Value;
use sqlx::postgres::PgPoolOptions;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/account_statuses_filter.json")).expect("valid JSON")
}

#[test]
fn param_predicates_match_ruby() {
    let fixture = fixture();
    let cases = fixture["cases"].as_array().unwrap();
    assert!(!cases.is_empty());
    for case in cases {
        let params_json = &case["params"];
        let get = |key: &str| params_json.get(key).and_then(Value::as_str);
        let params = Params {
            pinned: get("pinned"),
            tagged: get("tagged"),
            only_media: get("only_media"),
            exclude_replies: get("exclude_replies"),
            exclude_reblogs: get("exclude_reblogs"),
            exclude_direct: get("exclude_direct"),
        };

        let checks = [
            ("pinned", params.pinned()),
            ("only_media", params.only_media()),
            ("exclude_replies", params.exclude_replies()),
            ("exclude_reblogs", params.exclude_reblogs()),
            ("exclude_direct", params.exclude_direct()),
            ("tagged", params.tagged()),
            ("reblogs_may_occur", params.reblogs_may_occur()),
        ];
        for (name, got) in checks {
            assert_eq!(got, case[name].as_bool().unwrap(), "[{params:?}] {name}");
        }
    }
}

#[tokio::test]
async fn database_scopes_return_the_same_ids_as_active_record() {
    let database_url = std::env::var("TEST_DATABASE_URL")
        .unwrap_or_else(|_| "postgresql://localhost/mastodon_test".to_owned());
    let pool = match PgPoolOptions::new()
        .acquire_timeout(Duration::from_secs(2))
        .connect(&database_url)
        .await
    {
        Ok(pool) => pool,
        Err(_) => {
            eprintln!("skipping: PostgreSQL unavailable");
            return;
        }
    };
    let data = fixture();
    let seed = &data["seed"];
    let account_ids: Vec<i64> = seed["account_ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(|id| id.as_i64().unwrap())
        .collect();
    let media_ids: Vec<i64> = seed["media"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row[0].as_i64().unwrap())
        .collect();
    sqlx::query("DELETE FROM media_attachments WHERE id = ANY($1)")
        .bind(&media_ids)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM accounts WHERE id = ANY($1)")
        .bind(&account_ids)
        .execute(&pool)
        .await
        .unwrap();
    let tag_ids: Vec<i64> = seed["tags"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row[0].as_i64().unwrap())
        .collect();
    sqlx::query("DELETE FROM tags WHERE id = ANY($1)")
        .bind(&tag_ids)
        .execute(&pool)
        .await
        .unwrap();

    for row in seed["accounts"].as_array().unwrap() {
        let suspended_at = row["suspended_at"].as_str().map(|time| {
            chrono::DateTime::parse_from_rfc3339(time)
                .unwrap()
                .naive_utc()
        });
        sqlx::query(
            "INSERT INTO accounts (id, username, domain, suspended_at, created_at, updated_at)
             VALUES ($1, $2, $3, $4, NOW(), NOW())",
        )
        .bind(row["id"].as_i64().unwrap())
        .bind(row["username"].as_str().unwrap())
        .bind(row["domain"].as_str())
        .bind(suspended_at)
        .execute(&pool)
        .await
        .unwrap();
    }
    for row in seed["statuses"].as_array().unwrap() {
        let attachments: Option<Vec<i64>> = row["ordered_media_attachment_ids"]
            .as_array()
            .map(|ids| ids.iter().map(|id| id.as_i64().unwrap()).collect());
        sqlx::query(
            "INSERT INTO statuses
                (id, account_id, text, visibility, reply, in_reply_to_account_id,
                 reblog_of_id, ordered_media_attachment_ids, deleted_at, created_at, updated_at)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,NULL,$9,$10)",
        )
        .bind(row["id"].as_i64().unwrap())
        .bind(row["account_id"].as_i64().unwrap())
        .bind(row["text"].as_str().unwrap())
        .bind(row["visibility"].as_i64().unwrap() as i32)
        .bind(row["reply"].as_bool().unwrap())
        .bind(row["in_reply_to_account_id"].as_i64())
        .bind(row["reblog_of_id"].as_i64())
        .bind(attachments)
        .bind(
            chrono::DateTime::parse_from_rfc3339(row["created_at"].as_str().unwrap())
                .unwrap()
                .naive_utc(),
        )
        .bind(
            chrono::DateTime::parse_from_rfc3339(row["updated_at"].as_str().unwrap())
                .unwrap()
                .naive_utc(),
        )
        .execute(&pool)
        .await
        .unwrap();
    }

    for (table, rows) in [
        ("follows", &seed["follows"]),
        ("blocks", &seed["blocks"]),
        ("mutes", &seed["mutes"]),
    ] {
        for row in rows.as_array().unwrap() {
            let sql = format!(
                "INSERT INTO {table} (account_id, target_account_id, created_at, updated_at)
                 VALUES ($1, $2, NOW(), NOW())"
            );
            sqlx::query(sqlx::AssertSqlSafe(&*sql))
                .bind(row[0].as_i64().unwrap())
                .bind(row[1].as_i64().unwrap())
                .execute(&pool)
                .await
                .unwrap();
        }
    }
    for row in seed["domain_blocks"].as_array().unwrap() {
        sqlx::query(
            "INSERT INTO account_domain_blocks (account_id, domain, created_at, updated_at)
             VALUES ($1, $2, NOW(), NOW())",
        )
        .bind(row[0].as_i64().unwrap())
        .bind(row[1].as_str().unwrap())
        .execute(&pool)
        .await
        .unwrap();
    }
    for row in seed["mentions"].as_array().unwrap() {
        sqlx::query(
            "INSERT INTO mentions (status_id, account_id, created_at, updated_at)
             VALUES ($1, $2, NOW(), NOW())",
        )
        .bind(row[0].as_i64().unwrap())
        .bind(row[1].as_i64().unwrap())
        .execute(&pool)
        .await
        .unwrap();
    }
    for row in seed["media"].as_array().unwrap() {
        sqlx::query(
            "INSERT INTO media_attachments (id, account_id, status_id, created_at, updated_at)
             VALUES ($1, $2, $3, NOW(), NOW())",
        )
        .bind(row[0].as_i64().unwrap())
        .bind(row[1].as_i64().unwrap())
        .bind(row[2].as_i64().unwrap())
        .execute(&pool)
        .await
        .unwrap();
    }
    for row in seed["pins"].as_array().unwrap() {
        sqlx::query(
            "INSERT INTO status_pins (account_id, status_id, created_at, updated_at)
             VALUES ($1, $2, $3, NOW())",
        )
        .bind(row[0].as_i64().unwrap())
        .bind(row[1].as_i64().unwrap())
        .bind(
            chrono::DateTime::parse_from_rfc3339(row[2].as_str().unwrap())
                .unwrap()
                .naive_utc(),
        )
        .execute(&pool)
        .await
        .unwrap();
    }
    for row in seed["tags"].as_array().unwrap() {
        sqlx::query(
            "INSERT INTO tags (id, name, created_at, updated_at) VALUES ($1,$2,NOW(),NOW())",
        )
        .bind(row[0].as_i64().unwrap())
        .bind(row[1].as_str().unwrap())
        .execute(&pool)
        .await
        .unwrap();
    }
    for row in seed["status_tags"].as_array().unwrap() {
        sqlx::query("INSERT INTO statuses_tags (status_id, tag_id) VALUES ($1,$2)")
            .bind(row[0].as_i64().unwrap())
            .bind(row[1].as_i64().unwrap())
            .execute(&pool)
            .await
            .unwrap();
    }

    for case in data["scope_results"].as_array().unwrap() {
        let values = case["params"].as_object().unwrap();
        let get = |key: &str| values.get(key).and_then(Value::as_str);
        let params = Params {
            pinned: get("pinned"),
            tagged: get("tagged"),
            only_media: get("only_media"),
            exclude_replies: get("exclude_replies"),
            exclude_reblogs: get("exclude_reblogs"),
            exclude_direct: get("exclude_direct"),
        };
        let actual = results(
            &pool,
            case["account_id"].as_i64().unwrap(),
            case["viewer_id"].as_i64(),
            params,
        )
        .await
        .unwrap();
        let expected: Vec<i64> = case["ids"]
            .as_array()
            .unwrap()
            .iter()
            .map(|id| id.as_i64().unwrap())
            .collect();
        assert_eq!(actual, expected, "{}", case["label"]);
    }

    for case in data["admin_scope_results"].as_array().unwrap() {
        let actual = results_for(
            &pool,
            case["account_id"].as_i64().unwrap(),
            case["viewer_id"].as_i64(),
            Params::default(),
            Audience::Admin,
        )
        .await
        .unwrap();
        let expected: Vec<i64> = case["ids"]
            .as_array()
            .unwrap()
            .iter()
            .map(|id| id.as_i64().unwrap())
            .collect();
        assert_eq!(actual, expected, "{}", case["label"]);
    }

    sqlx::query("DELETE FROM media_attachments WHERE id = ANY($1)")
        .bind(&media_ids)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM accounts WHERE id = ANY($1)")
        .bind(&account_ids)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM tags WHERE id = ANY($1)")
        .bind(&tag_ids)
        .execute(&pool)
        .await
        .unwrap();
}
