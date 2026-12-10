use std::time::Duration;

use mastodon::app::lib::activitypub_tag_manager::Uris;
use mastodon::config::Routes;
use mastodon::models::export::Export;
use sqlx::postgres::PgPoolOptions;

const OWNER_ID: i64 = 9_659_001;
const LOCAL_ID: i64 = 9_659_002;
const REMOTE_ID: i64 = 9_659_003;
const AUTHOR_ID: i64 = 9_659_004;
const STATUS_ID: i64 = 9_659_005;
const DELETED_STATUS_ID: i64 = 9_659_006;
const FILTER_ID: i64 = 9_659_007;
const LIST_ID: i64 = 9_659_008;

#[tokio::test]
async fn export_matches_account_relations_and_wire_formats() {
    let database_url = std::env::var("TEST_DATABASE_URL")
        .unwrap_or_else(|_| "postgresql://localhost/mastodon_test".to_owned());
    let Ok(pool) = PgPoolOptions::new()
        .acquire_timeout(Duration::from_secs(2))
        .connect(&database_url)
        .await
    else {
        eprintln!("skipping: PostgreSQL unavailable");
        return;
    };

    sqlx::query("DELETE FROM accounts WHERE id = ANY($1)")
        .bind([OWNER_ID, LOCAL_ID, REMOTE_ID, AUTHOR_ID])
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO accounts (id, username, domain, uri, created_at, updated_at) VALUES \
         ($1, 'owner', NULL, NULL, now(), now()), \
         ($2, 'local', NULL, NULL, now(), now()), \
         ($3, 'remote', 'remote.example', 'https://remote.example/users/remote', now(), now()), \
         ($4, 'author', NULL, NULL, now(), now())",
    )
    .bind(OWNER_ID)
    .bind(LOCAL_ID)
    .bind(REMOTE_ID)
    .bind(AUTHOR_ID)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO blocks (id, account_id, target_account_id, created_at, updated_at) VALUES \
         ($1, $2, $3, now(), now()), ($4, $2, $5, now(), now())",
    )
    .bind(9_659_010_i64)
    .bind(OWNER_ID)
    .bind(LOCAL_ID)
    .bind(9_659_011_i64)
    .bind(REMOTE_ID)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO mutes \
         (id, account_id, target_account_id, hide_notifications, created_at, updated_at) VALUES \
         ($1, $2, $3, false, now(), now()), ($4, $2, $5, true, now(), now())",
    )
    .bind(9_659_012_i64)
    .bind(OWNER_ID)
    .bind(LOCAL_ID)
    .bind(9_659_013_i64)
    .bind(REMOTE_ID)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO follows \
         (id, account_id, target_account_id, show_reblogs, notify, languages, created_at, updated_at) VALUES \
         ($1, $2, $3, false, true, ARRAY['en','fr'], now(), now())",
    )
    .bind(9_659_014_i64)
    .bind(OWNER_ID)
    .bind(REMOTE_ID)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO lists (id, account_id, title, created_at, updated_at) \
         VALUES ($1, $2, 'Friends, close', now(), now())",
    )
    .bind(LIST_ID)
    .bind(OWNER_ID)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO list_accounts (id, list_id, account_id) VALUES ($1, $2, $3)")
        .bind(9_659_015_i64)
        .bind(LIST_ID)
        .bind(REMOTE_ID)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO account_domain_blocks (id, account_id, domain, created_at, updated_at) \
         VALUES ($1, $2, 'blocked.example', now(), now())",
    )
    .bind(9_659_016_i64)
    .bind(OWNER_ID)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO statuses \
         (id, account_id, text, local, deleted_at, created_at, updated_at) VALUES \
         ($1, $2, '', true, NULL, now(), now()), \
         ($3, $2, '', true, now(), now(), now())",
    )
    .bind(STATUS_ID)
    .bind(AUTHOR_ID)
    .bind(DELETED_STATUS_ID)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO bookmarks (id, account_id, status_id, created_at, updated_at) VALUES \
         ($1, $2, $3, now(), now()), ($4, $2, $5, now(), now())",
    )
    .bind(9_659_017_i64)
    .bind(OWNER_ID)
    .bind(STATUS_ID)
    .bind(9_659_018_i64)
    .bind(DELETED_STATUS_ID)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO custom_filters \
         (id, account_id, phrase, context, action, created_at, updated_at) \
         VALUES ($1, $2, 'alpha', ARRAY['home'], 1, now(), now())",
    )
    .bind(FILTER_ID)
    .bind(OWNER_ID)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO custom_filter_keywords \
         (id, custom_filter_id, keyword, whole_word, created_at, updated_at) \
         VALUES ($1, $2, 'comma,quote\"', false, now(), now())",
    )
    .bind(9_659_019_i64)
    .bind(FILTER_ID)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO custom_filter_statuses \
         (id, custom_filter_id, status_id, created_at, updated_at) \
         VALUES ($1, $2, $3, now(), now())",
    )
    .bind(9_659_020_i64)
    .bind(FILTER_ID)
    .bind(STATUS_ID)
    .execute(&pool)
    .await
    .unwrap();

    let export = Export::new(OWNER_ID, "local.example");
    let uris = Uris::new(Routes::new("web.example", true));
    assert_eq!(
        export.to_blocked_accounts_csv(&pool).await.unwrap(),
        "remote@remote.example\nlocal@local.example\n"
    );
    assert_eq!(
        export.to_muted_accounts_csv(&pool).await.unwrap(),
        "Account address,Hide notifications\nremote@remote.example,true\nlocal@local.example,false\n"
    );
    assert_eq!(
        export.to_following_accounts_csv(&pool).await.unwrap(),
        "Account address,Show boosts,Notify on new posts,Languages\nremote@remote.example,false,true,\"en, fr\"\n"
    );
    assert_eq!(
        export.to_lists_csv(&pool).await.unwrap(),
        "\"Friends, close\",remote@remote.example\n"
    );
    assert_eq!(
        export.to_blocked_domains_csv(&pool).await.unwrap(),
        "blocked.example\n"
    );
    let bookmarks = export.to_bookmarks_csv(&pool, &uris).await.unwrap();
    assert_eq!(bookmarks.lines().count(), 1);
    assert!(bookmarks.contains(&STATUS_ID.to_string()));
    assert!(!bookmarks.contains(&DELETED_STATUS_ID.to_string()));
    let filters: serde_json::Value =
        serde_json::from_str(&export.to_custom_filters_json(&pool, &uris).await.unwrap()).unwrap();
    assert_eq!(filters["custom_filters"][0]["title"], "alpha");
    assert_eq!(filters["custom_filters"][0]["action"], "hide");
    assert_eq!(
        filters["custom_filters"][0]["keywords_attributes"][0],
        serde_json::json!({ "keyword": "comma,quote\"", "whole_word": false })
    );
    assert!(filters["custom_filters"][0]["statuses"][0]
        .as_str()
        .unwrap()
        .contains(&STATUS_ID.to_string()));

    sqlx::query("DELETE FROM accounts WHERE id = ANY($1)")
        .bind([OWNER_ID, LOCAL_ID, REMOTE_ID, AUTHOR_ID])
        .execute(&pool)
        .await
        .unwrap();
}
