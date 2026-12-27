use std::net::IpAddr;
use std::str::FromStr;

use mastodon::app::helpers::registrations::{
    allowed_registration_db, ip_blocked, terms_agreement_kind, TermsAgreementKind,
};
use mastodon::models::ip_block::{IpBlock, Severity};
use mastodon::vendor::cidr::Cidr;

#[tokio::test]
async fn database_backed_registration_decisions_are_wired() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    let Some(mut redis) = crate::support::db::redis("redis://127.0.0.1:6379").await else {
        return;
    };
    let marker = "registration-helper-persistence";
    sqlx::query("DELETE FROM ip_blocks WHERE comment = $1")
        .bind(marker)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM terms_of_services WHERE text = $1")
        .bind(marker)
        .execute(&pool)
        .await
        .unwrap();

    let block = IpBlock::create(
        &pool,
        &mut redis,
        Some(Cidr::parse("198.51.100.0/24").unwrap()),
        Some(Severity::SignUpBlock.value()),
        marker,
        None,
    )
    .await
    .unwrap();
    let blocked = IpAddr::from_str("198.51.100.42").unwrap();
    let clear = IpAddr::from_str("203.0.113.42").unwrap();

    assert!(ip_blocked(&pool, blocked).await.unwrap());
    assert!(!ip_blocked(&pool, clear).await.unwrap());
    assert_eq!(
        allowed_registration_db(&pool, blocked, false, false, true, None)
            .await
            .unwrap(),
        Some(false)
    );
    assert_eq!(
        allowed_registration_db(&pool, clear, false, false, true, None)
            .await
            .unwrap(),
        Some(true)
    );
    assert_eq!(
        allowed_registration_db(&pool, clear, false, false, false, Some(true))
            .await
            .unwrap(),
        Some(true)
    );
    assert_eq!(
        allowed_registration_db(&pool, clear, true, false, true, Some(true))
            .await
            .unwrap(),
        Some(false)
    );
    assert_eq!(
        allowed_registration_db(&pool, clear, false, false, false, None)
            .await
            .unwrap(),
        None
    );

    assert_eq!(
        terms_agreement_kind(&pool).await.unwrap(),
        TermsAgreementKind::PrivacyOnly
    );
    sqlx::query(
        "INSERT INTO terms_of_services \
           (text, changelog, effective_date, published_at, created_at, updated_at) \
         VALUES ($1, $1, current_date - 1, now(), now(), now())",
    )
    .bind(marker)
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(
        terms_agreement_kind(&pool).await.unwrap(),
        TermsAgreementKind::TermsAndPrivacy
    );

    block.destroy(&pool, &mut redis).await.unwrap();
    sqlx::query("DELETE FROM terms_of_services WHERE text = $1")
        .bind(marker)
        .execute(&pool)
        .await
        .unwrap();
}
