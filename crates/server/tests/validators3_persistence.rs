use mastodon::app::lib::tag_manager::TagManager;
use mastodon::models::username_block;
use mastodon::validators::{
    disallowed_hashtags, existing_username, unique_username, unreserved_username,
};
use serde_json::Value;
use sqlx::PgPool;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/validators3.json")).expect("valid JSON")
}

static DATABASE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

async fn seed_username_blocks(pool: &PgPool, fixture: &Value) {
    sqlx::query("DELETE FROM username_blocks")
        .execute(pool)
        .await
        .expect("clear username_blocks");

    for row in fixture["username_blocks"].as_array().unwrap() {
        sqlx::query(
            "INSERT INTO username_blocks \
             (username, normalized_username, exact, allow_with_approval, created_at, updated_at) \
             VALUES ($1, $2, $3, $4, now(), now())",
        )
        .bind(row["username"].as_str().unwrap())
        .bind(row["normalized_username"].as_str().unwrap())
        .bind(row["exact"].as_bool().unwrap())
        .bind(row["allow_with_approval"].as_bool().unwrap())
        .execute(pool)
        .await
        .expect("insert username_block");
    }
}

#[tokio::test]
async fn username_block_matches_rails() {
    let _guard = DATABASE.lock().await;
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    let fixture = fixture();
    seed_username_blocks(&pool, &fixture).await;

    for row in fixture["username_blocks"].as_array().unwrap() {
        assert_eq!(
            username_block::normalize(row["username"].as_str().unwrap()),
            row["normalized_username"].as_str().unwrap(),
            "normalize({:?})",
            row["username"]
        );
        assert_eq!(
            if row["exact"].as_bool().unwrap() {
                "equals"
            } else {
                "contains"
            },
            row["comparison"].as_str().unwrap()
        );
    }

    let mut divergences = Vec::new();
    for row in fixture["username_block_matches"].as_array().unwrap() {
        let candidate = row["candidate"].as_str().unwrap();
        assert_eq!(
            username_block::normalize(candidate),
            row["normalized"].as_str().unwrap(),
            "normalize({candidate:?})"
        );

        for (allow_with_approval, key) in [(false, "blocked"), (true, "approval")] {
            let expected = row[key].as_bool().unwrap();
            let actual = username_block::matches(&pool, candidate, allow_with_approval)
                .await
                .expect("matches query");
            if actual != expected {
                divergences.push(format!(
                    "{candidate:?} allow_with_approval={allow_with_approval}: \
                     rails {expected}, port {actual}"
                ));
            }
        }
    }
    assert!(divergences.is_empty(), "{divergences:#?}");

    for row in fixture["username_block_matches"].as_array().unwrap() {
        let candidate = row["candidate"].as_str().unwrap();
        let normalized = username_block::normalize(candidate);
        for allow_with_approval in [false, true] {
            let rows = username_block::matching(&pool, candidate, allow_with_approval)
                .await
                .expect("matching query");
            for stored in &rows {
                assert!(
                    username_block::row_matches(stored, &normalized),
                    "SQL matched {:?} against {candidate:?} but row_matches did not",
                    stored.username
                );
            }
        }
    }
}

#[tokio::test]
async fn unreserved_username_matches_rails() {
    let _guard = DATABASE.lock().await;
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    let fixture = fixture();
    seed_username_blocks(&pool, &fixture).await;

    let mut divergences = Vec::new();
    // PAM is not ported, so only the rows with PAM disabled apply.
    for row in fixture["unreserved_username"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| !row["pam_enabled"].as_bool().unwrap())
    {
        let username = row["username"].as_str().unwrap();
        let expected = row["reserved"].as_bool().unwrap();

        let actual = unreserved_username::is_reserved_db(&pool, Some(username))
            .await
            .expect("is_reserved_db");
        if actual != expected {
            divergences.push(format!("{username:?}: rails {expected}, port {actual}"));
        }

        let blocked = username_block::matches(&pool, username, false)
            .await
            .expect("matches query");
        assert_eq!(
            unreserved_username::is_reserved(Some(username), blocked),
            actual,
            "seam and wired forms disagree for {username:?}"
        );
    }
    assert!(divergences.is_empty(), "{divergences:#?}");
}

async fn seed_accounts(pool: &PgPool, fixture: &Value) -> Vec<i64> {
    clear_accounts(pool, fixture).await;

    let mut ids = Vec::new();
    for row in fixture["accounts"].as_array().unwrap() {
        let username = row["username"].as_str().unwrap();
        let domain = row["domain"].as_str();
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO accounts (username, domain, created_at, updated_at) \
             VALUES ($1, $2, now(), now()) RETURNING id",
        )
        .bind(username)
        .bind(domain)
        .fetch_one(pool)
        .await
        .expect("insert account");
        ids.push(id);
    }
    ids
}

async fn clear_accounts(pool: &PgPool, fixture: &Value) {
    for row in fixture["accounts"].as_array().unwrap() {
        sqlx::query("DELETE FROM accounts WHERE username = $1")
            .bind(row["username"].as_str().unwrap())
            .execute(pool)
            .await
            .expect("clear account");
    }
}

#[tokio::test]
async fn unique_username_matches_rails() {
    let _guard = DATABASE.lock().await;
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    let fixture = fixture();
    let ids = seed_accounts(&pool, &fixture).await;
    let (local_id, remote_id) = (ids[0], ids[1]);

    let mut divergences = Vec::new();
    for row in fixture["unique_username"].as_array().unwrap() {
        let username = row["username"].as_str().unwrap();
        let domain = row["domain"].as_str();
        let expected = row["taken"].as_bool().unwrap();
        let exclude = row["persisted"].as_bool().unwrap().then(|| {
            if row["exclude_is_local"].as_bool().unwrap() {
                local_id
            } else {
                remote_id
            }
        });

        let actual = unique_username::is_taken_db(&pool, Some(username), domain, exclude)
            .await
            .expect("is_taken_db");
        if actual != expected {
            divergences.push(format!(
                "{username:?}@{domain:?} exclude={exclude:?}: rails {expected}, port {actual}"
            ));
        }
        assert_eq!(
            unique_username::is_taken(Some(username), actual),
            actual,
            "the seam form must pass a true scope_exists through"
        );
    }
    clear_accounts(&pool, &fixture).await;
    assert!(divergences.is_empty(), "{divergences:#?}");
}

#[tokio::test]
async fn existing_username_matches_rails() {
    let _guard = DATABASE.lock().await;
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    let fixture = fixture();
    seed_accounts(&pool, &fixture).await;

    let tag_manager = TagManager::new(
        fixture["local_domain"].as_str().unwrap(),
        fixture["web_domain"].as_str().unwrap(),
    );
    let not_found = fixture["existing_username_messages"]["not_found"]
        .as_str()
        .unwrap();
    let multiple_template = fixture["existing_username_messages"]["not_found_multiple"]
        .as_str()
        .unwrap();

    let mut divergences = Vec::new();
    for row in fixture["existing_username_db"].as_array().unwrap() {
        let value = row["value"].as_str().unwrap();
        let multiple = row["multiple"].as_bool().unwrap();
        let expected: Vec<String> = row["errors"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_owned())
            .collect();

        let actual = existing_username::validate_db(&pool, Some(value), &tag_manager, multiple)
            .await
            .expect("validate_db");
        let rendered = match actual {
            None => Vec::new(),
            Some(existing_username::Error::NotFound) => vec![not_found.to_owned()],
            Some(existing_username::Error::NotFoundMultiple(names)) => {
                vec![multiple_template.replace("%{usernames}", &names.join(", "))]
            }
        };
        if rendered != expected {
            divergences.push(format!(
                "{value:?} multiple={multiple}: rails {expected:?}, port {rendered:?}"
            ));
        }
    }
    clear_accounts(&pool, &fixture).await;
    assert!(divergences.is_empty(), "{divergences:#?}");
}

#[tokio::test]
async fn disallowed_hashtags_matches_rails() {
    let _guard = DATABASE.lock().await;
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    let fixture = fixture();

    for row in fixture["tags"].as_array().unwrap() {
        let name = row["name"].as_str().unwrap();
        sqlx::query("DELETE FROM tags WHERE lower(name) = lower($1)")
            .bind(name)
            .execute(&pool)
            .await
            .expect("clear tag");
        sqlx::query(
            "INSERT INTO tags (name, usable, created_at, updated_at) VALUES ($1, $2, now(), now())",
        )
        .bind(name)
        .bind(if row["usable"].as_bool().unwrap() {
            None::<bool>
        } else {
            Some(false)
        })
        .execute(&pool)
        .await
        .expect("insert tag");
    }

    let one = fixture["disallowed_hashtags_messages"]["one"]
        .as_str()
        .unwrap();
    let other = fixture["disallowed_hashtags_messages"]["other"]
        .as_str()
        .unwrap();

    let mut divergences = Vec::new();
    for row in fixture["disallowed_hashtags"].as_array().unwrap() {
        let text = row["text"].as_str().unwrap();
        let local = row["local"].as_bool().unwrap();
        let reblog = row["reblog"].as_bool().unwrap();
        let expected: Vec<String> = row["errors"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_owned())
            .collect();

        let actual = disallowed_hashtags::validate_db(&pool, local, reblog, text)
            .await
            .expect("validate_db");
        let rendered = match actual {
            None => Vec::new(),
            Some(error) => {
                let template = if error.names.len() == 1 { one } else { other };
                vec![template.replace("%{tags}", &error.names.join(", "))]
            }
        };
        if rendered != expected {
            divergences.push(format!(
                "{text:?} local={local} reblog={reblog}: rails {expected:?}, port {rendered:?}"
            ));
        }
    }

    for row in fixture["tags"].as_array().unwrap() {
        sqlx::query("DELETE FROM tags WHERE lower(name) = lower($1)")
            .bind(row["name"].as_str().unwrap())
            .execute(&pool)
            .await
            .expect("clear tag");
    }
    assert!(divergences.is_empty(), "{divergences:#?}");
}
