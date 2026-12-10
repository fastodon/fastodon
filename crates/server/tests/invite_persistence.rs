use chrono::{Duration as ChronoDuration, Utc};
use mastodon::error::AppError;
use mastodon::models::invite::Invite;
use sqlx::PgPool;

const INVITE_NIL: i64 = 9_610_101;
const INVITE_FUTURE: i64 = 9_610_102;
const INVITE_PAST: i64 = 9_610_103;

async fn cleanup(pool: &PgPool, account_id: i64, user_id: i64) {
    let _ = sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(user_id)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id = $1")
        .bind(account_id)
        .execute(pool)
        .await;
}

async fn seed_inviter(pool: &PgPool, account_id: i64, user_id: i64, slug: &str) {
    sqlx::query(
        "INSERT INTO accounts (id, username, created_at, updated_at) VALUES ($1, $2, now(), now())",
    )
    .bind(account_id)
    .bind(format!("invite-persistence-{slug}"))
    .execute(pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO users (id, account_id, email, created_at, updated_at) VALUES ($1, $2, $3, now(), now())")
        .bind(user_id)
        .bind(account_id)
        .bind(format!("invite-persistence-{slug}@example.com"))
        .execute(pool)
        .await
        .unwrap();
}

#[tokio::test]
async fn create_find_and_available_scope() {
    const ACCOUNT_ID: i64 = 9_610_001;
    const USER_ID: i64 = 9_610_002;
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    cleanup(&pool, ACCOUNT_ID, USER_ID).await;
    seed_inviter(&pool, ACCOUNT_ID, USER_ID, "scope").await;

    let invite = Invite::create(&pool, USER_ID, true, Some("a party"), Some(25), Some(3600))
        .await
        .expect("create invite");
    assert_eq!(invite.user_id, USER_ID);
    assert!(invite.autofollow);
    assert_eq!(invite.comment.as_deref(), Some("a party"));
    assert_eq!(invite.max_uses, Some(25));
    assert_eq!(invite.uses, 0);
    assert_eq!(invite.code.chars().count(), 8);
    let expires = invite.expires_at.expect("expires_in set expires_at");
    let expected = Utc::now().naive_utc() + ChronoDuration::seconds(3600);
    assert!((expires - expected).num_seconds().abs() < 60);

    let found = Invite::find_by_code(&pool, &invite.code)
        .await
        .unwrap()
        .expect("found by code");
    assert_eq!(found.id, invite.id);
    assert!(Invite::find_by_code(&pool, "definitely-not-a-code")
        .await
        .unwrap()
        .is_none());

    let endless = Invite::create(&pool, USER_ID, false, None, None, None)
        .await
        .unwrap();
    assert!(endless.expires_at.is_none());
    assert!(endless.comment.is_none());

    let now = Utc::now().naive_utc();
    for (id, expires_at) in [
        (INVITE_NIL, None),
        (INVITE_FUTURE, Some(now + ChronoDuration::hours(1))),
        (INVITE_PAST, Some(now - ChronoDuration::hours(1))),
    ] {
        sqlx::query("INSERT INTO invites (id, user_id, code, uses, expires_at, created_at, updated_at) VALUES ($1, $2, $3, 0, $4, now(), now())")
            .bind(id)
            .bind(USER_ID)
            .bind(format!("scope{id}"))
            .bind(expires_at)
            .execute(&pool)
            .await
            .unwrap();
    }
    let available_ids: Vec<i64> = Invite::available(&pool)
        .await
        .unwrap()
        .into_iter()
        .map(|i| i.id)
        .collect();
    assert!(available_ids.contains(&INVITE_NIL));
    assert!(available_ids.contains(&INVITE_FUTURE));
    assert!(
        !available_ids.contains(&INVITE_PAST),
        "an expired invite is not available"
    );

    let scoped = Invite::for_user(&pool, USER_ID).await.unwrap();
    assert!(scoped.windows(2).all(|pair| pair[0].id > pair[1].id));
    assert!(scoped.iter().any(|item| item.id == invite.id));
    assert!(scoped.iter().any(|item| item.id == endless.id));
    assert!(Invite::for_user(&pool, USER_ID + 1)
        .await
        .unwrap()
        .is_empty());
    assert!(!Invite::expire_for_user(&pool, endless.id, USER_ID + 1)
        .await
        .unwrap());
    assert!(Invite::find_by_code(&pool, &endless.code)
        .await
        .unwrap()
        .unwrap()
        .expires_at
        .is_none());
    assert!(Invite::expire_for_user(&pool, endless.id, USER_ID)
        .await
        .unwrap());
    assert!(Invite::find_by_code(&pool, &endless.code)
        .await
        .unwrap()
        .unwrap()
        .expires_at
        .is_some());

    cleanup(&pool, ACCOUNT_ID, USER_ID).await;
}

#[tokio::test]
async fn create_rejects_an_overlong_comment() {
    const ACCOUNT_ID: i64 = 9_611_001;
    const USER_ID: i64 = 9_611_002;
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    cleanup(&pool, ACCOUNT_ID, USER_ID).await;
    seed_inviter(&pool, ACCOUNT_ID, USER_ID, "reject").await;

    let long = "a".repeat(421);
    let err = Invite::create(&pool, USER_ID, false, Some(&long), None, None)
        .await
        .expect_err("421-char comment must be rejected");
    match err {
        AppError::Validation(msg) => assert!(msg.contains("too long"), "message: {msg}"),
        other => panic!("expected Validation, got {other:?}"),
    }
    let ok = "a".repeat(420);
    Invite::create(&pool, USER_ID, false, Some(&ok), None, None)
        .await
        .expect("420 chars ok");

    cleanup(&pool, ACCOUNT_ID, USER_ID).await;
}
