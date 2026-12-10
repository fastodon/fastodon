use mastodon::app::services::unblock_domain_service;
use sqlx::PgPool;

const BLOCKS: [i64; 3] = [9_679_500_001, 9_679_500_002, 9_679_500_003];
const ACCOUNTS: [i64; 6] = [
    9_679_500_011,
    9_679_500_012,
    9_679_500_013,
    9_679_500_014,
    9_679_500_015,
    9_679_500_016,
];

async fn cleanup(pool: &PgPool) {
    let _ = sqlx::query("DELETE FROM domain_blocks WHERE id = ANY($1)")
        .bind(BLOCKS)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id = ANY($1)")
        .bind(ACCOUNTS)
        .execute(pool)
        .await;
}

#[tokio::test]
async fn unblock_clears_only_matching_retroactive_fields_then_deletes_each_block() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    cleanup(&pool).await;

    for (id, domain, severity, created_at) in [
        (BLOCKS[0], "suspend.example", 1, "2026-07-01 01:00:00"),
        (BLOCKS[1], "silence.example", 0, "2026-07-02 02:00:00"),
        (BLOCKS[2], "noop.example", 2, "2026-07-03 03:00:00"),
    ] {
        sqlx::query(
            "INSERT INTO domain_blocks \
             (id, domain, severity, created_at, updated_at) \
             VALUES ($1, $2, $3, $4::timestamp, $4::timestamp)",
        )
        .bind(id)
        .bind(domain)
        .bind(severity)
        .bind(created_at)
        .execute(&pool)
        .await
        .unwrap();
    }
    for (id, username, domain, silenced_at, suspended_at) in [
        (
            ACCOUNTS[0],
            "unblock-suspend-root",
            "suspend.example",
            "2026-07-01 01:00:00",
            "2026-07-01 01:00:00",
        ),
        (
            ACCOUNTS[1],
            "unblock-suspend-child",
            "deep.sub.suspend.example",
            "2026-07-01 01:00:00",
            "2026-07-01 01:00:00",
        ),
        (
            ACCOUNTS[2],
            "unblock-suspend-other-time",
            "sub.suspend.example",
            "2026-07-01 01:00:01",
            "2026-07-01 01:00:01",
        ),
        (
            ACCOUNTS[3],
            "unblock-silence",
            "sub.silence.example",
            "2026-07-02 02:00:00",
            "2026-07-02 02:00:00",
        ),
        (
            ACCOUNTS[4],
            "unblock-noop",
            "noop.example",
            "2026-07-03 03:00:00",
            "2026-07-03 03:00:00",
        ),
        (
            ACCOUNTS[5],
            "unblock-unrelated",
            "unrelated.example",
            "2026-07-01 01:00:00",
            "2026-07-01 01:00:00",
        ),
    ] {
        sqlx::query(
            "INSERT INTO accounts \
             (id, username, domain, silenced_at, suspended_at, suspension_origin, created_at, updated_at) \
             VALUES ($1, $2, $3, $4::timestamp, $5::timestamp, 0, now(), now())",
        )
        .bind(id)
        .bind(username)
        .bind(domain)
        .bind(silenced_at)
        .bind(suspended_at)
        .execute(&pool)
        .await
        .unwrap();
    }

    for id in BLOCKS {
        let removed = unblock_domain_service::call(&pool, id).await.unwrap();
        assert_eq!(removed.id, id);
    }

    let rows: Vec<(i64, bool, bool, Option<i32>)> = sqlx::query_as(
        "SELECT id, silenced_at IS NULL, suspended_at IS NULL, suspension_origin \
         FROM accounts WHERE id = ANY($1) ORDER BY id",
    )
    .bind(ACCOUNTS)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        rows,
        vec![
            (ACCOUNTS[0], true, true, None),
            (ACCOUNTS[1], true, true, None),
            (ACCOUNTS[2], false, false, Some(0)),
            (ACCOUNTS[3], true, false, Some(0)),
            (ACCOUNTS[4], false, false, Some(0)),
            (ACCOUNTS[5], false, false, Some(0)),
        ]
    );
    let remaining_blocks: i64 =
        sqlx::query_scalar("SELECT count(*) FROM domain_blocks WHERE id = ANY($1)")
            .bind(BLOCKS)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(remaining_blocks, 0);

    cleanup(&pool).await;
}
