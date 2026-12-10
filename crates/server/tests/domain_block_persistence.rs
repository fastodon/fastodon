use mastodon::models::domain_block::{is_suspended_db, rule_for_db, DomainBlock, Severity};
use sqlx::postgres::PgPoolOptions;
use std::time::Duration;

#[tokio::test]
async fn scopes_and_longest_domain_lookup_use_postgresql() {
    const IDS: [i64; 4] = [9_687_000_001, 9_687_000_002, 9_687_000_003, 9_687_000_004];
    let database_url = std::env::var("TEST_DATABASE_URL")
        .unwrap_or_else(|_| "postgresql://localhost/mastodon_test".to_owned());
    let Ok(pool) = PgPoolOptions::new()
        .acquire_timeout(Duration::from_secs(2))
        .connect(&database_url)
        .await
    else {
        return;
    };
    let _ = sqlx::query("DELETE FROM domain_blocks WHERE id=ANY($1)")
        .bind(IDS)
        .execute(&pool)
        .await;
    for (id, domain, severity, reject_media) in [
        (IDS[0], "db-block.example", Some(0), false),
        (IDS[1], "sub.db-block.example", Some(1), false),
        (IDS[2], "noop-db-block.example", Some(2), true),
        (IDS[3], "null-db-block.example", None, false),
    ] {
        sqlx::query(
            "INSERT INTO domain_blocks \
             (id,domain,severity,reject_media,created_at,updated_at) \
             VALUES ($1,$2,$3,$4,now(),now())",
        )
        .bind(id)
        .bind(domain)
        .bind(severity)
        .bind(reject_media)
        .execute(&pool)
        .await
        .unwrap();
    }

    let found = rule_for_db(&pool, Some("deep.sub.db-block.example"))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(found.domain, "sub.db-block.example");
    assert_eq!(found.severity, Severity::Suspend);
    assert!(is_suspended_db(&pool, Some("deep.sub.db-block.example"))
        .await
        .unwrap());

    let limited = DomainBlock::with_limitations(&pool).await.unwrap();
    assert!(limited
        .iter()
        .any(|block| block.domain == "db-block.example"));
    assert!(limited
        .iter()
        .any(|block| block.domain == "noop-db-block.example"));
    let null = rule_for_db(&pool, Some("null-db-block.example"))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(null.severity, Severity::Silence);

    sqlx::query("DELETE FROM domain_blocks WHERE id=ANY($1)")
        .bind(IDS)
        .execute(&pool)
        .await
        .unwrap();
}
