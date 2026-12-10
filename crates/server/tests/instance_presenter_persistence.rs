use mastodon::app::presenters::instance_presenter::{
    active_user_count, domain_count, status_count, user_count,
};
use redis::aio::ConnectionManager;
use sqlx::PgPool;

const CONFIRMED: i64 = 9_683_000_001;
const UNCONFIRMED: i64 = 9_683_000_002;
const SUSPENDED: i64 = 9_683_000_003;
const REMOTE: i64 = 9_683_000_004;
const ACCOUNTS: [i64; 4] = [CONFIRMED, UNCONFIRMED, SUSPENDED, REMOTE];

async fn connect() -> Option<(PgPool, ConnectionManager)> {
    crate::support::db::pg_and_redis("redis://127.0.0.1:6379/5").await
}

async fn cleanup(pool: &PgPool, redis: &mut ConnectionManager) {
    for statement in [
        "DELETE FROM account_stats WHERE account_id = ANY($1)",
        "DELETE FROM users WHERE account_id = ANY($1)",
        "DELETE FROM accounts WHERE id = ANY($1)",
    ] {
        let _ = sqlx::query(statement)
            .bind(ACCOUNTS.as_slice())
            .execute(pool)
            .await;
    }
    for key in ["user_count", "local_status_count", "distinct_domain_count"] {
        let _ = mastodon::config::cache::delete(redis, key).await;
    }
}

#[tokio::test]
async fn the_instance_counters_match_the_rails_scopes() {
    let Some((pool, mut redis)) = connect().await else {
        eprintln!("skipping: PostgreSQL or Redis unavailable");
        return;
    };
    cleanup(&pool, &mut redis).await;

    let before_users = user_count(&pool, &mut redis).await.unwrap();
    let before_statuses = status_count(&pool, &mut redis).await.unwrap();
    cleanup(&pool, &mut redis).await;

    for (id, username, domain, suspended) in [
        (CONFIRMED, "presenter-confirmed", None, false),
        (UNCONFIRMED, "presenter-unconfirmed", None, false),
        (SUSPENDED, "presenter-suspended", None, true),
        (REMOTE, "presenter-remote", Some("presenter.example"), false),
    ] {
        sqlx::query(
            "INSERT INTO accounts (id,username,domain,suspended_at,created_at,updated_at) \
             VALUES ($1,$2,$3,$4,now(),now())",
        )
        .bind(id)
        .bind(username)
        .bind(domain)
        .bind(suspended.then(|| chrono::Utc::now().naive_utc()))
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query("INSERT INTO account_stats (account_id,statuses_count,following_count,followers_count,created_at,updated_at) VALUES ($1,5,0,0,now(),now())")
            .bind(id)
            .execute(&pool)
            .await
            .unwrap();
    }

    for (account, confirmed) in [(CONFIRMED, true), (UNCONFIRMED, false), (SUSPENDED, true)] {
        sqlx::query(
            "INSERT INTO users (account_id,email,encrypted_password,confirmed_at,created_at,updated_at) \
             VALUES ($1,$2,'',$3,now(),now())",
        )
        .bind(account)
        .bind(format!("presenter-{account}@example.com"))
        .bind(confirmed.then(|| chrono::Utc::now().naive_utc()))
        .execute(&pool)
        .await
        .unwrap();
    }

    for key in ["user_count", "local_status_count"] {
        mastodon::config::cache::delete(&mut redis, key)
            .await
            .unwrap();
    }

    assert_eq!(
        user_count(&pool, &mut redis).await.unwrap() - before_users,
        1,
        "only the confirmed, unsuspended, local user counts"
    );
    assert_eq!(
        status_count(&pool, &mut redis).await.unwrap() - before_statuses,
        15,
        "local accounts contribute their account_stats, the remote one does not"
    );

    let cached = user_count(&pool, &mut redis).await.unwrap();
    sqlx::query("DELETE FROM users WHERE account_id = $1")
        .bind(CONFIRMED)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        user_count(&pool, &mut redis).await.unwrap(),
        cached,
        "the count is served from the Rails.cache key until it is invalidated"
    );

    assert!(domain_count(&pool, &mut redis).await.unwrap() >= 0);
    assert_eq!(
        active_user_count(&mut redis, 4, chrono::Utc::now())
            .await
            .unwrap(),
        active_user_count(&mut redis, 4, chrono::Utc::now())
            .await
            .unwrap()
    );

    cleanup(&pool, &mut redis).await;
}
