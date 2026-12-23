use mastodon::models::account::{self, AccountAttributes, AccountRow};
use mastodon::models::keypair;
use mastodon::vendor::active_record_encryption;
use sqlx::PgPool;

async fn cleanup(pool: &PgPool, usernames: &[&str]) {
    let _ = sqlx::query("DELETE FROM accounts WHERE username = ANY($1)")
        .bind(usernames)
        .execute(pool)
        .await;
}

#[tokio::test]
async fn creating_a_local_account_generates_a_keypair() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    cleanup(&pool, &["persist_local"]).await;

    let created = AccountRow::create(
        &pool,
        &AccountAttributes {
            username: Some("persist_local".into()),
            ..AccountAttributes::default()
        },
    )
    .await
    .expect("a valid local account is created");

    assert!(created.id > 0, "the id comes from the snowflake path");
    assert!(created.is_local());
    assert!(created.public_key.is_empty() && created.private_key.is_none());

    let keypairs = keypair::for_account(&pool, created.id)
        .await
        .expect("keypairs load");
    assert_eq!(keypairs.len(), 1, "before_create :generate_keys ran");
    let generated = &keypairs[0];
    assert_eq!(generated.key_type, keypair::TYPE_RSA);
    assert!(generated
        .local_fragment
        .as_deref()
        .is_some_and(|fragment| fragment.starts_with("#rsa-")));
    assert!(generated
        .public_key
        .starts_with("-----BEGIN PUBLIC KEY-----"));
    let encryption = active_record_encryption::Config::from_env(mastodon::config::env::process())
        .unwrap_or(active_record_encryption::Config {
            primary_key: String::new(),
            deterministic_key: String::new(),
            key_derivation_salt: String::new(),
        });
    generated
        .keypair(&encryption)
        .expect("the generated key is usable");

    cleanup(&pool, &["persist_local"]).await;
}

#[tokio::test]
async fn creating_a_remote_account_generates_no_keys() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    cleanup(&pool, &["persist_remote"]).await;

    let created = AccountRow::create(
        &pool,
        &AccountAttributes {
            username: Some("persist_remote".into()),
            domain: Some(Some("Remote.Example".into())),
            uri: Some("https://remote.example/users/persist_remote".into()),
            inbox_url: Some("https://remote.example/users/persist_remote/inbox".into()),
            ..AccountAttributes::default()
        },
    )
    .await
    .expect("a valid remote account is created");

    assert_eq!(
        created.domain.as_deref(),
        Some("remote.example"),
        "before_validation :normalize_domain lowercased it"
    );
    assert!(created.public_key.is_empty());
    assert!(created.private_key.is_none());

    cleanup(&pool, &["persist_remote"]).await;
}

/// ActivityPub's path for an account it hasn't seen before.
#[tokio::test]
async fn a_remote_account_is_inserted_whole() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    cleanup(&pool, &["persist_full", "persist_full2"]).await;

    let mut row = AccountRow::blank();
    row.username = "persist_full".into();
    row.domain = Some("full.example".into());
    row.uri = "https://full.example/users/persist_full".into();
    row.inbox_url = "https://full.example/users/persist_full/inbox".into();
    account::insert_full(&pool, &mut row)
        .await
        .expect("a new remote account is inserted");
    assert!(row.id > 0, "the id comes from timestamp_id: {}", row.id);
    assert_eq!(row.domain.as_deref(), Some("full.example"));

    let mut second = AccountRow::blank();
    second.username = "persist_full2".into();
    second.domain = Some("full.example".into());
    second.uri = "https://full.example/users/persist_full2".into();
    second.inbox_url = "https://full.example/users/persist_full2/inbox".into();
    account::insert_full(&pool, &mut second)
        .await
        .expect("a second one gets its own id");
    assert!(second.id > 0 && second.id != row.id);

    cleanup(&pool, &["persist_full", "persist_full2"]).await;
}

#[tokio::test]
async fn a_rejected_create_writes_nothing() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    cleanup(&pool, &["persist_rejected"]).await;

    let rejected = AccountRow::create(
        &pool,
        &AccountAttributes {
            username: Some("persist_rejected".into()),
            inbox_url: Some("https://example.com/inbox".into()),
            ..AccountAttributes::default()
        },
    )
    .await;
    assert!(rejected.is_err(), "a local account may not set inbox_url");

    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM accounts WHERE username = $1")
        .bind("persist_rejected")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 0);
}

#[tokio::test]
async fn a_duplicate_username_is_rejected_case_insensitively() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    cleanup(&pool, &["persist_dup", "PERSIST_DUP"]).await;

    AccountRow::create(
        &pool,
        &AccountAttributes {
            username: Some("persist_dup".into()),
            ..AccountAttributes::default()
        },
    )
    .await
    .unwrap();

    let duplicate = AccountRow::create(
        &pool,
        &AccountAttributes {
            username: Some("PERSIST_DUP".into()),
            ..AccountAttributes::default()
        },
    )
    .await;
    assert!(duplicate.is_err(), "the same name in another case is taken");

    let remote = AccountRow::create(
        &pool,
        &AccountAttributes {
            username: Some("persist_dup".into()),
            domain: Some(Some("remote.example".into())),
            uri: Some("https://remote.example/users/persist_dup".into()),
            inbox_url: Some("https://remote.example/users/persist_dup/inbox".into()),
            ..AccountAttributes::default()
        },
    )
    .await;
    assert!(remote.is_ok(), "the uniqueness scope includes the domain");

    cleanup(&pool, &["persist_dup", "PERSIST_DUP"]).await;
}

#[tokio::test]
async fn an_update_reports_the_two_tracked_changes() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    cleanup(&pool, &["persist_update"]).await;

    let mut account = AccountRow::create(
        &pool,
        &AccountAttributes {
            username: Some("persist_update".into()),
            ..AccountAttributes::default()
        },
    )
    .await
    .unwrap();

    let result = account
        .update(
            &pool,
            &AccountAttributes {
                display_name: Some("  Padded  ".into()),
                ..AccountAttributes::default()
            },
        )
        .await
        .unwrap();
    assert!(result.saved);
    assert!(!result.indexable_changed);
    assert!(!result.discoverable_changed);
    assert_eq!(
        account.display_name, "Padded",
        "before_validation :prepare_contents stripped it"
    );

    let result = account
        .update(
            &pool,
            &AccountAttributes {
                indexable: Some(true),
                ..AccountAttributes::default()
            },
        )
        .await
        .unwrap();
    assert!(result.indexable_changed);
    assert!(!result.discoverable_changed);

    let result = account
        .update(
            &pool,
            &AccountAttributes {
                discoverable: Some(Some(true)),
                ..AccountAttributes::default()
            },
        )
        .await
        .unwrap();
    assert!(!result.indexable_changed, "indexable did not move again");
    assert!(result.discoverable_changed);

    let reloaded = account::find(&pool, account.id).await.unwrap();
    assert_eq!(reloaded.display_name, "Padded");
    assert!(reloaded.indexable);
    assert_eq!(reloaded.discoverable, Some(true));

    cleanup(&pool, &["persist_update"]).await;
}

#[tokio::test]
async fn suspending_creates_a_deletion_request() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    let redis_url =
        std::env::var("TEST_REDIS_URL").unwrap_or_else(|_| "redis://127.0.0.1:6379".to_owned());
    let Ok(client) = redis::Client::open(redis_url) else {
        return;
    };
    let Ok(mut redis) = redis::aio::ConnectionManager::new(client).await else {
        eprintln!("skipping: Redis unavailable");
        return;
    };

    cleanup(&pool, &["persist_suspend"]).await;
    let mut account = AccountRow::create(
        &pool,
        &AccountAttributes {
            username: Some("persist_suspend".into()),
            ..AccountAttributes::default()
        },
    )
    .await
    .unwrap();

    let now = chrono::Utc::now().naive_utc();
    account
        .suspend(
            &pool,
            &mut redis,
            now,
            account::SuspensionOrigin::Local,
            false,
        )
        .await
        .unwrap();

    let requests: i64 =
        sqlx::query_scalar("SELECT count(*) FROM account_deletion_requests WHERE account_id = $1")
            .bind(account.id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(requests, 1);

    let reloaded = account::find(&pool, account.id).await.unwrap();
    assert!(reloaded.suspended_at.is_some());
    assert!(reloaded.decision(true).is_suspended_temporarily());
    assert!(!reloaded.decision(true).is_suspended_permanently());

    account.unsuspend(&pool, &mut redis).await.unwrap();
    let requests: i64 =
        sqlx::query_scalar("SELECT count(*) FROM account_deletion_requests WHERE account_id = $1")
            .bind(account.id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(requests, 0);
    let reloaded = account::find(&pool, account.id).await.unwrap();
    assert!(reloaded.suspended_at.is_none());
    assert!(reloaded.suspension_origin.is_none());

    let _ = sqlx::query("DELETE FROM account_deletion_requests WHERE account_id = $1")
        .bind(account.id)
        .execute(&pool)
        .await;
    cleanup(&pool, &["persist_suspend"]).await;
}

#[tokio::test]
async fn setting_tags_as_strings_is_a_difference_not_a_replace() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    cleanup(&pool, &["persist_tags"]).await;

    let account = AccountRow::create(
        &pool,
        &AccountAttributes {
            username: Some("persist_tags".into()),
            ..AccountAttributes::default()
        },
    )
    .await
    .unwrap();

    let names = |names: &[&str]| names.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>();

    account
        .set_tags_as_strings(&pool, &names(&["persistalpha", "persistbeta"]))
        .await
        .unwrap();
    let attached: Vec<String> = sqlx::query_scalar(
        "SELECT tags.name FROM tags JOIN accounts_tags ON accounts_tags.tag_id = tags.id \
         WHERE accounts_tags.account_id = $1 ORDER BY tags.name",
    )
    .bind(account.id)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(attached, vec!["persistalpha", "persistbeta"]);

    account
        .set_tags_as_strings(&pool, &names(&["persistbeta", "persistgamma"]))
        .await
        .unwrap();
    let attached: Vec<String> = sqlx::query_scalar(
        "SELECT tags.name FROM tags JOIN accounts_tags ON accounts_tags.tag_id = tags.id \
         WHERE accounts_tags.account_id = $1 ORDER BY tags.name",
    )
    .bind(account.id)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(attached, vec!["persistbeta", "persistgamma"]);

    let _ = sqlx::query("DELETE FROM accounts_tags WHERE account_id = $1")
        .bind(account.id)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM tags WHERE name LIKE 'persist%'")
        .execute(&pool)
        .await;
    cleanup(&pool, &["persist_tags"]).await;
}

#[tokio::test]
async fn the_feature_approval_policy_probe_gates_the_background_refresh() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    let redis_url =
        std::env::var("TEST_REDIS_URL").unwrap_or_else(|_| "redis://127.0.0.1:6379".to_owned());
    let Ok(client) = redis::Client::open(redis_url) else {
        return;
    };
    let Ok(mut redis) = redis::aio::ConnectionManager::new(client).await else {
        eprintln!("skipping: Redis unavailable");
        return;
    };

    cleanup(&pool, &["persist_probe_a", "persist_probe_b"]).await;

    let now = chrono::Utc::now();
    for (username, policy) in [("persist_probe_a", 0_i32), ("persist_probe_b", 0)] {
        sqlx::query(
            "INSERT INTO accounts (username, domain, uri, feature_approval_policy, \
             last_webfingered_at, created_at, updated_at) \
             VALUES ($1, 'probe.example', 'https://probe.example/users/' || $1, $2, $3, \
             (now() AT TIME ZONE 'UTC'), (now() AT TIME ZONE 'UTC'))",
        )
        .bind(username)
        .bind(policy)
        .bind(now.naive_utc())
        .execute(&pool)
        .await
        .unwrap();
    }

    let key = "feature_approval_policy_availability:probe.example";
    mastodon::config::cache::delete(&mut redis, key)
        .await
        .unwrap();

    let subject: mastodon::models::account::AccountRow =
        sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {} FROM accounts WHERE username = 'persist_probe_a'",
            mastodon::models::account::COLUMNS
        )))
        .fetch_one(&pool)
        .await
        .unwrap();

    assert!(
        !subject
            .needs_background_refresh(&pool, &mut redis, now.timestamp())
            .await
            .unwrap(),
        "nothing on the domain has been upgraded, so there is nothing to learn"
    );

    sqlx::query(
        "UPDATE accounts SET feature_approval_policy = 1 WHERE username = 'persist_probe_b'",
    )
    .execute(&pool)
    .await
    .unwrap();
    mastodon::config::cache::delete(&mut redis, key)
        .await
        .unwrap();

    assert!(
        subject
            .needs_background_refresh(&pool, &mut redis, now.timestamp())
            .await
            .unwrap(),
        "a peer with a non-default policy proves the server was upgraded"
    );

    let upgraded: mastodon::models::account::AccountRow =
        sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {} FROM accounts WHERE username = 'persist_probe_b'",
            mastodon::models::account::COLUMNS
        )))
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(
        !upgraded
            .needs_background_refresh(&pool, &mut redis, now.timestamp())
            .await
            .unwrap(),
        "feature_approval_policy.zero? is checked BEFORE the probe"
    );

    let local = mastodon::models::account::AccountRow::create(
        &pool,
        &AccountAttributes {
            username: Some("persist_probe_local".into()),
            ..AccountAttributes::default()
        },
    )
    .await
    .unwrap();
    assert!(!local
        .needs_background_refresh(&pool, &mut redis, now.timestamp())
        .await
        .unwrap());

    mastodon::config::cache::delete(&mut redis, key)
        .await
        .unwrap();
    cleanup(
        &pool,
        &["persist_probe_a", "persist_probe_b", "persist_probe_local"],
    )
    .await;
}

#[tokio::test]
async fn preassigned_attachment_changes_are_persisted() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    cleanup(&pool, &["persist_preassigned_media"]).await;

    let mut account = AccountRow::create(
        &pool,
        &AccountAttributes {
            username: Some("persist_preassigned_media".into()),
            ..AccountAttributes::default()
        },
    )
    .await
    .unwrap();

    account.avatar_content_type = Some("image/png".into());
    account.avatar_file_name = Some("profile.png".into());
    account.avatar_file_size = Some(123);
    account.avatar_updated_at = Some(chrono::Utc::now().naive_utc());
    account.avatar_storage_schema_version = Some(1);

    let result = account
        .update_preassigned(&pool, &AccountAttributes::default())
        .await
        .unwrap();
    assert!(result.saved);

    let mut reloaded = account::find(&pool, account.id).await.unwrap();
    assert_eq!(reloaded.avatar_content_type.as_deref(), Some("image/png"));
    assert_eq!(reloaded.avatar_file_name.as_deref(), Some("profile.png"));
    assert_eq!(reloaded.avatar_file_size, Some(123));
    assert!(reloaded.avatar_updated_at.is_some());
    assert_eq!(reloaded.avatar_storage_schema_version, Some(1));

    reloaded.clear_avatar();
    let result = reloaded
        .update_preassigned(&pool, &AccountAttributes::default())
        .await
        .unwrap();
    assert!(result.saved);

    let cleared = account::find(&pool, account.id).await.unwrap();
    assert!(cleared.avatar_content_type.is_none());
    assert!(cleared.avatar_file_name.is_none());
    assert!(cleared.avatar_file_size.is_none());
    assert!(cleared.avatar_updated_at.is_none());

    cleanup(&pool, &["persist_preassigned_media"]).await;
}

#[tokio::test]
async fn a_no_op_update_writes_nothing() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    cleanup(&pool, &["persist_noop"]).await;

    let mut account = AccountRow::create(
        &pool,
        &AccountAttributes {
            username: Some("persist_noop".into()),
            display_name: Some("Name".into()),
            ..AccountAttributes::default()
        },
    )
    .await
    .unwrap();
    let before = account::find(&pool, account.id).await.unwrap();

    let result = account
        .update(&pool, &AccountAttributes::default())
        .await
        .unwrap();
    assert!(!result.saved, "an empty update performs no SQL");

    let result = account
        .update(
            &pool,
            &AccountAttributes {
                display_name: Some("Name".into()),
                ..AccountAttributes::default()
            },
        )
        .await
        .unwrap();
    assert!(!result.saved, "assigning the current value is not a change");

    let after = account::find(&pool, account.id).await.unwrap();
    assert_eq!(
        after.updated_at, before.updated_at,
        "updated_at did not move"
    );

    cleanup(&pool, &["persist_noop"]).await;
}
