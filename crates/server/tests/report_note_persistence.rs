use mastodon::models::report_note::{ReportNote, ReportNoteChanges};
use sqlx::PgPool;

const AUTHOR: i64 = 9_687_100_001;
const TARGET: i64 = 9_687_100_002;
const REPORT: i64 = 9_687_100_003;

async fn cleanup(pool: &PgPool) {
    let _ = sqlx::query("DELETE FROM report_notes WHERE report_id=$1")
        .bind(REPORT)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM reports WHERE id=$1")
        .bind(REPORT)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id=ANY($1)")
        .bind([AUTHOR, TARGET])
        .execute(pool)
        .await;
}

#[tokio::test]
async fn report_note_persistence_order_validation_and_report_touch_are_wired() {
    let Some((pool, mut redis)) = crate::support::db::pg_and_redis("redis://127.0.0.1:6379").await
    else {
        return;
    };
    cleanup(&pool).await;
    for (id, username) in [
        (AUTHOR, "report-note-author"),
        (TARGET, "report-note-target"),
    ] {
        sqlx::query(
            "INSERT INTO accounts (id,username,created_at,updated_at) VALUES ($1,$2,now(),now())",
        )
        .bind(id)
        .bind(username)
        .execute(&pool)
        .await
        .unwrap();
    }
    sqlx::query(
        "INSERT INTO reports (id,account_id,target_account_id,created_at,updated_at) \
         VALUES ($1,$2,$3,'2000-01-01','2000-01-01')",
    )
    .bind(REPORT)
    .bind(AUTHOR)
    .bind(TARGET)
    .execute(&pool)
    .await
    .unwrap();

    let first = ReportNote::create(&pool, &mut redis, AUTHOR, REPORT, "first")
        .await
        .unwrap();
    let second = ReportNote::create(&pool, &mut redis, AUTHOR, REPORT, "second")
        .await
        .unwrap();
    assert_eq!(
        ReportNote::chronological(&pool, REPORT)
            .await
            .unwrap()
            .iter()
            .map(|note| note.id)
            .collect::<Vec<_>>(),
        [first.id, second.id]
    );
    assert!(sqlx::query_scalar::<_, bool>(
        "SELECT updated_at > '2000-01-01' FROM reports WHERE id=$1"
    )
    .bind(REPORT)
    .fetch_one(&pool)
    .await
    .unwrap());
    let updated = first
        .update(
            &pool,
            &mut redis,
            ReportNoteChanges {
                content: Some("updated".to_owned()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(updated.content, "updated");
    second.destroy(&pool, &mut redis).await.unwrap();
    assert_eq!(
        ReportNote::chronological(&pool, REPORT).await.unwrap(),
        [updated]
    );

    cleanup(&pool).await;
}
