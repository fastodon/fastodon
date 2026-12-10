use mastodon::models::concerns::paginable::Cursor;
use mastodon::models::notification::{Browserable, NewNotification, NotificationRow};
use mastodon::models::notification_request::NotificationRequest;
use sqlx::PgPool;

const RECIPIENT: i64 = 9_679_000_001;
const AUTHOR: i64 = 9_679_000_002;
const STATUS: i64 = 9_679_000_003;

async fn cleanup(pool: &PgPool) {
    let _ = sqlx::query("DELETE FROM notification_requests WHERE account_id=$1")
        .bind(RECIPIENT)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM notifications WHERE account_id=$1")
        .bind(RECIPIENT)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM favourites WHERE account_id=$1 AND status_id=$2")
        .bind(AUTHOR)
        .bind(STATUS)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM statuses WHERE id=$1")
        .bind(STATUS)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id=ANY($1)")
        .bind([RECIPIENT, AUTHOR])
        .execute(pool)
        .await;
}

#[tokio::test]
async fn notification_queries_callbacks_and_targets_are_wired() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    cleanup(&pool).await;
    for (id, username) in [
        (RECIPIENT, "notification-recipient"),
        (AUTHOR, "notification-author"),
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
        "INSERT INTO statuses (id,account_id,text,created_at,updated_at) \
         VALUES ($1,$2,'',now(),now())",
    )
    .bind(STATUS)
    .bind(AUTHOR)
    .execute(&pool)
    .await
    .unwrap();

    let notification = NotificationRow::create(
        &pool,
        NewNotification {
            account_id: RECIPIENT,
            activity_id: STATUS,
            activity_type: "Status".to_owned(),
            notification_type: "status".to_owned(),
            filtered: false,
            group_key: None,
        },
    )
    .await
    .unwrap();
    assert_eq!(notification.from_account_id, AUTHOR);
    assert_eq!(
        notification.target_status_id(&pool).await.unwrap(),
        Some(STATUS)
    );
    assert!(
        NotificationRow::browserable(&pool, &["status"], &[], None, false)
            .await
            .unwrap()
            .iter()
            .any(|row| row.id == notification.id)
    );
    // The two queries that join `accounts` must still name their columns unambiguously: the
    // v1 notifications list and its unread count once failed with "column reference "id" is
    // ambiguous".
    let listed = NotificationRow::browserable_for_account(
        &pool,
        RECIPIENT,
        Browserable {
            types: &[],
            exclude_types: &[],
            include_filtered: false,
        },
        None,
        10,
        Cursor::new(None, None, None),
    )
    .await
    .unwrap();
    assert_eq!(
        listed.iter().map(|row| row.id).collect::<Vec<_>>(),
        vec![notification.id]
    );
    assert_eq!(listed[0].from_account_id, AUTHOR);
    assert!(NotificationRow::without_suspended(&pool)
        .await
        .unwrap()
        .iter()
        .any(|row| row.id == notification.id));
    sqlx::query("UPDATE notifications SET group_key='status-group' WHERE id=$1")
        .bind(notification.id)
        .execute(&pool)
        .await
        .unwrap();
    let grouped_latest = NotificationRow::create(
        &pool,
        NewNotification {
            account_id: RECIPIENT,
            activity_id: STATUS,
            activity_type: "Status".to_owned(),
            notification_type: "status".to_owned(),
            filtered: false,
            group_key: Some("status-group".to_owned()),
        },
    )
    .await
    .unwrap();
    let ungrouped = NotificationRow::create(
        &pool,
        NewNotification {
            account_id: RECIPIENT,
            activity_id: STATUS,
            activity_type: "Status".to_owned(),
            notification_type: "update".to_owned(),
            filtered: false,
            group_key: None,
        },
    )
    .await
    .unwrap();
    let page = NotificationRow::paginate_groups_by_max_id(&pool, RECIPIENT, 10, None, None, None)
        .await
        .unwrap();
    assert!(page.iter().any(|row| row.id == grouped_latest.id));
    assert!(page.iter().any(|row| row.id == ungrouped.id));
    assert!(!page.iter().any(|row| row.id == notification.id));
    assert_eq!(
        NotificationRow::preload_target_status_ids(&pool, &page)
            .await
            .unwrap(),
        [STATUS]
    );

    let favourite_id: i64 = sqlx::query_scalar(
        "INSERT INTO favourites (account_id,status_id,created_at,updated_at) \
         VALUES ($1,$2,now(),now()) RETURNING id",
    )
    .bind(AUTHOR)
    .bind(STATUS)
    .fetch_one(&pool)
    .await
    .unwrap();
    let mut favourite = NotificationRow::create(
        &pool,
        NewNotification {
            account_id: RECIPIENT,
            activity_id: favourite_id,
            activity_type: "Favourite".to_owned(),
            notification_type: "favourite".to_owned(),
            filtered: false,
            group_key: None,
        },
    )
    .await
    .unwrap();
    let redis_url =
        std::env::var("TEST_REDIS_URL").unwrap_or_else(|_| "redis://127.0.0.1:6379".to_owned());
    if let Ok(client) = redis::Client::open(redis_url) {
        if let Ok(mut redis) = redis::aio::ConnectionManager::new(client).await {
            favourite.set_group_key(&pool, &mut redis).await.unwrap();
            assert!(favourite
                .group_key
                .as_deref()
                .is_some_and(|key| key.starts_with(&format!("favourite-{STATUS}-"))));
        }
    }

    sqlx::query(
        "INSERT INTO notifications \
         (account_id,activity_id,activity_type,type,filtered,from_account_id,created_at,updated_at) \
         VALUES ($1,$2,'Mention','mention',TRUE,$3,now(),now())",
    )
    .bind(RECIPIENT)
    .bind(STATUS)
    .bind(AUTHOR)
    .execute(&pool)
    .await
    .unwrap();
    let request = NotificationRequest::upsert(&pool, RECIPIENT, AUTHOR, STATUS)
        .await
        .unwrap();
    assert_eq!(request.notifications_count, 1);
    assert_eq!(
        NotificationRequest::find(&pool, request.id).await.unwrap(),
        request
    );
    assert_eq!(request.account(&pool).await.unwrap().id, RECIPIENT);
    assert_eq!(request.from_account(&pool).await.unwrap().id, AUTHOR);
    assert_eq!(
        request.last_status(&pool).await.unwrap().unwrap().id,
        STATUS
    );
    assert_eq!(
        NotificationRequest::preload_cache_collection(&pool, std::slice::from_ref(&request))
            .await
            .unwrap()
            .get(&STATUS)
            .unwrap()
            .id,
        STATUS
    );
    assert!(NotificationRequest::without_suspended(&pool, RECIPIENT)
        .await
        .unwrap()
        .iter()
        .any(|row| row.id == request.id));
    assert!(request.reconsider_existence(&pool).await.unwrap().is_some());
    sqlx::query("DELETE FROM notifications WHERE account_id=$1 AND filtered=TRUE")
        .bind(RECIPIENT)
        .execute(&pool)
        .await
        .unwrap();
    assert!(request.reconsider_existence(&pool).await.unwrap().is_none());
    assert!(
        NotificationRequest::find_by_accounts(&pool, RECIPIENT, AUTHOR)
            .await
            .unwrap()
            .is_none()
    );
    notification.destroy(&pool).await.unwrap();

    cleanup(&pool).await;
}

const D_RECIPIENT: i64 = 9_679_100_001;
const D_AUTHOR: i64 = 9_679_100_002;
const D_ORIGINAL: i64 = 9_679_100_003;
const D_REBLOG: i64 = 9_679_100_004;
const D_OWN: i64 = 9_679_100_005;

async fn discard_cleanup(pool: &PgPool) {
    let _ = sqlx::query("DELETE FROM notifications WHERE account_id=$1")
        .bind(D_RECIPIENT)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM statuses WHERE id=ANY($1)")
        .bind([D_ORIGINAL, D_REBLOG, D_OWN])
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id=ANY($1)")
        .bind([D_RECIPIENT, D_AUTHOR])
        .execute(pool)
        .await;
}

#[tokio::test]
async fn a_discarded_status_has_no_notification_target() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    discard_cleanup(&pool).await;

    for (id, username) in [
        (D_RECIPIENT, "discard-notification-recipient"),
        (D_AUTHOR, "discard-notification-author"),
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
        "INSERT INTO statuses (id,account_id,text,created_at,updated_at) \
         VALUES ($1,$2,'',now(),now()),($3,$2,'',now(),now())",
    )
    .bind(D_ORIGINAL)
    .bind(D_AUTHOR)
    .bind(D_OWN)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO statuses (id,account_id,text,reblog_of_id,created_at,updated_at) \
         VALUES ($1,$2,'',$3,now(),now())",
    )
    .bind(D_REBLOG)
    .bind(D_AUTHOR)
    .bind(D_ORIGINAL)
    .execute(&pool)
    .await
    .unwrap();

    let own = NotificationRow::create(
        &pool,
        NewNotification {
            account_id: D_RECIPIENT,
            activity_id: D_OWN,
            activity_type: "Status".to_owned(),
            notification_type: "status".to_owned(),
            filtered: false,
            group_key: None,
        },
    )
    .await
    .unwrap();
    let reblog = NotificationRow::create(
        &pool,
        NewNotification {
            account_id: D_RECIPIENT,
            activity_id: D_REBLOG,
            activity_type: "Status".to_owned(),
            notification_type: "reblog".to_owned(),
            filtered: false,
            group_key: None,
        },
    )
    .await
    .unwrap();

    assert_eq!(own.target_status_id(&pool).await.unwrap(), Some(D_OWN));
    assert_eq!(
        reblog.target_status_id(&pool).await.unwrap(),
        Some(D_ORIGINAL),
        "the reblog notification targets the ORIGINAL"
    );

    sqlx::query("UPDATE statuses SET deleted_at=now() WHERE id=$1")
        .bind(D_OWN)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(own.target_status_id(&pool).await.unwrap(), None);

    sqlx::query("UPDATE statuses SET deleted_at=now() WHERE id=$1")
        .bind(D_REBLOG)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(reblog.target_status_id(&pool).await.unwrap(), None);

    sqlx::query("UPDATE statuses SET deleted_at=NULL WHERE id=$1")
        .bind(D_REBLOG)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE statuses SET deleted_at=now() WHERE id=$1")
        .bind(D_ORIGINAL)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(reblog.target_status_id(&pool).await.unwrap(), None);
    assert!(
        NotificationRow::preload_target_status_ids(&pool, std::slice::from_ref(&reblog))
            .await
            .unwrap()
            .is_empty()
    );

    discard_cleanup(&pool).await;
}
