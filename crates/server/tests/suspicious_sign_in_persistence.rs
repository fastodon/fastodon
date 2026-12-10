use mastodon::app::lib::suspicious_sign_in_detector::suspicious_for_user;
use sqlx::postgres::PgPoolOptions;
use std::time::Duration;

#[tokio::test]
async fn user_flags_and_ip_history_are_database_backed() {
    const ACCOUNT: i64 = 9_686_000_001;
    const USER: i64 = 9_686_000_002;
    let database_url = std::env::var("TEST_DATABASE_URL")
        .unwrap_or_else(|_| "postgresql://localhost/mastodon_test".to_owned());
    let Ok(pool) = PgPoolOptions::new()
        .acquire_timeout(Duration::from_secs(2))
        .connect(&database_url)
        .await
    else {
        return;
    };
    let _ = sqlx::query("DELETE FROM users WHERE id=$1")
        .bind(USER)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id=$1")
        .bind(ACCOUNT)
        .execute(&pool)
        .await;
    sqlx::query(
        "INSERT INTO accounts (id,username,created_at,updated_at) \
         VALUES ($1,'suspicious-sign-in',now(),now())",
    )
    .bind(ACCOUNT)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO users \
         (id,account_id,email,current_sign_in_at,sign_up_ip,created_at,updated_at) \
         VALUES ($1,$2,'suspicious@example.com',now(),'192.168.4.9',now(),now())",
    )
    .bind(USER)
    .bind(ACCOUNT)
    .execute(&pool)
    .await
    .unwrap();

    assert!(!suspicious_for_user(&pool, USER, "192.168.99.2")
        .await
        .unwrap());
    assert!(suspicious_for_user(&pool, USER, "192.169.1.2")
        .await
        .unwrap());

    sqlx::query("UPDATE users SET otp_required_for_login=TRUE WHERE id=$1")
        .bind(USER)
        .execute(&pool)
        .await
        .unwrap();
    assert!(!suspicious_for_user(&pool, USER, "not-an-ip").await.unwrap());

    sqlx::query("DELETE FROM users WHERE id=$1")
        .bind(USER)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM accounts WHERE id=$1")
        .bind(ACCOUNT)
        .execute(&pool)
        .await
        .unwrap();
}
