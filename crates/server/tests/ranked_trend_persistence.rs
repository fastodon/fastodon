use mastodon::models::status::StatusRow;
use mastodon::models::status_trend::StatusTrend;
use mastodon::models::tag::TagRow;
use mastodon::models::tag_trend::TagTrend;
use sqlx::PgPool;

const ACCOUNT: i64 = 9_699_810_001;
const STATUS_LOW: i64 = 9_699_810_002;
const STATUS_HIGH: i64 = 9_699_810_003;
const TAG_LOW: i64 = 9_699_810_004;
const TAG_HIGH: i64 = 9_699_810_005;

async fn cleanup(pool: &PgPool) {
    let status_ids = [STATUS_LOW, STATUS_HIGH];
    let tag_ids = [TAG_LOW, TAG_HIGH];
    let _ = sqlx::query("DELETE FROM status_trends WHERE status_id=ANY($1)")
        .bind(&status_ids[..])
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM tag_trends WHERE tag_id=ANY($1)")
        .bind(&tag_ids[..])
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM statuses WHERE id=ANY($1)")
        .bind(&status_ids[..])
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM tags WHERE id=ANY($1)")
        .bind(&tag_ids[..])
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id=$1")
        .bind(ACCOUNT)
        .execute(pool)
        .await;
}

#[tokio::test]
async fn status_and_tag_ranked_trends_scopes_associations_and_ranks_are_wired() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    cleanup(&pool).await;
    sqlx::query(
        "INSERT INTO accounts (id,username,created_at,updated_at) \
         VALUES ($1,'ranked-trend',now(),now())",
    )
    .bind(ACCOUNT)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO statuses (id,account_id,text,language,created_at,updated_at) \
         VALUES ($1,$3,'','en',now(),now()),($2,$3,'','en',now(),now())",
    )
    .bind(STATUS_LOW)
    .bind(STATUS_HIGH)
    .bind(ACCOUNT)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO tags (id,name,created_at,updated_at) \
         VALUES ($1,'rankedlow',now(),now()),($2,'rankedhigh',now(),now())",
    )
    .bind(TAG_LOW)
    .bind(TAG_HIGH)
    .execute(&pool)
    .await
    .unwrap();

    let status_low = StatusTrend::create(&pool, STATUS_LOW, ACCOUNT, true, Some("en"), 50, 5.0)
        .await
        .unwrap();
    let status_high = StatusTrend::create(&pool, STATUS_HIGH, ACCOUNT, true, Some("en"), 5, 10.0)
        .await
        .unwrap();
    let allowed = StatusTrend::allowed(&pool).await.unwrap();
    assert!(allowed.iter().any(|trend| trend.id == status_high.id));
    assert!(!allowed.iter().any(|trend| trend.id == status_low.id));
    assert_eq!(status_high.status(&pool).await.unwrap().id, STATUS_HIGH);
    assert_eq!(status_high.account(&pool).await.unwrap().id, ACCOUNT);
    assert_eq!(
        StatusRow::find(&pool, STATUS_HIGH)
            .await
            .unwrap()
            .trend(&pool)
            .await
            .unwrap(),
        Some(status_high.clone())
    );

    let tag_low = TagTrend::create(&pool, TAG_LOW, false, "en", 50, 5.0)
        .await
        .unwrap();
    let tag_high = TagTrend::create(&pool, TAG_HIGH, true, "en", 5, 10.0)
        .await
        .unwrap();
    assert!(TagTrend::allowed(&pool)
        .await
        .unwrap()
        .iter()
        .any(|trend| trend.id == tag_high.id));
    assert!(TagTrend::not_allowed(&pool)
        .await
        .unwrap()
        .iter()
        .any(|trend| trend.id == tag_low.id));
    assert_eq!(tag_high.tag(&pool).await.unwrap().id, TAG_HIGH);
    assert_eq!(
        TagRow::find(&pool, TAG_HIGH)
            .await
            .unwrap()
            .trend(&pool)
            .await
            .unwrap(),
        Some(tag_high.clone())
    );
    assert!(TagTrend::locales(&pool)
        .await
        .unwrap()
        .contains(&"en".to_owned()));

    StatusTrend::recalculate_ordered_rank(&pool).await.unwrap();
    TagTrend::recalculate_ordered_rank(&pool).await.unwrap();
    let status_low = StatusTrend::find(&pool, status_low.id).await.unwrap();
    let status_high = StatusTrend::find(&pool, status_high.id).await.unwrap();
    let tag_low = TagTrend::find(&pool, tag_low.id).await.unwrap();
    let tag_high = TagTrend::find(&pool, tag_high.id).await.unwrap();
    assert!(status_high.rank < status_low.rank);
    assert!(tag_high.rank < tag_low.rank);
    let statuses_by_rank = StatusTrend::by_rank(&pool).await.unwrap();
    assert!(
        statuses_by_rank
            .iter()
            .position(|row| row.id == status_low.id)
            < statuses_by_rank
                .iter()
                .position(|row| row.id == status_high.id)
    );
    assert!(TagTrend::ranked_below(&pool, tag_low.rank)
        .await
        .unwrap()
        .iter()
        .any(|row| row.id == tag_high.id));

    status_low.destroy(&pool).await.unwrap();
    tag_low
        .update_allowed(&pool, true)
        .await
        .unwrap()
        .destroy(&pool)
        .await
        .unwrap();
    cleanup(&pool).await;
}
