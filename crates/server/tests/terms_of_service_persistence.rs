use chrono::{Duration as ChronoDuration, Utc};
use mastodon::models::terms_of_service::TermsOfService;
use sqlx::PgPool;

const ACTIVE_ACCOUNT: i64 = 9_699_840_001;
const STALE_ACCOUNT: i64 = 9_699_840_002;
const SUSPENDED_ACCOUNT: i64 = 9_699_840_003;
const ACTIVE_USER: i64 = 9_699_840_011;
const STALE_USER: i64 = 9_699_840_012;
const SUSPENDED_USER: i64 = 9_699_840_013;

async fn cleanup(pool: &PgPool) {
    let user_ids = [ACTIVE_USER, STALE_USER, SUSPENDED_USER];
    let account_ids = [ACTIVE_ACCOUNT, STALE_ACCOUNT, SUSPENDED_ACCOUNT];
    let _ = sqlx::query("DELETE FROM terms_of_services WHERE text LIKE 'terms-persistence%'")
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id=ANY($1)")
        .bind(&user_ids[..])
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id=ANY($1)")
        .bind(&account_ids[..])
        .execute(pool)
        .await;
}

#[tokio::test]
async fn terms_of_service_validations_scopes_state_and_user_audiences_are_wired() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    cleanup(&pool).await;
    let today = Utc::now().date_naive();
    let now = Utc::now().naive_utc();

    let blank = TermsOfService::create(&pool, "", "", None, None, today)
        .await
        .unwrap_err();
    assert_eq!(blank.to_string(), "Validation failed: Text can't be blank");
    let incomplete = TermsOfService::create(
        &pool,
        "terms-persistence-incomplete",
        "",
        None,
        Some(now),
        today,
    )
    .await
    .unwrap_err();
    assert_eq!(
        incomplete.to_string(),
        "Validation failed: Changelog can't be blank, Effective date can't be blank"
    );

    let live = TermsOfService::create(
        &pool,
        "terms-persistence-live",
        "live",
        Some(today),
        Some(now),
        today,
    )
    .await
    .unwrap();
    let future = TermsOfService::create(
        &pool,
        "terms-persistence-future",
        "future",
        Some(today + ChronoDuration::days(1)),
        Some(now),
        today,
    )
    .await
    .unwrap();
    let draft = TermsOfService::create(&pool, "terms-persistence-draft", "", None, None, today)
        .await
        .unwrap();
    let past = TermsOfService::create(
        &pool,
        "terms-persistence-past",
        "past",
        Some(today - ChronoDuration::days(1)),
        Some(now),
        today,
    )
    .await
    .unwrap_err();
    assert!(past.to_string().contains("Effective date is too soon"));
    let duplicate = TermsOfService::create(
        &pool,
        "terms-persistence-duplicate",
        "duplicate",
        Some(today),
        Some(now),
        today,
    )
    .await
    .unwrap_err();
    assert!(duplicate
        .to_string()
        .contains("Effective date has already been taken"));

    assert_eq!(
        TermsOfService::current(&pool).await.unwrap(),
        Some(live.clone())
    );
    assert!(TermsOfService::published(&pool)
        .await
        .unwrap()
        .iter()
        .any(|row| row.id == future.id));
    assert!(TermsOfService::live(&pool)
        .await
        .unwrap()
        .iter()
        .any(|row| row.id == live.id));
    assert!(TermsOfService::upcoming(&pool)
        .await
        .unwrap()
        .iter()
        .any(|row| row.id == future.id));
    assert!(TermsOfService::drafts(&pool)
        .await
        .unwrap()
        .iter()
        .any(|row| row.id == draft.id));
    assert_eq!(live.usable_effective_date(today), today);
    assert!(live.is_published());
    assert!(!live.is_effective(today));
    assert!(live.is_effective(today + ChronoDuration::days(1)));
    assert_eq!(
        live.succeeded_by(&pool).await.unwrap().unwrap().id,
        future.id
    );

    sqlx::query(
        "INSERT INTO accounts (id,username,suspended_at,created_at,updated_at) VALUES \
         ($1,'terms-active',NULL,now()-interval '2 years',now()),\
         ($2,'terms-stale',NULL,now()-interval '2 years',now()),\
         ($3,'terms-suspended',now(),now()-interval '2 years',now())",
    )
    .bind(ACTIVE_ACCOUNT)
    .bind(STALE_ACCOUNT)
    .bind(SUSPENDED_ACCOUNT)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO users \
         (id,account_id,email,encrypted_password,confirmed_at,current_sign_in_at,created_at,updated_at) \
         VALUES ($1,$2,'terms-active@example.com','hash',now(),now(),now()-interval '2 years',now()),\
                ($3,$4,'terms-stale@example.com','hash',now(),now()-interval '2 years',now()-interval '2 years',now()),\
                ($5,$6,'terms-suspended@example.com','hash',now(),now(),now()-interval '2 years',now())",
    )
    .bind(ACTIVE_USER)
    .bind(ACTIVE_ACCOUNT)
    .bind(STALE_USER)
    .bind(STALE_ACCOUNT)
    .bind(SUSPENDED_USER)
    .bind(SUSPENDED_ACCOUNT)
    .execute(&pool)
    .await
    .unwrap();
    let interstitial = live.scope_for_interstitial(&pool).await.unwrap();
    assert!(!interstitial.contains(&ACTIVE_USER));
    assert!(interstitial.contains(&STALE_USER));
    assert!(interstitial.contains(&SUSPENDED_USER));
    let notification = live.scope_for_notification(&pool).await.unwrap();
    assert!(notification.contains(&ACTIVE_USER));
    assert!(!notification.contains(&STALE_USER));
    assert!(!notification.contains(&SUSPENDED_USER));
    let live = live.mark_notification_sent(&pool).await.unwrap();
    assert!(live.notification_sent());
    let draft = draft
        .update(
            &pool,
            "terms-persistence-draft-updated",
            "",
            None,
            None,
            today,
        )
        .await
        .unwrap();
    assert_eq!(
        TermsOfService::find(&pool, draft.id).await.unwrap().text,
        draft.text
    );
    draft.destroy(&pool).await.unwrap();

    cleanup(&pool).await;
}
