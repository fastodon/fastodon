use mastodon::error::AppError;
use mastodon::models::user_role::Privilege;
use mastodon::models::webhook::Webhook;
use sqlx::PgPool;

async fn cleanup(pool: &PgPool) {
    let _ = sqlx::query("DELETE FROM webhooks WHERE url LIKE 'https://wh-persistence%'")
        .execute(pool)
        .await;
}

#[tokio::test]
async fn create_scopes_and_secret_writes() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    cleanup(&pool).await;

    let mut wh = Webhook::create(
        &pool,
        "https://wh-persistence.example.com/hook",
        &[" account.created ", "", "report.created"],
        Some("body {{account.username}}"),
        None,
        None,
    )
    .await
    .unwrap();
    assert_eq!(wh.events, vec!["account.created", "report.created"]);
    assert_eq!(wh.secret.len(), 40);
    assert!(wh.enabled);
    assert_eq!(
        wh.required_permissions(),
        vec![Some(Privilege::ManageUsers), Some(Privilege::ManageReports)]
    );

    let old = wh.secret.clone();
    wh.rotate_secret(&pool).await.unwrap();
    assert_ne!(wh.secret, old);
    assert_eq!(wh.secret.len(), 40);

    wh.set_enabled(&pool, false).await.unwrap();
    assert!(!wh.enabled);
    assert!(Webhook::enabled(&pool)
        .await
        .unwrap()
        .iter()
        .all(|w| w.id != wh.id));
    wh.set_enabled(&pool, true).await.unwrap();
    assert!(Webhook::enabled(&pool)
        .await
        .unwrap()
        .iter()
        .any(|w| w.id == wh.id));

    let err = Webhook::create(
        &pool,
        "ftp://wh-persistence.example.com",
        &["account.created"],
        None,
        None,
        None,
    )
    .await
    .unwrap_err();
    assert!(matches!(&err, AppError::Validation(m) if m.contains("URL is invalid")));

    let err = Webhook::create(
        &pool,
        "https://wh-persistence.example.com/x",
        &["bogus"],
        None,
        None,
        None,
    )
    .await
    .unwrap_err();
    assert!(matches!(&err, AppError::Validation(m) if m.contains("Events is invalid")));

    let err = Webhook::create(
        &pool,
        "https://wh-persistence.example.com/t",
        &["account.created"],
        Some("{{123}}"),
        None,
        None,
    )
    .await
    .unwrap_err();
    assert!(matches!(&err, AppError::Validation(m) if m.contains("Template is invalid")));

    let err = Webhook::create(
        &pool,
        "https://wh-persistence.example.com/s",
        &["account.created"],
        None,
        Some("short"),
        None,
    )
    .await
    .unwrap_err();
    assert!(matches!(&err, AppError::Validation(m) if m.contains("Secret is too short")));

    let deny_users = |p: Privilege| p != Privilege::ManageUsers;
    let err = Webhook::create(
        &pool,
        "https://wh-persistence.example.com/p",
        &["account.created"],
        None,
        None,
        Some(&deny_users),
    )
    .await
    .unwrap_err();
    assert!(matches!(&err, AppError::Validation(m) if m.contains("don't have the rights")));

    cleanup(&pool).await;
}
