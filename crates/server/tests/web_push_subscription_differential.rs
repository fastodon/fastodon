use crate::support::corpus::boolean;
use chrono::{DateTime, Duration as ChronoDuration, NaiveDate, Utc};
use mastodon::app::lib::validation_error_formatter::ToEntry;
use mastodon::error::AppError;
use mastodon::models::web_push_subscription::{
    alert_enabled, policy_allows, pushable, unsubscribe_token_id, validation_errors,
    NewWebPushSubscription, ValidationError, WebPushSubscription, UNSUBSCRIBE_TTL,
};
use serde_json::Value;
use sqlx::PgPool;

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/");

fn rows() -> Vec<Vec<String>> {
    crate::support::corpus::tsv(&format!("{FIXTURES}web_push_subscription.tsv"))
        .into_iter()
        .skip(1)
        .collect()
}

fn named_rows(name: &str) -> Vec<Vec<String>> {
    let path = format!("{FIXTURES}{name}");
    let body = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{path}: {error} — regenerate the fixture"));
    body.lines()
        .filter(|line| !line.is_empty())
        .skip(1)
        .map(|line| line.split('\t').map(str::to_owned).collect())
        .collect()
}

fn expected(value_cell: &str, crashed_cell: &str) -> bool {
    if boolean(crashed_cell) {
        assert_eq!(
            value_cell, "CRASH",
            "crashed row should carry the CRASH sentinel"
        );
        false
    } else {
        boolean(value_cell)
    }
}

#[test]
fn pushable_and_its_helpers_match_ruby() {
    let corpus = rows();
    assert!(corpus.len() > 250, "corpus shrank to {}", corpus.len());

    let mut saw_policy_true = false;
    let mut saw_policy_false = false;
    let mut saw_alert_true = false;
    let mut saw_alert_false = false;
    let mut saw_pushable_true = false;
    let mut saw_pushable_false = false;
    let mut saw_policy_crash = false;
    let mut saw_alert_crash = false;
    let mut saw_pushable_crash = false;

    for row in &corpus {
        let data_cell = &row[0];
        let notification_type = &row[1];
        let account_follows_from = boolean(&row[2]);
        let from_follows_account = boolean(&row[3]);
        let (policy_cell, policy_crashed_cell) = (&row[4], &row[5]);
        let (alert_cell, alert_crashed_cell) = (&row[6], &row[7]);
        let (pushable_cell, pushable_crashed_cell) = (&row[8], &row[9]);

        let data: Option<Value> = if data_cell == "<nil>" {
            None
        } else {
            Some(serde_json::from_str(data_cell).unwrap_or_else(|error| {
                panic!("{data_cell:?} is not valid JSON in the fixture: {error}")
            }))
        };
        let data_ref = data.as_ref();

        let expected_policy = expected(policy_cell, policy_crashed_cell);
        let expected_alert = expected(alert_cell, alert_crashed_cell);
        let expected_pushable = expected(pushable_cell, pushable_crashed_cell);

        assert_eq!(
            policy_allows(data_ref, account_follows_from, from_follows_account),
            expected_policy,
            "policy_allows(data={data_cell:?}, account_follows_from={account_follows_from}, from_follows_account={from_follows_account})"
        );
        assert_eq!(
            alert_enabled(data_ref, notification_type),
            expected_alert,
            "alert_enabled(data={data_cell:?}, notification_type={notification_type:?})"
        );
        assert_eq!(
            pushable(data_ref, notification_type, account_follows_from, from_follows_account),
            expected_pushable,
            "pushable(data={data_cell:?}, notification_type={notification_type:?}, account_follows_from={account_follows_from}, from_follows_account={from_follows_account})"
        );

        if expected_policy {
            saw_policy_true = true;
        } else {
            saw_policy_false = true;
        }
        if expected_alert {
            saw_alert_true = true;
        } else {
            saw_alert_false = true;
        }
        if expected_pushable {
            saw_pushable_true = true;
        } else {
            saw_pushable_false = true;
        }
        if boolean(policy_crashed_cell) {
            saw_policy_crash = true;
        }
        if boolean(alert_crashed_cell) {
            saw_alert_crash = true;
        }
        if boolean(pushable_crashed_cell) {
            saw_pushable_crash = true;
        }
    }

    assert!(saw_policy_true, "no row had policy_allows == true");
    assert!(saw_policy_false, "no row had policy_allows == false");
    assert!(saw_alert_true, "no row had alert_enabled == true");
    assert!(saw_alert_false, "no row had alert_enabled == false");
    assert!(saw_pushable_true, "no row had pushable == true");
    assert!(saw_pushable_false, "no row had pushable == false");
    assert!(
        saw_policy_crash,
        "no row exercised the policy_allows crash path"
    );
    assert!(
        saw_alert_crash,
        "no row exercised the alert_enabled crash path"
    );
    assert!(
        saw_pushable_crash,
        "no row exercised the pushable crash path"
    );
}

#[test]
fn unknown_policy_string_disallows_explicitly() {
    let data: Value = serde_json::from_str(r#"{"policy":"garbage"}"#).unwrap();
    assert!(!policy_allows(Some(&data), true, true));
}

#[test]
fn nil_data_allows_by_policy_but_pushable_is_false() {
    assert!(policy_allows(None, false, false));
    assert!(!alert_enabled(None, "mention"));
    assert!(!pushable(None, "mention", true, true));
}

#[test]
fn validations_match_the_real_validators_and_fix_the_infinity_crash() {
    let rows = named_rows("web_push_subscription_validation.tsv");
    assert_eq!(rows.len(), 9, "validation fixture drifted");

    for row in rows {
        let endpoint = (row[1] != "<nil>").then_some(row[1].as_str());
        let key_p256dh = (row[2] != "<nil>").then_some(row[2].as_str());
        let key_auth = (row[3] != "<nil>").then_some(row[3].as_str());
        let actual = validation_errors(endpoint, key_p256dh, key_auth);
        let actual_messages: Vec<String> = actual.iter().map(|error| error.message()).collect();

        if row[4] == "ok" {
            let expected: Vec<String> = serde_json::from_str(&row[6]).unwrap();
            assert_eq!(
                actual_messages,
                expected.iter().map(String::as_str).collect::<Vec<_>>(),
                "validation row {}",
                row[0]
            );
            assert_eq!(
                actual.is_empty(),
                boolean(&row[5]),
                "validation row {}",
                row[0]
            );
        } else {
            assert_eq!(row[0], "point_at_infinity");
            assert_eq!(row[4], "CRASH:OpenSSL::PKey::PKeyError");
            assert_eq!(actual, vec![ValidationError::InvalidKey]);
        }
    }
}

#[test]
fn unsubscribe_tokens_match_active_record_token_for() {
    let rows = named_rows("web_push_subscription_token.tsv");
    assert_eq!(rows.len(), 1, "token fixture drifted");
    let row = &rows[0];
    let id: i64 = row[1].parse().unwrap();
    let expiry = DateTime::parse_from_rfc3339(&row[2])
        .unwrap()
        .with_timezone(&Utc);
    let created_at = expiry - UNSUBSCRIBE_TTL;
    let subscription = WebPushSubscription {
        id,
        data: None,
        endpoint: "https://example.test/push".to_owned(),
        key_auth: "auth".to_owned(),
        key_p256dh: "p256dh".to_owned(),
        standard: false,
        created_at: NaiveDate::from_ymd_opt(2030, 1, 1)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap(),
        updated_at: NaiveDate::from_ymd_opt(2030, 1, 1)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap(),
        access_token_id: 1,
        user_id: 1,
    };

    assert_eq!(
        subscription.generate_unsubscribe_token_at(&row[0], created_at),
        row[3]
    );
    assert_eq!(
        unsubscribe_token_id(&row[0], &row[3], expiry - ChronoDuration::milliseconds(1)),
        Some(id)
    );
    assert_eq!(unsubscribe_token_id(&row[0], &row[3], expiry), None);
    assert_eq!(
        unsubscribe_token_id("wrong secret", &row[3], created_at),
        None
    );
    assert_eq!(
        unsubscribe_token_id(&row[0], &format!("{}x", row[3]), created_at),
        None
    );
}

const APPLICATION_ID: i64 = 9_620_001;
const RECIPIENT_ACCOUNT_ID: i64 = 9_620_002;
const SENDER_ACCOUNT_ID: i64 = 9_620_003;
const USER_ID: i64 = 9_620_004;
const ACTIVE_TOKEN_ID: i64 = 9_620_011;
const REVOKED_TOKEN_ID: i64 = 9_620_012;
const FOLLOWED_SUBSCRIPTION_ID: i64 = 9_620_021;
const FOLLOWER_SUBSCRIPTION_ID: i64 = 9_620_022;
const REVOKED_SUBSCRIPTION_ID: i64 = 9_620_023;
const RECIPIENT_FOLLOWS_SENDER_ID: i64 = 9_620_031;
const SENDER_FOLLOWS_RECIPIENT_ID: i64 = 9_620_032;
const SESSION_ACTIVATION_ID: i64 = 9_620_041;

async fn cleanup(pool: &PgPool) {
    for id in [SESSION_ACTIVATION_ID] {
        let _ = sqlx::query("DELETE FROM session_activations WHERE id = $1")
            .bind(id)
            .execute(pool)
            .await;
    }
    for id in [
        FOLLOWED_SUBSCRIPTION_ID,
        FOLLOWER_SUBSCRIPTION_ID,
        REVOKED_SUBSCRIPTION_ID,
    ] {
        let _ = sqlx::query("DELETE FROM web_push_subscriptions WHERE id = $1")
            .bind(id)
            .execute(pool)
            .await;
    }
    for id in [RECIPIENT_FOLLOWS_SENDER_ID, SENDER_FOLLOWS_RECIPIENT_ID] {
        let _ = sqlx::query("DELETE FROM follows WHERE id = $1")
            .bind(id)
            .execute(pool)
            .await;
    }
    for id in [ACTIVE_TOKEN_ID, REVOKED_TOKEN_ID] {
        let _ = sqlx::query("DELETE FROM oauth_access_tokens WHERE id = $1")
            .bind(id)
            .execute(pool)
            .await;
    }
    let _ = sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(USER_ID)
        .execute(pool)
        .await;
    for id in [RECIPIENT_ACCOUNT_ID, SENDER_ACCOUNT_ID] {
        let _ = sqlx::query("DELETE FROM accounts WHERE id = $1")
            .bind(id)
            .execute(pool)
            .await;
    }
    let _ = sqlx::query("DELETE FROM oauth_applications WHERE id = $1")
        .bind(APPLICATION_ID)
        .execute(pool)
        .await;
}

async fn seed_parents(pool: &PgPool) {
    sqlx::query(
        "INSERT INTO oauth_applications
            (id, name, uid, secret, redirect_uri, scopes, confidential, superapp)
         VALUES ($1, 'web-push-subscription', 'web-push-subscription-9620001',
                 'web-push-subscription-secret', 'https://callback.example', '', TRUE, FALSE)",
    )
    .bind(APPLICATION_ID)
    .execute(pool)
    .await
    .unwrap();
    for (id, username) in [
        (RECIPIENT_ACCOUNT_ID, "web-push-recipient-9620002"),
        (SENDER_ACCOUNT_ID, "web-push-sender-9620003"),
    ] {
        sqlx::query("INSERT INTO accounts (id, username, created_at, updated_at) VALUES ($1, $2, now(), now())")
            .bind(id)
            .bind(username)
            .execute(pool)
            .await
            .unwrap();
    }
    sqlx::query(
        "INSERT INTO users (id, account_id, email, locale, created_at, updated_at)
         VALUES ($1, $2, 'web-push-subscription-9620004@example.com', 'zh-TW', now(), now())",
    )
    .bind(USER_ID)
    .bind(RECIPIENT_ACCOUNT_ID)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO oauth_access_tokens
            (id, application_id, resource_owner_id, token, scopes, created_at)
         VALUES ($1, $2, $3, 'web-push-active-token', 'read', now())",
    )
    .bind(ACTIVE_TOKEN_ID)
    .bind(APPLICATION_ID)
    .bind(USER_ID)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO oauth_access_tokens
            (id, application_id, resource_owner_id, token, scopes, created_at, revoked_at)
         VALUES ($1, $2, $3, 'web-push-revoked-token', 'read', now(), now())",
    )
    .bind(REVOKED_TOKEN_ID)
    .bind(APPLICATION_ID)
    .bind(USER_ID)
    .execute(pool)
    .await
    .unwrap();
}

fn valid_keys() -> (String, String, String) {
    let row = named_rows("web_push_subscription_validation.tsv")
        .into_iter()
        .find(|row| row[0] == "valid")
        .expect("the generated validation fixture has a valid row");
    (row[1].clone(), row[2].clone(), row[3].clone())
}

fn new_subscription(id: i64, token_id: i64, data: Value, standard: bool) -> NewWebPushSubscription {
    let (endpoint, key_p256dh, key_auth) = valid_keys();
    NewWebPushSubscription {
        id: Some(id),
        data: Some(data),
        endpoint: Some(endpoint),
        key_auth: Some(key_auth),
        key_p256dh: Some(key_p256dh),
        standard,
        access_token_id: Some(token_id),
        user_id: Some(USER_ID),
    }
}

#[tokio::test]
async fn persistence_associations_pushable_and_unsubscribe_scope() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    cleanup(&pool).await;
    seed_parents(&pool).await;

    let followed = WebPushSubscription::create(
        &pool,
        new_subscription(
            FOLLOWED_SUBSCRIPTION_ID,
            ACTIVE_TOKEN_ID,
            serde_json::json!({ "policy": "followed", "alerts": { "mention": true } }),
            true,
        ),
    )
    .await
    .expect("create followed subscription");
    assert_eq!(followed.id, FOLLOWED_SUBSCRIPTION_ID);
    assert!(followed.standard);
    assert_eq!(
        followed.data_value(),
        Some(&serde_json::json!({ "policy": "followed", "alerts": { "mention": true } }))
    );
    assert_eq!(
        WebPushSubscription::find(&pool, followed.id)
            .await
            .unwrap()
            .id,
        followed.id
    );
    assert_eq!(
        followed.locale(&pool).await.unwrap().as_deref(),
        Some("zh-TW")
    );
    assert_eq!(
        followed
            .associated_access_token(&pool)
            .await
            .unwrap()
            .as_deref(),
        Some("web-push-active-token")
    );

    sqlx::query(
        "INSERT INTO session_activations
            (id, user_id, access_token_id, session_id, web_push_subscription_id, created_at, updated_at)
         VALUES ($1, $2, $3, 'web-push-session-9620041', $4, now(), now())",
    )
    .bind(SESSION_ACTIVATION_ID)
    .bind(USER_ID)
    .bind(ACTIVE_TOKEN_ID)
    .bind(FOLLOWED_SUBSCRIPTION_ID)
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(
        followed.session_activation_id(&pool).await.unwrap(),
        Some(SESSION_ACTIVATION_ID)
    );

    assert!(!followed
        .pushable_for_notification(&pool, "mention", RECIPIENT_ACCOUNT_ID, SENDER_ACCOUNT_ID)
        .await
        .unwrap());
    sqlx::query(
        "INSERT INTO follows (id, account_id, target_account_id, created_at, updated_at)
         VALUES ($1, $2, $3, now(), now())",
    )
    .bind(RECIPIENT_FOLLOWS_SENDER_ID)
    .bind(RECIPIENT_ACCOUNT_ID)
    .bind(SENDER_ACCOUNT_ID)
    .execute(&pool)
    .await
    .unwrap();
    assert!(followed
        .pushable_for_notification(&pool, "mention", RECIPIENT_ACCOUNT_ID, SENDER_ACCOUNT_ID)
        .await
        .unwrap());

    let follower = WebPushSubscription::create(
        &pool,
        new_subscription(
            FOLLOWER_SUBSCRIPTION_ID,
            ACTIVE_TOKEN_ID,
            serde_json::json!({ "policy": "follower", "alerts": { "mention": true } }),
            false,
        ),
    )
    .await
    .expect("create follower subscription");
    assert!(!follower
        .pushable_for_notification(&pool, "mention", RECIPIENT_ACCOUNT_ID, SENDER_ACCOUNT_ID)
        .await
        .unwrap());
    sqlx::query(
        "INSERT INTO follows (id, account_id, target_account_id, created_at, updated_at)
         VALUES ($1, $2, $3, now(), now())",
    )
    .bind(SENDER_FOLLOWS_RECIPIENT_ID)
    .bind(SENDER_ACCOUNT_ID)
    .bind(RECIPIENT_ACCOUNT_ID)
    .execute(&pool)
    .await
    .unwrap();
    assert!(follower
        .pushable_for_notification(&pool, "mention", RECIPIENT_ACCOUNT_ID, SENDER_ACCOUNT_ID)
        .await
        .unwrap());

    let updated = followed
        .update_data(
            &pool,
            Some(serde_json::json!({ "policy": "none", "alerts": { "mention": true } })),
        )
        .await
        .unwrap();
    assert!(!updated
        .pushable_for_notification(&pool, "mention", RECIPIENT_ACCOUNT_ID, SENDER_ACCOUNT_ID)
        .await
        .unwrap());

    let secret = "persistence-token-secret";
    let generated = updated.generate_unsubscribe_token(secret);
    assert_eq!(
        WebPushSubscription::find_by_unsubscribe_token(&pool, secret, &generated, Utc::now())
            .await
            .unwrap()
            .map(|subscription| subscription.id),
        Some(FOLLOWED_SUBSCRIPTION_ID)
    );

    WebPushSubscription::create(
        &pool,
        new_subscription(
            REVOKED_SUBSCRIPTION_ID,
            REVOKED_TOKEN_ID,
            serde_json::json!({ "policy": "all", "alerts": { "mention": true } }),
            false,
        ),
    )
    .await
    .expect("create revoked-token subscription");
    assert_eq!(
        WebPushSubscription::unsubscribe_for(&pool, APPLICATION_ID, USER_ID)
            .await
            .unwrap(),
        2
    );
    assert!(matches!(
        WebPushSubscription::find(&pool, FOLLOWED_SUBSCRIPTION_ID).await,
        Err(AppError::NotFound)
    ));
    assert!(matches!(
        WebPushSubscription::find(&pool, FOLLOWER_SUBSCRIPTION_ID).await,
        Err(AppError::NotFound)
    ));
    assert_eq!(
        WebPushSubscription::find(&pool, REVOKED_SUBSCRIPTION_ID)
            .await
            .unwrap()
            .id,
        REVOKED_SUBSCRIPTION_ID
    );

    cleanup(&pool).await;
}
