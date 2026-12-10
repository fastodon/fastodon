use std::time::Duration;

use mastodon::models::account::{advanced_search_for, generate_query_for_search, search_for};
use sqlx::postgres::PgPoolOptions;

const SEARCHER: i64 = 9_682_000_001;
const LOCAL: i64 = 9_682_000_002;
const REMOTE: i64 = 9_682_000_003;
const USER_SEARCHER: i64 = 9_682_000_101;
const USER_LOCAL: i64 = 9_682_000_102;

#[tokio::test]
async fn account_search_sql_is_wired() {
    assert_eq!(generate_query_for_search("a:b?c"), "' a b c ':*");
    let url = std::env::var("TEST_DATABASE_URL")
        .unwrap_or_else(|_| "postgresql://localhost/mastodon_test".to_owned());
    let Ok(pool) = PgPoolOptions::new()
        .acquire_timeout(Duration::from_secs(2))
        .connect(&url)
        .await
    else {
        return;
    };
    let ids = [SEARCHER, LOCAL, REMOTE];
    let user_ids = [USER_SEARCHER, USER_LOCAL];
    let _ =
        sqlx::query("DELETE FROM follows WHERE account_id=ANY($1) OR target_account_id=ANY($1)")
            .bind(&ids[..])
            .execute(&pool)
            .await;
    let _ = sqlx::query("DELETE FROM users WHERE id=ANY($1)")
        .bind(&user_ids[..])
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id=ANY($1)")
        .bind(&ids[..])
        .execute(&pool)
        .await;

    for (id, username, domain) in [
        (SEARCHER, "account-searcher", None),
        (LOCAL, "account-search-target", None),
        (REMOTE, "account-search-remote", Some("search.example")),
    ] {
        sqlx::query(
            "INSERT INTO accounts \
             (id,username,display_name,domain,created_at,updated_at) \
             VALUES ($1,$2,$2,$3,now(),now())",
        )
        .bind(id)
        .bind(username)
        .bind(domain)
        .execute(&pool)
        .await
        .unwrap();
    }
    for (id, account_id, email) in [
        (USER_SEARCHER, SEARCHER, "account-searcher@example.com"),
        (USER_LOCAL, LOCAL, "account-search-target@example.com"),
    ] {
        sqlx::query(
            "INSERT INTO users \
             (id,account_id,email,approved,confirmed_at,created_at,updated_at) \
             VALUES ($1,$2,$3,TRUE,now(),now(),now())",
        )
        .bind(id)
        .bind(account_id)
        .bind(email)
        .execute(&pool)
        .await
        .unwrap();
    }
    sqlx::query(
        "INSERT INTO follows (account_id,target_account_id,created_at,updated_at) \
         VALUES ($1,$2,now(),now())",
    )
    .bind(SEARCHER)
    .bind(LOCAL)
    .execute(&pool)
    .await
    .unwrap();

    let basic = search_for(&pool, "account search target", 10, 0)
        .await
        .unwrap();
    assert!(basic.contains(&LOCAL));
    let following = advanced_search_for(&pool, "account search target", SEARCHER, 10, true, 0)
        .await
        .unwrap();
    assert_eq!(following, [LOCAL]);
    let global = advanced_search_for(&pool, "account search", SEARCHER, 10, false, 0)
        .await
        .unwrap();
    assert!(global.contains(&LOCAL));
    assert!(global.contains(&REMOTE));

    let _ = sqlx::query("DELETE FROM follows WHERE account_id=$1")
        .bind(SEARCHER)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id=ANY($1)")
        .bind(&user_ids[..])
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id=ANY($1)")
        .bind(&ids[..])
        .execute(&pool)
        .await;
}
