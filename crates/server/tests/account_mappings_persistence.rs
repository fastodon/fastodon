use mastodon::models::account;
use sqlx::PgPool;

const VIEWER: i64 = 9_694_000_001;
const OTHER: i64 = 9_694_000_002;

async fn cleanup(pool: &PgPool) {
    let accounts = vec![VIEWER, OTHER];
    for table in [
        "follows",
        "follow_requests",
        "blocks",
        "mutes",
        "account_pins",
        "account_notes",
    ] {
        let _ = sqlx::query(sqlx::AssertSqlSafe(format!(
            "DELETE FROM {table} WHERE account_id = ANY($1) OR target_account_id = ANY($1)"
        )))
        .bind(&accounts)
        .execute(pool)
        .await;
    }
    let _ = sqlx::query("DELETE FROM account_domain_blocks WHERE account_id = ANY($1)")
        .bind(&accounts)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id = ANY($1)")
        .bind(&accounts)
        .execute(pool)
        .await;
}

#[tokio::test]
async fn every_relationship_map_is_keyed_the_right_way_round() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    cleanup(&pool).await;

    sqlx::query(
        "INSERT INTO accounts (id, username, domain, uri, created_at, updated_at) \
         VALUES ($1, 'mapviewer', NULL, NULL, now(), now()), \
                ($2, 'mapother', 'other.example', 'https://other.example/u/1', now(), now())",
    )
    .bind(VIEWER)
    .bind(OTHER)
    .execute(&pool)
    .await
    .unwrap();

    sqlx::query(
        "INSERT INTO follows (account_id, target_account_id, show_reblogs, notify, languages, \
                              created_at, updated_at) \
         VALUES ($1, $2, FALSE, TRUE, ARRAY['en','fr'], now(), now())",
    )
    .bind(VIEWER)
    .bind(OTHER)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO blocks (account_id, target_account_id, created_at, updated_at) \
         VALUES ($1, $2, now(), now())",
    )
    .bind(VIEWER)
    .bind(OTHER)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO mutes (account_id, target_account_id, hide_notifications, created_at, updated_at) \
         VALUES ($1, $2, FALSE, now(), now())",
    )
    .bind(VIEWER)
    .bind(OTHER)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO account_pins (account_id, target_account_id, created_at, updated_at) \
         VALUES ($1, $2, now(), now())",
    )
    .bind(VIEWER)
    .bind(OTHER)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO account_notes (account_id, target_account_id, comment, created_at, updated_at) \
         VALUES ($1, $2, 'a private note', now(), now())",
    )
    .bind(VIEWER)
    .bind(OTHER)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO account_domain_blocks (account_id, domain, created_at, updated_at) \
         VALUES ($1, 'other.example', now(), now())",
    )
    .bind(VIEWER)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO follow_requests (account_id, target_account_id, show_reblogs, notify, \
                                      created_at, updated_at) \
         VALUES ($2, $1, TRUE, FALSE, now(), now())",
    )
    .bind(VIEWER)
    .bind(OTHER)
    .execute(&pool)
    .await
    .unwrap();

    let targets = [OTHER];
    let domains = ["other.example".to_owned()];

    let following = account::following_map(&pool, &targets, VIEWER)
        .await
        .unwrap();
    let settings = following.get(&OTHER).expect("viewer follows other");
    assert!(!settings.reblogs, "show_reblogs FALSE must survive");
    assert!(settings.notify);
    assert_eq!(
        settings.languages.as_deref(),
        Some(["en".to_owned(), "fr".to_owned()].as_slice())
    );
    assert!(
        account::following_map(&pool, &targets, OTHER)
            .await
            .unwrap()
            .is_empty(),
        "following is keyed by target — the reverse must be empty"
    );

    assert!(account::blocking_map(&pool, &targets, VIEWER)
        .await
        .unwrap()
        .contains(&OTHER));
    assert!(
        account::blocking_map(&pool, &targets, OTHER)
            .await
            .unwrap()
            .is_empty(),
        "a block is one-directional and blocking_map must not invert it"
    );

    assert!(
        account::followed_by_map(&pool, &targets, VIEWER)
            .await
            .unwrap()
            .is_empty(),
        "nobody follows the viewer"
    );
    assert!(
        account::followed_by_map(&pool, &[VIEWER], OTHER)
            .await
            .unwrap()
            .contains(&VIEWER),
        "the viewer follows other, so from other's side the viewer is a follower"
    );
    assert!(account::blocked_by_map(&pool, &[VIEWER], OTHER)
        .await
        .unwrap()
        .contains(&VIEWER));
    assert!(account::requested_by_map(&pool, &targets, VIEWER)
        .await
        .unwrap()
        .contains(&OTHER));
    assert!(
        account::requested_map(&pool, &targets, VIEWER)
            .await
            .unwrap()
            .is_empty(),
        "the viewer requested nothing — only the reverse exists"
    );

    let muting = account::muting_map(&pool, &targets, VIEWER).await.unwrap();
    assert!(!muting.get(&OTHER).expect("mute").notifications);
    assert!(account::endorsed_map(&pool, &targets, VIEWER)
        .await
        .unwrap()
        .contains(&OTHER));
    assert_eq!(
        account::account_note_map(&pool, &targets, VIEWER)
            .await
            .unwrap()
            .get(&OTHER)
            .map(String::as_str),
        Some("a private note")
    );
    assert!(
        account::domain_blocking_map_by_domain(&pool, &domains, VIEWER)
            .await
            .unwrap()
            .contains("other.example")
    );

    let partial = account::preload_relations(&pool, VIEWER, &targets, &domains, true)
        .await
        .unwrap();
    assert!(partial.following.contains_key(&OTHER));
    assert!(partial.blocking.is_none());
    assert!(partial.muting.is_none());
    assert!(partial.domain_blocking_by_domain.is_none());

    let full = account::preload_relations(&pool, VIEWER, &targets, &domains, false)
        .await
        .unwrap();
    assert!(full.blocking.expect("blocking").contains(&OTHER));
    assert!(full.muting.expect("muting").contains_key(&OTHER));
    assert!(full
        .domain_blocking_by_domain
        .expect("domains")
        .contains("other.example"));

    cleanup(&pool).await;
}

#[tokio::test]
async fn the_plain_readers_match_their_ruby_spelling() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    let viewer = VIEWER + 1_000;
    let _ = sqlx::query("DELETE FROM accounts WHERE id = $1")
        .bind(viewer)
        .execute(&pool)
        .await;
    sqlx::query(
        "INSERT INTO accounts (id, username, domain, uri, inbox_url, shared_inbox_url, \
                               protocol, created_at, updated_at) \
         VALUES ($1, 'plainreader', 'plain.example', 'https://plain.example/users/x', \
                 'https://plain.example/inbox', '', 1, now(), now())",
    )
    .bind(viewer)
    .execute(&pool)
    .await
    .unwrap();

    let row = account::find(&pool, viewer).await.unwrap();
    assert_eq!(row.to_param(), "plainreader");
    assert_eq!(row.object_type(), "person");
    assert_eq!(row.to_log_human_identifier(), "plainreader@plain.example");
    assert_eq!(row.preferred_inbox_url(), "https://plain.example/inbox");
    assert_eq!(row.synchronization_uri_prefix(), "https://plain.example/");
    assert_eq!(row.local_followers_count(&pool).await.unwrap(), 0);
    assert_eq!(row.previous_strikes_count(&pool).await.unwrap(), 0);
    assert!(row.is_trendable(true));
    assert!(!row.is_trendable(false));
    assert!(account::inboxes(&pool)
        .await
        .unwrap()
        .contains(&"https://plain.example/inbox".to_owned()));

    let _ = sqlx::query("DELETE FROM accounts WHERE id = $1")
        .bind(viewer)
        .execute(&pool)
        .await;
}
