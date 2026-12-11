use mastodon_streaming::channels::{can_view_all_feeds, FeedKind, PERMISSION_VIEW_FEEDS};
use mastodon_streaming::errors::StreamingError;
use mastodon_streaming::filters::build_cached_filters;
use mastodon_streaming::queries::*;
use sqlx::{Connection, PgConnection};

const DEFAULT_URL: &str = "postgresql://localhost/mastodon_test";

async fn connect() -> Option<PgConnection> {
    let url = std::env::var("TEST_DATABASE_URL").unwrap_or_else(|_| DEFAULT_URL.to_string());
    PgConnection::connect(&url).await.ok()
}

/// Runs one setup statement whose parameters are all ids.
async fn run(conn: &mut PgConnection, sql: &'static str, ids: &[i64]) {
    let mut query = sqlx::query(sql);
    for id in ids {
        query = query.bind(*id);
    }
    query.execute(conn).await.expect(sql);
}

macro_rules! db {
    () => {
        match connect().await {
            Some(client) => client,
            None => {
                eprintln!("skipping: no test database reachable");
                return;
            }
        }
    };
}

const ACCOUNT_ID: i64 = 900_001;
const OTHER_ACCOUNT_ID: i64 = 900_002;
const REMOTE_ACCOUNT_ID: i64 = 900_003;
const USER_ID: i64 = 900_010;
const ROLE_ID: i64 = 900_020;
const TOKEN_ID: i64 = 900_030;
const LIST_ID: i64 = 900_040;
const FILTER_ID: i64 = 900_050;

async fn seed(tx: &mut PgConnection, scopes: &str, chosen_languages: Option<Vec<String>>) {
    run(
        tx,
        "INSERT INTO accounts (id, username, domain, created_at, updated_at)
         VALUES (900001, 'alice', NULL, NOW(), NOW()),
                (900002, 'bob', NULL, NOW(), NOW()),
                (900003, 'carol', 'remote.example', NOW(), NOW())",
        &[],
    )
    .await;

    sqlx::query(
        "INSERT INTO users (id, account_id, email, chosen_languages, disabled, created_at, updated_at)
         VALUES ($1, $2, 'alice@example.com', $3, FALSE, NOW(), NOW())",
    )
    .bind(USER_ID)
    .bind(ACCOUNT_ID)
    .bind(chosen_languages)
    .execute(&mut *tx)
    .await
    .expect("insert user");

    sqlx::query(
        "INSERT INTO oauth_access_tokens (id, token, resource_owner_id, scopes, created_at)
         VALUES ($1, 'test-token', $2, $3, NOW())",
    )
    .bind(TOKEN_ID)
    .bind(USER_ID)
    .bind(scopes)
    .execute(&mut *tx)
    .await
    .expect("insert token");
}

#[tokio::test]
async fn resolves_an_account_from_a_valid_token() {
    let mut client = db!();
    let mut tx = client.begin().await.unwrap();
    seed(&mut tx, "read write", Some(vec!["en".into(), "fr".into()])).await;

    let account = account_from_token(&mut *tx, "test-token").await.unwrap();

    assert_eq!(account.access_token_id, TOKEN_ID.to_string());
    assert_eq!(account.account_id, ACCOUNT_ID.to_string());
    assert_eq!(account.scopes, vec!["read", "write"]);
    assert_eq!(
        account.chosen_languages,
        Some(vec!["en".to_string(), "fr".to_string()])
    );
    assert_eq!(account.permissions, 0);

    tx.rollback().await.unwrap();
}

#[tokio::test]
async fn rejects_an_unknown_token() {
    let mut client = db!();
    let mut tx = client.begin().await.unwrap();
    seed(&mut tx, "read", None).await;

    let err = account_from_token(&mut *tx, "nope").await.unwrap_err();
    assert_eq!(
        err,
        StreamingError::Authentication("Invalid access token".to_string())
    );

    tx.rollback().await.unwrap();
}

#[tokio::test]
async fn rejects_revoked_disabled_and_suspended() {
    let mut client = db!();

    let mut tx = client.begin().await.unwrap();
    seed(&mut tx, "read", None).await;
    run(
        &mut tx,
        "UPDATE oauth_access_tokens SET revoked_at = NOW() WHERE id = $1",
        &[TOKEN_ID],
    )
    .await;
    assert!(account_from_token(&mut *tx, "test-token").await.is_err());
    tx.rollback().await.unwrap();

    let mut tx = client.begin().await.unwrap();
    seed(&mut tx, "read", None).await;
    run(
        &mut tx,
        "UPDATE users SET disabled = TRUE WHERE id = $1",
        &[USER_ID],
    )
    .await;
    assert!(account_from_token(&mut *tx, "test-token").await.is_err());
    tx.rollback().await.unwrap();

    let mut tx = client.begin().await.unwrap();
    seed(&mut tx, "read", None).await;
    run(
        &mut tx,
        "UPDATE accounts SET suspended_at = NOW() WHERE id = $1",
        &[ACCOUNT_ID],
    )
    .await;
    assert!(account_from_token(&mut *tx, "test-token").await.is_err());
    tx.rollback().await.unwrap();
}

#[tokio::test]
async fn reads_permissions_from_the_user_role() {
    let mut client = db!();
    let mut tx = client.begin().await.unwrap();
    seed(&mut tx, "read", None).await;

    let permissions = PERMISSION_VIEW_FEEDS as i64;
    run(
        &mut tx,
        "INSERT INTO user_roles (id, name, permissions, created_at, updated_at)
         VALUES ($1, 'Feeds', $2, NOW(), NOW())",
        &[ROLE_ID, permissions],
    )
    .await;
    run(
        &mut tx,
        "UPDATE users SET role_id = $1 WHERE id = $2",
        &[ROLE_ID, USER_ID],
    )
    .await;

    let account = account_from_token(&mut *tx, "test-token").await.unwrap();
    assert_eq!(account.permissions, PERMISSION_VIEW_FEEDS);
    assert!(can_view_all_feeds(account.permissions));

    tx.rollback().await.unwrap();
}

#[tokio::test]
async fn null_chosen_languages_disables_language_filtering() {
    let mut client = db!();
    let mut tx = client.begin().await.unwrap();
    seed(&mut tx, "read", None).await;

    let account = account_from_token(&mut *tx, "test-token").await.unwrap();
    assert_eq!(account.chosen_languages, None);

    tx.rollback().await.unwrap();
}

#[tokio::test]
async fn authorizes_only_the_owners_lists() {
    let mut client = db!();
    let mut tx = client.begin().await.unwrap();
    seed(&mut tx, "read", None).await;

    run(
        &mut tx,
        "INSERT INTO lists (id, account_id, title, created_at, updated_at)
         VALUES ($1, $2, 'My list', NOW(), NOW())",
        &[LIST_ID, ACCOUNT_ID],
    )
    .await;

    assert!(authorize_list_access(&mut *tx, LIST_ID, ACCOUNT_ID)
        .await
        .is_ok());

    let err = authorize_list_access(&mut *tx, LIST_ID, OTHER_ACCOUNT_ID)
        .await
        .unwrap_err();
    assert_eq!(
        err,
        StreamingError::Authentication("List not found".to_string())
    );

    assert!(authorize_list_access(&mut *tx, 999_999, ACCOUNT_ID)
        .await
        .is_err());

    tx.rollback().await.unwrap();
}

#[tokio::test]
async fn feed_access_defaults_to_enabled_when_unset() {
    let mut client = db!();
    let mut tx = client.begin().await.unwrap();

    run(
        &mut tx,
        "DELETE FROM settings WHERE var LIKE '%_feed_access'",
        &[],
    )
    .await;

    let access = feed_access_settings(&mut *tx, FeedKind::Public)
        .await
        .unwrap();
    assert!(access.local_access);
    assert!(access.remote_access);

    tx.rollback().await.unwrap();
}

#[tokio::test]
async fn feed_access_honours_the_disabled_marker() {
    let mut client = db!();
    let mut tx = client.begin().await.unwrap();

    run(
        &mut tx,
        "DELETE FROM settings WHERE var LIKE '%_feed_access'",
        &[],
    )
    .await;
    run(
        &mut tx,
        "INSERT INTO settings (var, value, created_at, updated_at)
         VALUES ('local_live_feed_access', '--- disabled\n', NOW(), NOW()),
                ('remote_live_feed_access', '--- enabled\n', NOW(), NOW())",
        &[],
    )
    .await;

    let access = feed_access_settings(&mut *tx, FeedKind::Public)
        .await
        .unwrap();
    assert!(!access.local_access);
    assert!(access.remote_access);

    let access = feed_access_settings(&mut *tx, FeedKind::Hashtag)
        .await
        .unwrap();
    assert!(access.local_access);
    assert!(access.remote_access);

    tx.rollback().await.unwrap();
}

#[tokio::test]
async fn detects_blocks_in_both_directions() {
    let mut client = db!();
    let mut tx = client.begin().await.unwrap();
    seed(&mut tx, "read", None).await;

    assert!(
        !is_blocked_or_muted(&mut *tx, ACCOUNT_ID, OTHER_ACCOUNT_ID, &[OTHER_ACCOUNT_ID])
            .await
            .unwrap()
    );

    run(
        &mut tx,
        "INSERT INTO blocks (account_id, target_account_id, created_at, updated_at)
         VALUES ($1, $2, NOW(), NOW())",
        &[ACCOUNT_ID, OTHER_ACCOUNT_ID],
    )
    .await;
    assert!(
        is_blocked_or_muted(&mut *tx, ACCOUNT_ID, OTHER_ACCOUNT_ID, &[OTHER_ACCOUNT_ID])
            .await
            .unwrap()
    );

    tx.rollback().await.unwrap();

    let mut tx = client.begin().await.unwrap();
    seed(&mut tx, "read", None).await;
    run(
        &mut tx,
        "INSERT INTO blocks (account_id, target_account_id, created_at, updated_at)
         VALUES ($1, $2, NOW(), NOW())",
        &[OTHER_ACCOUNT_ID, ACCOUNT_ID],
    )
    .await;
    assert!(
        is_blocked_or_muted(&mut *tx, ACCOUNT_ID, OTHER_ACCOUNT_ID, &[OTHER_ACCOUNT_ID])
            .await
            .unwrap()
    );

    tx.rollback().await.unwrap();
}

#[tokio::test]
async fn detects_mutes_and_mentioned_accounts() {
    let mut client = db!();
    let mut tx = client.begin().await.unwrap();
    seed(&mut tx, "read", None).await;

    run(
        &mut tx,
        "INSERT INTO mutes (account_id, target_account_id, created_at, updated_at)
         VALUES ($1, $2, NOW(), NOW())",
        &[ACCOUNT_ID, REMOTE_ACCOUNT_ID],
    )
    .await;

    assert!(is_blocked_or_muted(
        &mut *tx,
        ACCOUNT_ID,
        OTHER_ACCOUNT_ID,
        &[OTHER_ACCOUNT_ID, REMOTE_ACCOUNT_ID]
    )
    .await
    .unwrap());

    tx.rollback().await.unwrap();
}

#[tokio::test]
async fn detects_domain_blocks() {
    let mut client = db!();
    let mut tx = client.begin().await.unwrap();
    seed(&mut tx, "read", None).await;

    assert!(!is_domain_blocked(&mut *tx, ACCOUNT_ID, "remote.example")
        .await
        .unwrap());

    run(
        &mut tx,
        "INSERT INTO account_domain_blocks (account_id, domain, created_at, updated_at)
         VALUES ($1, 'remote.example', NOW(), NOW())",
        &[ACCOUNT_ID],
    )
    .await;

    assert!(is_domain_blocked(&mut *tx, ACCOUNT_ID, "remote.example")
        .await
        .unwrap());
    assert!(!is_domain_blocked(&mut *tx, ACCOUNT_ID, "other.example")
        .await
        .unwrap());

    tx.rollback().await.unwrap();
}

#[tokio::test]
async fn loads_custom_filters_and_builds_their_regexes() {
    let mut client = db!();
    let mut tx = client.begin().await.unwrap();
    seed(&mut tx, "read", None).await;

    run(&mut tx, "INSERT INTO custom_filters (id, account_id, phrase, context, action, created_at, updated_at)
         VALUES ($1, $2, 'Spoilers', ARRAY['home','public'], 1, NOW(), NOW())", &[FILTER_ID, ACCOUNT_ID]).await;
    run(&mut tx, "INSERT INTO custom_filter_keywords (custom_filter_id, keyword, whole_word, created_at, updated_at)
         VALUES ($1, 'spoiler', TRUE, NOW(), NOW()), ($1, 'ending', FALSE, NOW(), NOW())", &[FILTER_ID]).await;

    let rows = custom_filters(&mut *tx, ACCOUNT_ID).await.unwrap();
    assert_eq!(rows.len(), 2, "one row per keyword");
    assert_eq!(rows[0].title, "Spoilers");
    assert_eq!(rows[0].context, vec!["home", "public"]);
    assert_eq!(rows[0].filter_action, 1);

    let cache = build_cached_filters(&rows);
    assert_eq!(cache.values().count(), 1, "keywords group into one filter");
    let cached = cache.values().next().unwrap();
    assert_eq!(cached.filter.filter_action, Some("hide"));
    assert_eq!(
        cached.matchers,
        vec![
            mastodon_core::custom_filter::Keyword::new("spoiler", true),
            mastodon_core::custom_filter::Keyword::new("ending", false),
        ]
    );

    tx.rollback().await.unwrap();
}

#[tokio::test]
async fn excludes_expired_filters() {
    let mut client = db!();
    let mut tx = client.begin().await.unwrap();
    seed(&mut tx, "read", None).await;

    run(&mut tx, "INSERT INTO custom_filters (id, account_id, phrase, context, action, expires_at, created_at, updated_at)
         VALUES ($1, $2, 'Old', ARRAY['home'], 0, NOW() - INTERVAL '1 hour', NOW(), NOW())", &[FILTER_ID, ACCOUNT_ID]).await;
    run(&mut tx, "INSERT INTO custom_filter_keywords (custom_filter_id, keyword, whole_word, created_at, updated_at)
         VALUES ($1, 'stale', FALSE, NOW(), NOW())", &[FILTER_ID]).await;

    let rows = custom_filters(&mut *tx, ACCOUNT_ID).await.unwrap();
    assert!(rows.is_empty());

    tx.rollback().await.unwrap();
}

#[tokio::test]
async fn filters_are_scoped_to_their_account() {
    let mut client = db!();
    let mut tx = client.begin().await.unwrap();
    seed(&mut tx, "read", None).await;

    run(&mut tx, "INSERT INTO custom_filters (id, account_id, phrase, context, action, created_at, updated_at)
         VALUES ($1, $2, 'Theirs', ARRAY['home'], 0, NOW(), NOW())", &[FILTER_ID, OTHER_ACCOUNT_ID]).await;
    run(&mut tx, "INSERT INTO custom_filter_keywords (custom_filter_id, keyword, whole_word, created_at, updated_at)
         VALUES ($1, 'private', FALSE, NOW(), NOW())", &[FILTER_ID]).await;

    assert!(custom_filters(&mut *tx, ACCOUNT_ID)
        .await
        .unwrap()
        .is_empty());
    assert_eq!(
        custom_filters(&mut *tx, OTHER_ACCOUNT_ID)
            .await
            .unwrap()
            .len(),
        1
    );

    tx.rollback().await.unwrap();
}
