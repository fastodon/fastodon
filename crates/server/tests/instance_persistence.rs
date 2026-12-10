use chrono::NaiveDate;
use mastodon::models::instance::Instance;
use redis::AsyncCommands;
use sqlx::PgPool;

const LOCAL: i64 = 9_699_830_001;
const HOST: i64 = 9_699_830_002;
const HOST_UNDER: i64 = 9_699_830_003;
const OTHER: i64 = 9_699_830_004;

async fn connect() -> Option<(PgPool, redis::aio::ConnectionManager)> {
    crate::support::db::pg_and_redis("redis://127.0.0.1:6379/5").await
}

fn ids() -> [i64; 4] {
    [LOCAL, HOST, HOST_UNDER, OTHER]
}

async fn cleanup(pool: &PgPool) {
    let _ = sqlx::query("DELETE FROM instance_moderation_notes WHERE domain LIKE '%instance.test'")
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM unavailable_domains WHERE domain LIKE '%instance.test'")
        .execute(pool)
        .await;
    let _ =
        sqlx::query("DELETE FROM follows WHERE account_id=ANY($1) OR target_account_id=ANY($1)")
            .bind(&ids()[..])
            .execute(pool)
            .await;
    let _ = sqlx::query("DELETE FROM domain_blocks WHERE domain LIKE '%instance.test'")
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM domain_allows WHERE domain LIKE '%instance.test'")
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id=ANY($1)")
        .bind(&ids()[..])
        .execute(pool)
        .await;
}

async fn refresh(pool: &PgPool) {
    sqlx::query("REFRESH MATERIALIZED VIEW instances")
        .execute(pool)
        .await
        .unwrap();
}

#[tokio::test]
async fn instance_view_scopes_associations_failures_and_refresh_are_wired() {
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    cleanup(&pool).await;
    let _: usize = redis
        .del("exhausted_deliveries:host.example.com.instance.test")
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO accounts (id,username,domain,created_at,updated_at) VALUES \
         ($1,'instance-local',NULL,now(),now()),\
         ($2,'instance-host','host.example.com.instance.test',now(),now()),\
         ($3,'instance-host-under','host_under.example.com.instance.test',now(),now()),\
         ($4,'instance-other','other.instance.test',now(),now())",
    )
    .bind(LOCAL)
    .bind(HOST)
    .bind(HOST_UNDER)
    .bind(OTHER)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO follows (account_id,target_account_id,created_at,updated_at) \
         VALUES ($1,$2,now(),now()),($2,$3,now(),now())",
    )
    .bind(HOST)
    .bind(LOCAL)
    .bind(OTHER)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO domain_blocks (domain,severity,created_at,updated_at) \
         VALUES ('other.instance.test',1,now(),now())",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO domain_allows (domain,created_at,updated_at) \
         VALUES ('host_under.example.com.instance.test',now(),now())",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO instance_moderation_notes \
         (account_id,domain,content,created_at,updated_at) \
         VALUES ($1,'host.example.com.instance.test','note',now(),now())",
    )
    .bind(LOCAL)
    .execute(&pool)
    .await
    .unwrap();
    refresh(&pool).await;

    let host = Instance::find(&pool, "host.example.com.instance.test")
        .await
        .unwrap();
    assert_eq!(host.accounts_count, Some(1));
    assert_eq!(host.accounts(&pool).await.unwrap().len(), 1);
    assert_eq!(host.moderation_notes(&pool).await.unwrap().len(), 1);
    assert_eq!(host.to_param(), "host.example.com.instance.test");
    assert!(host.readonly());
    assert!(Instance::searchable(&pool)
        .await
        .unwrap()
        .iter()
        .any(|row| row.domain == host.domain));
    assert!(!Instance::searchable(&pool)
        .await
        .unwrap()
        .iter()
        .any(|row| row.domain == "other.instance.test"));
    let wildcard = Instance::matches_domain(&pool, "host_").await.unwrap();
    assert!(wildcard.iter().any(|row| row.domain == host.domain));
    assert!(wildcard
        .iter()
        .any(|row| row.domain == "host_under.example.com.instance.test"));
    let literal = Instance::domain_starts_with(&pool, "host_").await.unwrap();
    assert!(!literal.iter().any(|row| row.domain == host.domain));
    assert!(literal
        .iter()
        .any(|row| row.domain == "host_under.example.com.instance.test"));
    let subtree = Instance::by_domain_and_subdomains(&pool, "example.com.instance.test")
        .await
        .unwrap();
    assert_eq!(subtree.len(), 2);
    let followed = Instance::with_domain_follows(
        &pool,
        &[
            host.domain.clone(),
            "host_under.example.com.instance.test".to_owned(),
            "other.instance.test".to_owned(),
        ],
    )
    .await
    .unwrap();
    assert!(followed.iter().any(|row| row.domain == host.domain));
    assert!(followed
        .iter()
        .any(|row| row.domain == "other.instance.test"));
    assert!(!followed
        .iter()
        .any(|row| row.domain == "host_under.example.com.instance.test"));

    let other = Instance::find(&pool, "other.instance.test").await.unwrap();
    assert!(other
        .domain_block(&pool)
        .await
        .unwrap()
        .unwrap()
        .is_suspend());
    assert!(other.is_purgeable(&pool).await.unwrap());
    let allowed = Instance::find(&pool, "host_under.example.com.instance.test")
        .await
        .unwrap();
    assert!(allowed.domain_allow(&pool).await.unwrap().is_some());

    sqlx::query(
        "INSERT INTO unavailable_domains (domain,created_at,updated_at) \
         VALUES ('host_under.example.com.instance.test',now(),now())",
    )
    .execute(&pool)
    .await
    .unwrap();
    assert!(allowed.is_unavailable(&pool).await.unwrap());
    assert!(allowed.is_failing(&pool).await.unwrap());
    let mut host_with_failures = host.clone();
    host_with_failures.failure_days = Some(0);
    assert!(host_with_failures.is_failing(&pool).await.unwrap());

    let key = "exhausted_deliveries:host.example.com.instance.test";
    let _: usize = redis.sadd(key, &["20260801", "20260802"]).await.unwrap();
    let availability = host
        .availability_over_days(&mut redis, 2, NaiveDate::from_ymd_opt(2026, 8, 3).unwrap())
        .await
        .unwrap();
    assert_eq!(availability.len(), 3);
    assert_eq!(
        availability[0],
        (NaiveDate::from_ymd_opt(2026, 7, 31).unwrap(), false)
    );
    assert_eq!(
        availability[2],
        (NaiveDate::from_ymd_opt(2026, 8, 2).unwrap(), true)
    );
    Instance::refresh(&pool).await.unwrap();

    let _: usize = redis.del(key).await.unwrap();
    cleanup(&pool).await;
    refresh(&pool).await;
}
