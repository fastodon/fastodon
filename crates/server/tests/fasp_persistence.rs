use chrono::{Duration, Utc};
use mastodon::models::fasp::capability::{self, Capability, Remote, Values};
use mastodon::models::fasp::provider::Provider;
use mastodon::models::fasp::subscription::Subscription;
use sqlx::PgPool;

const FIRST: i64 = 9_699_000_001;

async fn connect() -> Option<(PgPool, redis::aio::ConnectionManager)> {
    crate::support::db::pg_and_redis("redis://127.0.0.1:6379/5").await
}

/// Removes the providers `ids` (each test owns its own, as the tests run concurrently).
async fn cleanup(pool: &PgPool, ids: std::ops::RangeInclusive<i64>) {
    for table in [
        "fasp_backfill_requests",
        "fasp_debug_callbacks",
        "fasp_subscriptions",
        "fasp_capabilities",
    ] {
        let _ = sqlx::query(sqlx::AssertSqlSafe(format!(
            "DELETE FROM {table} WHERE fasp_provider_id BETWEEN $1 AND $2"
        )))
        .bind(ids.start())
        .bind(ids.end())
        .execute(pool)
        .await;
    }
    let _ = sqlx::query("DELETE FROM fasp_providers WHERE id BETWEEN $1 AND $2")
        .bind(ids.start())
        .bind(ids.end())
        .execute(pool)
        .await;
}

async fn provider(pool: &PgPool, id: i64, confirmed: bool) -> Provider {
    sqlx::query(
        "INSERT INTO fasp_providers \
         (id,name,base_url,remote_identifier,provider_public_key_pem,server_private_key_pem,\
          confirmed,created_at,updated_at) \
         VALUES ($1,'p','https://fasp' || $1 || '.persistence.example','rid','pem','pem',$2,\
                 now(),now())",
    )
    .bind(id)
    .bind(confirmed)
    .execute(pool)
    .await
    .unwrap();
    Provider::find(pool, id).await.unwrap()
}

async fn capability(pool: &PgPool, provider_id: i64, name: &str, version: &str, enabled: bool) {
    let mut connection = pool.acquire().await.unwrap();
    capability::insert(
        &mut connection,
        provider_id,
        &Values {
            enabled: Some(enabled),
            name: Some(name.to_owned()),
            version: Some(version.to_owned()),
        },
        Utc::now(),
    )
    .await
    .unwrap();
}

async fn capabilities(pool: &PgPool, provider_id: i64) -> Vec<(String, String, bool)> {
    let mut listed: Vec<(String, String, bool)> = Capability::for_provider(pool, provider_id)
        .await
        .unwrap()
        .into_iter()
        .map(|capability| (capability.name, capability.version, capability.enabled))
        .collect();
    listed.sort();
    listed
}

fn listed(entries: &[(&str, &str, bool)]) -> Vec<(String, String, bool)> {
    entries
        .iter()
        .map(|(name, version, enabled)| ((*name).to_owned(), (*version).to_owned(), *enabled))
        .collect()
}

#[tokio::test]
async fn update_info_records_the_info_and_syncs_the_capabilities_in_one_transaction() {
    let Some((pool, _redis)) = connect().await else {
        return;
    };
    let ids = FIRST..=FIRST + 1;
    cleanup(&pool, ids.clone()).await;

    let subject = provider(&pool, FIRST, false).await;
    capability(&pool, FIRST, "trends", "0.1", true).await;
    capability(&pool, FIRST, "gone", "1", true).await;

    let info = serde_json::json!({
        "privacyPolicy": [{ "url": "https://fasp.persistence.example/privacy", "language": "en" }],
        "signInUrl": "https://fasp.persistence.example/sign_in",
        "contactEmail": "fasp@persistence.example",
        "fediverseAccount": "@fasp@persistence.example",
        "capabilities": [
            { "id": "trends", "version": "0.1" },
            { "id": "callback", "version": "0.1" },
        ],
    });
    let now = Utc::now();
    let recorded = subject
        .record_info(&pool, Some(&info), true, now)
        .await
        .unwrap();
    assert!(recorded.confirmed);
    assert_eq!(
        recorded.sign_in_url.as_deref(),
        Some("https://fasp.persistence.example/sign_in")
    );
    assert_eq!(
        recorded.contact_email.as_deref(),
        Some("fasp@persistence.example")
    );
    assert_eq!(
        recorded.fediverse_account.as_deref(),
        Some("@fasp@persistence.example")
    );
    assert_eq!(
        recorded.privacy_policy.as_ref(),
        Some(&info["privacyPolicy"])
    );
    // The unlisted capability is dropped, a listed one keeps its state, a new one is disabled.
    assert_eq!(
        capabilities(&pool, FIRST).await,
        listed(&[("callback", "0.1", false), ("trends", "0.1", true)])
    );

    // `save!` without a changed attribute leaves `updated_at` alone.
    let again = recorded
        .record_info(&pool, Some(&info), true, now + Duration::hours(1))
        .await
        .unwrap();
    assert_eq!(again.updated_at, recorded.updated_at);

    // Anything but an object, and a capability the NOT NULL `name` refuses, write nothing.
    let pending = provider(&pool, FIRST + 1, false).await;
    capability(&pool, FIRST + 1, "kept", "1", true).await;
    assert!(pending.record_info(&pool, None, true, now).await.is_err());
    assert!(pending
        .record_info(&pool, Some(&serde_json::json!([])), true, now)
        .await
        .is_err());
    let nameless = serde_json::json!({ "capabilities": [{ "version": "1" }] });
    assert!(pending
        .record_info(&pool, Some(&nameless), true, now)
        .await
        .is_err());
    assert!(!Provider::find(&pool, FIRST + 1).await.unwrap().confirmed);
    assert_eq!(
        capabilities(&pool, FIRST + 1).await,
        listed(&[("kept", "1", true)])
    );

    cleanup(&pool, ids).await;
}

#[tokio::test]
async fn the_capability_scopes_join_the_enabled_rows() {
    let Some((pool, _redis)) = connect().await else {
        return;
    };
    let ids = FIRST + 2..=FIRST + 4;
    cleanup(&pool, ids.clone()).await;

    let sharing = provider(&pool, FIRST + 2, true).await;
    capability(&pool, FIRST + 2, "data_sharing", "0.1", true).await;
    capability(&pool, FIRST + 2, "data_sharing", "1.0", true).await;
    let disabled = provider(&pool, FIRST + 3, true).await;
    capability(&pool, FIRST + 3, "data_sharing", "0.1", false).await;
    let unconfirmed = provider(&pool, FIRST + 4, false).await;
    capability(&pool, FIRST + 4, "callback", "0.1", true).await;

    assert!(sharing
        .is_capability_enabled(&pool, "data_sharing")
        .await
        .unwrap());
    assert!(!sharing
        .is_capability_enabled(&pool, "callback")
        .await
        .unwrap());
    assert!(!disabled
        .is_capability_enabled(&pool, "data_sharing")
        .await
        .unwrap());
    // `return false unless confirmed?`
    assert!(!unconfirmed
        .is_capability_enabled(&pool, "callback")
        .await
        .unwrap());

    // `joins(:fasp_capabilities)` yields the provider once per enabled version.
    let providers: Vec<i64> = Provider::with_capability(&pool, "data_sharing")
        .await
        .unwrap()
        .into_iter()
        .map(|provider| provider.id)
        .filter(|id| ids.contains(id))
        .collect();
    assert_eq!(providers, vec![FIRST + 2, FIRST + 2]);

    for provider_id in [FIRST + 2, FIRST + 3] {
        sqlx::query(
            "INSERT INTO fasp_subscriptions \
             (fasp_provider_id,category,subscription_type,max_batch_size,created_at,updated_at) \
             VALUES ($1,'account','lifecycle',10,now(),now())",
        )
        .bind(provider_id)
        .execute(&pool)
        .await
        .unwrap();
    }
    let subscribed: Vec<i64> =
        Subscription::active_category_and_type(&pool, "account", "lifecycle")
            .await
            .unwrap()
            .into_iter()
            .map(|subscription| subscription.fasp_provider_id)
            .filter(|id| ids.contains(id))
            .collect();
    assert_eq!(subscribed, vec![FIRST + 2, FIRST + 2]);
    assert!(
        Subscription::active_category_and_type(&pool, "content", "lifecycle")
            .await
            .unwrap()
            .iter()
            .all(|subscription| !ids.contains(&subscription.fasp_provider_id))
    );

    cleanup(&pool, ids).await;
}

#[tokio::test]
async fn a_capability_saves_without_the_provider_unless_enabled_changes_and_destroy_clears_dependents(
) {
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    let ids = FIRST + 5..=FIRST + 5;
    cleanup(&pool, ids.clone()).await;

    let subject = provider(&pool, FIRST + 5, true).await;
    capability(&pool, FIRST + 5, "trends", "0.1", true).await;
    let record = Capability::for_provider(&pool, FIRST + 5)
        .await
        .unwrap()
        .remove(0);

    // Only a change of `enabled` reaches the provider; this provider is unreachable, so the
    // saves below prove no request is made.
    let environment = mastodon::app::lib::request::Environment {
        user_agent: "Mastodon/test".to_owned(),
        transport: mastodon::app::lib::request::Transport::default(),
        exceptions: Vec::new(),
    };
    let mut remote = Remote {
        pool: &pool,
        redis: &mut redis,
        environment: &environment,
        now: Utc::now() + Duration::hours(1),
    };
    let mut connection = pool.acquire().await.unwrap();
    let unchanged = record
        .save(&mut connection, &mut remote, &subject, &record.values())
        .await
        .unwrap();
    assert_eq!(unchanged, record);
    let renamed = record
        .save(
            &mut connection,
            &mut remote,
            &subject,
            &Values {
                version: Some("0.2".to_owned()),
                ..record.values()
            },
        )
        .await
        .unwrap();
    assert_eq!(renamed.version, "0.2");
    assert!(renamed.enabled);
    assert!(renamed.updated_at > record.updated_at);

    // A capability needs a name.
    assert!(capability::insert(
        &mut connection,
        FIRST + 5,
        &Values {
            version: Some("1".to_owned()),
            ..Values::new_record()
        },
        Utc::now(),
    )
    .await
    .is_err());
    drop(connection);

    sqlx::query(
        "INSERT INTO fasp_subscriptions \
         (fasp_provider_id,category,subscription_type,max_batch_size,created_at,updated_at) \
         VALUES ($1,'content','trends',10,now(),now())",
    )
    .bind(FIRST + 5)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO fasp_debug_callbacks (fasp_provider_id,ip,request_body,created_at,updated_at) \
         VALUES ($1,'203.0.113.5','{}',now(),now())",
    )
    .bind(FIRST + 5)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO fasp_backfill_requests (fasp_provider_id,category,created_at,updated_at) \
         VALUES ($1,'content',now(),now())",
    )
    .bind(FIRST + 5)
    .execute(&pool)
    .await
    .unwrap();

    subject.destroy(&pool).await.unwrap();
    for table in [
        "fasp_backfill_requests",
        "fasp_debug_callbacks",
        "fasp_subscriptions",
        "fasp_capabilities",
    ] {
        let remaining: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT COUNT(*) FROM {table} WHERE fasp_provider_id = $1"
        )))
        .bind(FIRST + 5)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(remaining, 0, "{table}");
    }
    assert!(Provider::find(&pool, FIRST + 5).await.is_err());

    cleanup(&pool, ids).await;
}
