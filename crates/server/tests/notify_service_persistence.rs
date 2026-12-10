use chrono::{Duration as ChronoDuration, Utc};
use mastodon::app::services::notify_service::{gather_facts, NotificationSubject, TargetStatus};
use mastodon::app::workers::local_notification_worker::target_status_facts;
use sqlx::PgPool;

#[derive(Debug, Clone, Copy)]
struct Ids {
    recipient: i64,
    sender: i64,
    status: i64,
    parent: i64,
}

const RELATIONSHIPS: Ids = Ids {
    recipient: 9_690_000_001,
    sender: 9_690_000_002,
    status: 9_690_000_003,
    parent: 9_690_000_004,
};

const THREAD: Ids = Ids {
    recipient: 9_690_100_001,
    sender: 9_690_100_002,
    status: 9_690_100_003,
    parent: 9_690_100_004,
};

async fn cleanup(pool: &PgPool, ids: Ids) {
    for sql in [
        "DELETE FROM mentions WHERE status_id = ANY($1)",
        "DELETE FROM statuses WHERE id = ANY($1)",
    ] {
        let _ = sqlx::query(sql)
            .bind(vec![ids.status, ids.parent])
            .execute(pool)
            .await;
    }
    for sql in [
        "DELETE FROM conversation_mutes WHERE account_id = ANY($1)",
        "DELETE FROM notification_permissions WHERE account_id = ANY($1)",
        "DELETE FROM account_domain_blocks WHERE account_id = ANY($1)",
        "DELETE FROM blocks WHERE account_id = ANY($1)",
        "DELETE FROM mutes WHERE account_id = ANY($1)",
        "DELETE FROM follows WHERE account_id = ANY($1)",
        "DELETE FROM notification_policies WHERE account_id = ANY($1)",
        "DELETE FROM accounts WHERE id = ANY($1)",
    ] {
        let _ = sqlx::query(sql)
            .bind(vec![ids.recipient, ids.sender])
            .execute(pool)
            .await;
    }
}

fn subject<'a>(
    ids: Ids,
    notification_type: &'a str,
    target: Option<TargetStatus>,
) -> NotificationSubject<'a> {
    NotificationSubject {
        notification_type,
        recipient_id: ids.recipient,
        sender_id: ids.sender,
        target_status: target,
        silenced_option: false,
        blocked_mention: false,
    }
}

#[tokio::test]
async fn the_relationship_facts_come_from_the_database() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    let ids = RELATIONSHIPS;
    cleanup(&pool, ids).await;

    let now = Utc::now().naive_utc();
    sqlx::query(
        "INSERT INTO accounts (id, username, domain, created_at, updated_at) \
         VALUES ($1, 'notify-rel-recipient', NULL, $3, now()), \
                ($2, 'notify-rel-sender', 'remote.example', $3, now())",
    )
    .bind(ids.recipient)
    .bind(ids.sender)
    .bind(now - ChronoDuration::days(400))
    .execute(&pool)
    .await
    .unwrap();

    let facts = gather_facts(&pool, &subject(ids, "mention", None), now)
        .await
        .unwrap();
    assert!(!facts.blocking);
    assert!(!facts.muting_notifications);
    assert!(facts.not_following);
    assert!(facts.not_follower);
    assert!(!facts.new_account);
    assert!(!facts.from_bot);
    assert!(!facts.recipient_unavailable);
    assert!(!facts.override_for_sender);
    assert!(facts.policy.filter_private_mentions);
    assert!(facts.policy.filter_limited_accounts);
    assert!(!facts.policy.drop_private_mentions);

    sqlx::query(
        "INSERT INTO mutes (account_id, target_account_id, hide_notifications, created_at, updated_at) \
         VALUES ($1, $2, FALSE, now(), now())",
    )
    .bind(ids.recipient)
    .bind(ids.sender)
    .execute(&pool)
    .await
    .unwrap();
    let facts = gather_facts(&pool, &subject(ids, "mention", None), now)
        .await
        .unwrap();
    assert!(
        !facts.muting_notifications,
        "a plain mute hides the timeline, not the notifications"
    );

    sqlx::query("UPDATE mutes SET hide_notifications = TRUE WHERE account_id=$1")
        .bind(ids.recipient)
        .execute(&pool)
        .await
        .unwrap();
    let facts = gather_facts(&pool, &subject(ids, "mention", None), now)
        .await
        .unwrap();
    assert!(facts.muting_notifications);

    sqlx::query(
        "INSERT INTO follows (account_id, target_account_id, created_at, updated_at) \
         VALUES ($1, $2, $3, now())",
    )
    .bind(ids.sender)
    .bind(ids.recipient)
    .bind(now - ChronoDuration::days(1))
    .execute(&pool)
    .await
    .unwrap();
    let facts = gather_facts(&pool, &subject(ids, "mention", None), now)
        .await
        .unwrap();
    assert!(facts.not_follower, "a one-day-old follow is still new");
    assert!(
        facts.not_following,
        "the RECIPIENT still does not follow back"
    );

    sqlx::query("UPDATE follows SET created_at = $1 WHERE account_id = $2")
        .bind(now - ChronoDuration::days(10))
        .bind(ids.sender)
        .execute(&pool)
        .await
        .unwrap();
    let facts = gather_facts(&pool, &subject(ids, "mention", None), now)
        .await
        .unwrap();
    assert!(!facts.not_follower);

    sqlx::query(
        "INSERT INTO account_domain_blocks (account_id, domain, created_at, updated_at) \
         VALUES ($1, 'remote.example', now(), now())",
    )
    .bind(ids.recipient)
    .execute(&pool)
    .await
    .unwrap();
    let facts = gather_facts(&pool, &subject(ids, "mention", None), now)
        .await
        .unwrap();
    assert!(facts.recipient_domain_blocking);

    sqlx::query("UPDATE accounts SET domain = NULL WHERE id = $1")
        .bind(ids.sender)
        .execute(&pool)
        .await
        .unwrap();
    let facts = gather_facts(&pool, &subject(ids, "mention", None), now)
        .await
        .unwrap();
    assert!(
        !facts.recipient_domain_blocking,
        "a local sender has no domain to block"
    );

    sqlx::query(
        "INSERT INTO notification_permissions (account_id, from_account_id, created_at, updated_at) \
         VALUES ($1, $2, now(), now())",
    )
    .bind(ids.recipient)
    .bind(ids.sender)
    .execute(&pool)
    .await
    .unwrap();
    let facts = gather_facts(&pool, &subject(ids, "mention", None), now)
        .await
        .unwrap();
    assert!(facts.override_for_sender);
    assert!(!facts.filter(), "an override defeats the policy");

    cleanup(&pool, ids).await;
}

#[tokio::test]
async fn a_private_mention_in_a_thread_the_recipient_started_is_a_response() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    let ids = THREAD;
    cleanup(&pool, ids).await;

    let now = Utc::now().naive_utc();
    sqlx::query(
        "INSERT INTO accounts (id, username, created_at, updated_at) \
         VALUES ($1, 'notify-thread-recipient', now(), now()), \
                ($2, 'notify-thread-sender', now(), now())",
    )
    .bind(ids.recipient)
    .bind(ids.sender)
    .execute(&pool)
    .await
    .unwrap();

    sqlx::query(
        "INSERT INTO statuses (id, account_id, text, visibility, created_at, updated_at) \
         VALUES ($1, $2, 'hello', 3, now(), now())",
    )
    .bind(ids.parent)
    .bind(ids.recipient)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO mentions (status_id, account_id, silent, created_at, updated_at) \
         VALUES ($1, $2, FALSE, now(), now())",
    )
    .bind(ids.parent)
    .bind(ids.sender)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO statuses (id, account_id, text, visibility, in_reply_to_id, created_at, updated_at) \
         VALUES ($1, $2, 'hi back', 3, $3, now(), now())",
    )
    .bind(ids.status)
    .bind(ids.sender)
    .bind(ids.parent)
    .execute(&pool)
    .await
    .unwrap();

    let target = TargetStatus {
        id: ids.status,
        visibility: 3,
        in_reply_to_id: Some(ids.parent),
        conversation_id: None,
    };
    let facts = gather_facts(&pool, &subject(ids, "mention", Some(target)), now)
        .await
        .unwrap();
    assert!(
        facts.response_to_recipient,
        "the recipient started this thread, so the reply is a response"
    );
    assert!(!facts.filter());

    let orphan = TargetStatus {
        id: ids.status,
        visibility: 3,
        in_reply_to_id: None,
        conversation_id: None,
    };
    let facts = gather_facts(&pool, &subject(ids, "mention", Some(orphan)), now)
        .await
        .unwrap();
    assert!(!facts.response_to_recipient);
    assert!(
        facts.filter(),
        "the default policy filters a cold private mention"
    );

    // The worker reads the same facts from the status row: `visibility` is an `integer` column,
    // and reading it as a smallint failed every mention, like, boost and quote notification.
    let read = target_status_facts(&pool, ids.status)
        .await
        .expect("the status row decodes")
        .expect("the status exists");
    assert_eq!(read.visibility, 3);
    assert_eq!(read.in_reply_to_id, Some(ids.parent));

    cleanup(&pool, ids).await;
}
