use mastodon::models::notification::NotificationRow;
use mastodon::models::notification_group::{NotificationGroup, PaginationRange};
use sqlx::PgPool;

const RECIPIENT: i64 = 9_673_026_001;
const SOURCE_ONE: i64 = 9_673_026_002;
const SOURCE_TWO: i64 = 9_673_026_003;
const FIRST: i64 = 9_673_026_011;
const MIDDLE: i64 = 9_673_026_012;
const LATEST: i64 = 9_673_026_013;
const UNGROUPED: i64 = 9_673_026_014;

async fn cleanup(pool: &PgPool) {
    let _ = sqlx::query("DELETE FROM notifications WHERE id=ANY($1)")
        .bind(&[FIRST, MIDDLE, LATEST, UNGROUPED][..])
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id=ANY($1)")
        .bind(&[RECIPIENT, SOURCE_ONE, SOURCE_TWO][..])
        .execute(pool)
        .await;
}

#[tokio::test]
async fn notification_groups_load_counts_samples_pagination_and_ungrouped_fallback() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    cleanup(&pool).await;
    sqlx::query("INSERT INTO accounts (id,username,created_at,updated_at) VALUES ($1,'notification-group-recipient',now(),now()),($2,'notification-group-one',now(),now()),($3,'notification-group-two',now(),now())")
        .bind(RECIPIENT)
        .bind(SOURCE_ONE)
        .bind(SOURCE_TWO)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO notifications (id,account_id,activity_id,activity_type,from_account_id,group_key,type,created_at,updated_at) VALUES ($1,$5,$2,'Account',$6,'follow-bucket','follow','2026-08-02 10:00:00','2026-08-02 10:00:00'),($2,$5,$2,'Account',$6,'follow-bucket','follow','2026-08-02 11:00:00','2026-08-02 11:00:00'),($3,$5,$3,'Account',$7,'follow-bucket','follow','2026-08-02 12:00:00','2026-08-02 12:00:00'),($4,$5,$2,'Account',$6,NULL,'mention','2026-08-02 13:00:00','2026-08-02 13:00:00')")
        .bind(FIRST)
        .bind(MIDDLE)
        .bind(LATEST)
        .bind(UNGROUPED)
        .bind(RECIPIENT)
        .bind(SOURCE_ONE)
        .bind(SOURCE_TWO)
        .execute(&pool)
        .await
        .unwrap();
    let input = [
        NotificationRow::find(&pool, LATEST).await.unwrap(),
        NotificationRow::find(&pool, UNGROUPED).await.unwrap(),
    ];
    let groups = NotificationGroup::from_notifications(
        &pool,
        &input,
        Some(PaginationRange {
            begin: Some(MIDDLE),
            end: Some(LATEST),
            exclude_end: false,
        }),
        None,
    )
    .await
    .unwrap();
    assert_eq!(groups.len(), 2);
    assert_eq!(groups[0].group_key, "follow-bucket");
    assert_eq!(groups[0].notifications_count, 3);
    assert_eq!(groups[0].most_recent_notification_id, Some(LATEST));
    assert_eq!(
        groups[0]
            .sample_accounts
            .iter()
            .map(|account| account.id)
            .collect::<Vec<_>>(),
        [SOURCE_TWO, SOURCE_ONE, SOURCE_ONE]
    );
    assert_eq!(
        groups[0].pagination_data.as_ref().unwrap().min_id,
        Some(MIDDLE)
    );
    assert_eq!(groups[1].group_key, format!("ungrouped-{UNGROUPED}"));
    assert_eq!(groups[1].notifications_count, 1);
    assert_eq!(groups[1].sample_accounts[0].id, SOURCE_ONE);
    let presented = groups[0].presenter_group(&pool).await.unwrap();
    assert_eq!(
        presented.sample_accounts,
        [SOURCE_TWO, SOURCE_ONE, SOURCE_ONE]
    );
    assert_eq!(presented.target_status, None);
    cleanup(&pool).await;
}

#[tokio::test]
async fn grouped_pagination_excludes_suspended_senders_and_filtered_notifications() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    cleanup(&pool).await;
    sqlx::query("INSERT INTO accounts (id,username,created_at,updated_at) VALUES ($1,'notification-group-recipient',now(),now()),($2,'notification-group-one',now(),now()),($3,'notification-group-two',now(),now())")
        .bind(RECIPIENT)
        .bind(SOURCE_ONE)
        .bind(SOURCE_TWO)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO notifications (id,account_id,activity_id,activity_type,from_account_id,group_key,type,filtered,created_at,updated_at) VALUES ($1,$4,$1,'Account',$5,'a','follow',false,now(),now()),($2,$4,$2,'Account',$6,'b','follow',false,now(),now()),($3,$4,$3,'Account',$5,'c','follow',true,now(),now())")
        .bind(FIRST)
        .bind(MIDDLE)
        .bind(LATEST)
        .bind(RECIPIENT)
        .bind(SOURCE_ONE)
        .bind(SOURCE_TWO)
        .execute(&pool)
        .await
        .unwrap();

    let visible =
        NotificationRow::to_a_grouped_paginated_by_id(&pool, RECIPIENT, 10, None, None, None, None)
            .await
            .unwrap();
    let ids: Vec<i64> = visible.iter().map(|row| row.id).collect();
    assert_eq!(
        ids,
        vec![MIDDLE, FIRST],
        "a filtered notification is excluded"
    );

    sqlx::query("UPDATE accounts SET suspended_at = now() WHERE id = $1")
        .bind(SOURCE_ONE)
        .execute(&pool)
        .await
        .unwrap();

    let visible =
        NotificationRow::to_a_grouped_paginated_by_id(&pool, RECIPIENT, 10, None, None, None, None)
            .await
            .unwrap();
    let ids: Vec<i64> = visible.iter().map(|row| row.id).collect();
    assert_eq!(
        ids,
        vec![MIDDLE],
        "a suspended sender's notifications are excluded"
    );

    cleanup(&pool).await;
}
