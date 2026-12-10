use mastodon::models::account_warning::{AccountWarning, Action};
use sqlx::PgPool;

const TARGET: i64 = 9_630_301;
const MODACC: i64 = 9_630_302;
const ST_LIVE: i64 = 9_630_401;
const ST_GONE: i64 = 9_630_402;
const ST_MISSING: i64 = 9_630_403;

async fn seed_account(pool: &PgPool, id: i64, slug: &str) {
    sqlx::query(
        "INSERT INTO accounts (id, username, created_at, updated_at) VALUES ($1, $2, now(), now())",
    )
    .bind(id)
    .bind(format!("aw-persistence-{slug}"))
    .execute(pool)
    .await
    .unwrap();
}

async fn seed_status(pool: &PgPool, id: i64, discarded: bool) {
    sqlx::query(
        "INSERT INTO statuses (id, account_id, text, created_at, updated_at, deleted_at) \
         VALUES ($1, $2, '', now(), now(), $3)",
    )
    .bind(id)
    .bind(TARGET)
    .bind(if discarded {
        Some(chrono::Utc::now().naive_utc())
    } else {
        None
    })
    .execute(pool)
    .await
    .unwrap();
}

async fn cleanup(pool: &PgPool) {
    let _ = sqlx::query("DELETE FROM account_warnings WHERE target_account_id = $1")
        .bind(TARGET)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM statuses WHERE account_id = $1")
        .bind(TARGET)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id = ANY($1)")
        .bind(vec![TARGET, MODACC])
        .execute(pool)
        .await;
}

#[tokio::test]
async fn create_scopes_and_statuses() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    cleanup(&pool).await;
    seed_account(&pool, TARGET, "target").await;
    seed_account(&pool, MODACC, "mod").await;
    seed_status(&pool, ST_LIVE, false).await;
    seed_status(&pool, ST_GONE, true).await;

    let w1 = AccountWarning::create(
        &pool,
        Some(MODACC),
        TARGET,
        Action::Suspend,
        None,
        &[
            ST_LIVE.to_string(),
            ST_GONE.to_string(),
            ST_MISSING.to_string(),
        ],
        None,
        true,
    )
    .await
    .unwrap();
    assert_eq!(w1.text, "");
    assert_eq!(w1.action(), Some(Action::Suspend));
    assert!(!w1.is_overruled());
    assert!(w1.is_appeal_eligible(chrono::Utc::now().timestamp()));
    assert_eq!(
        w1.to_log_human_identifier(&pool).await.unwrap(),
        "aw-persistence-target"
    );

    assert_eq!(
        w1.status_ids_present(&pool).await.unwrap(),
        vec![ST_LIVE, ST_GONE]
    );

    let _w2 = AccountWarning::create(
        &pool,
        Some(MODACC),
        TARGET,
        Action::Silence,
        Some("be nice"),
        &[],
        None,
        true,
    )
    .await
    .unwrap();

    let latest = AccountWarning::latest(&pool, TARGET).await.unwrap();
    assert_eq!(latest.len(), 2);
    assert!(latest[0].id > latest[1].id);
    let custom = AccountWarning::custom(&pool, TARGET).await.unwrap();
    assert_eq!(custom.len(), 1);
    assert_eq!(custom[0].text, "be nice");

    assert_eq!(
        AccountWarning::recent(&pool, TARGET).await.unwrap().len(),
        2
    );

    assert_eq!(
        AccountWarning::find(&pool, w1.id)
            .await
            .unwrap()
            .unwrap()
            .id,
        w1.id
    );

    cleanup(&pool).await;
}
