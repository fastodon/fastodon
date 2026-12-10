use mastodon::error::AppError;
use mastodon::models::email_domain_block::EmailDomainBlockRow as Edb;
use mastodon::support::mastodon::cli::email_domain_blocks::{self, AddOptions, ListOptions};
use serde_json::Value;
use sqlx::PgPool;

async fn wipe(pool: &PgPool, prefix: &str) {
    let _ = sqlx::query("DELETE FROM email_domain_blocks WHERE domain LIKE $1")
        .bind(format!("{prefix}%"))
        .execute(pool)
        .await;
}

#[tokio::test]
async fn block_and_requires_approval_query_the_table() {
    const P: &str = "edba-";
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    wipe(&pool, P).await;

    Edb::create(&pool, "edba-blocked.com", false, None)
        .await
        .expect("create outright block");
    Edb::create(&pool, "edba-approval.com", true, None)
        .await
        .expect("create approval block");

    assert!(Edb::block(&pool, &["user@edba-blocked.com"]).await.unwrap());
    assert!(Edb::block(&pool, &["user@sub.edba-blocked.com"])
        .await
        .unwrap());
    assert!(!Edb::block(&pool, &["user@edba-clean.com"]).await.unwrap());
    assert!(!Edb::requires_approval(&pool, &["user@edba-blocked.com"])
        .await
        .unwrap());

    assert!(!Edb::block(&pool, &["user@edba-approval.com"])
        .await
        .unwrap());
    assert!(Edb::requires_approval(&pool, &["user@edba-approval.com"])
        .await
        .unwrap());

    assert!(Edb::block(&pool, &["a@b@edba-clean.com"]).await.unwrap());
    assert!(Edb::block(&pool, &[""]).await.unwrap());
    let empty: [&str; 0] = [];
    assert!(!Edb::block(&pool, &empty).await.unwrap());

    wipe(&pool, P).await;
}

#[tokio::test]
async fn scopes_and_create_validations() {
    const P: &str = "edbb-";
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    wipe(&pool, P).await;

    let parent = Edb::create(&pool, "edbb-parent.com", false, None)
        .await
        .unwrap();
    let child = Edb::create(&pool, "edbb-child.com", false, Some(parent.id))
        .await
        .unwrap();

    let parent_ids: Vec<i64> = Edb::parents(&pool)
        .await
        .unwrap()
        .into_iter()
        .map(|r| r.id)
        .collect();
    assert!(parent_ids.contains(&parent.id));
    assert!(!parent_ids.contains(&child.id));

    let matched: Vec<String> = Edb::matches_domain(&pool, "edbb-parent")
        .await
        .unwrap()
        .into_iter()
        .map(|r| r.domain)
        .collect();
    assert_eq!(matched, vec!["edbb-parent.com".to_owned()]);

    match Edb::create(&pool, "edbb-parent.com", false, None).await {
        Err(AppError::Validation(m)) => assert!(m.contains("already been taken"), "{m}"),
        other => panic!("expected uniqueness rejection, got {other:?}"),
    }
    assert!(matches!(
        Edb::create(&pool, "", false, None).await,
        Err(AppError::Validation(_))
    ));

    wipe(&pool, P).await;
}

#[tokio::test]
async fn block_with_history_ticks_matched_blocks() {
    use chrono::{TimeZone, Utc};
    use mastodon::models::email_domain_block::HistoryTick;
    use mastodon::models::trends_history::History;
    use redis::AsyncCommands;

    const P: &str = "edbh-";
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    wipe(&pool, P).await;

    let redis_url =
        std::env::var("TEST_REDIS_URL").unwrap_or_else(|_| "redis://127.0.0.1:6379".to_owned());
    let client = redis::Client::open(redis_url).unwrap();
    let mut redis = match redis::aio::ConnectionManager::new(client).await {
        Ok(redis) => redis,
        Err(_) => {
            eprintln!("skipping: Redis unavailable");
            return;
        }
    };

    let block = Edb::create(&pool, "edbh-blocked.com", false, None)
        .await
        .expect("create");
    let at = Utc.with_ymd_and_hms(2026, 7, 23, 12, 0, 0).unwrap();
    let day = History::new("email_domain_blocks", block.id).get(at);
    let _: usize = redis.del(day.uses_key()).await.unwrap();
    let _: usize = redis.del(day.accounts_key()).await.unwrap();

    let matched = Edb::block_with_history(
        &pool,
        &["user@edbh-blocked.com"],
        HistoryTick {
            redis: &mut redis,
            attempt_ip: "203.0.113.7",
            now: at,
        },
    )
    .await
    .unwrap();
    assert!(matched);
    assert_eq!(day.uses(&mut redis).await.unwrap(), 1);
    assert_eq!(day.accounts(&mut redis).await.unwrap(), 1);

    let matched = Edb::block_with_history(
        &pool,
        &["user@edbh-clean.com"],
        HistoryTick {
            redis: &mut redis,
            attempt_ip: "203.0.113.8",
            now: at,
        },
    )
    .await
    .unwrap();
    assert!(!matched);
    assert_eq!(day.uses(&mut redis).await.unwrap(), 1);

    let _: usize = redis.del(day.uses_key()).await.unwrap();
    let _: usize = redis.del(day.accounts_key()).await.unwrap();
    wipe(&pool, P).await;
}

fn add_output(summary: &email_domain_blocks::AddSummary) -> String {
    let mut lines = summary.messages.clone();
    lines.push(email_domain_blocks::add_summary(summary));
    format!("{}\n", lines.join("\n"))
}

fn remove_output(summary: &email_domain_blocks::RemoveSummary) -> String {
    let mut lines = summary.messages.clone();
    lines.push(email_domain_blocks::remove_summary(summary));
    format!("{}\n", lines.join("\n"))
}

#[tokio::test]
async fn cli_list_add_dns_and_remove_match_ruby_with_normalization_and_counts_fixed() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    let _ = sqlx::query(
        "DELETE FROM email_domain_blocks WHERE domain LIKE '%.cli-email-block.example'",
    )
    .execute(&pool)
    .await;
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/cli_email_domain_blocks.json")).unwrap();
    let blocked = Edb::create(&pool, "blocked.cli-email-block.example", false, None)
        .await
        .unwrap();
    Edb::create(
        &pool,
        "mx.blocked.cli-email-block.example",
        false,
        Some(blocked.id),
    )
    .await
    .unwrap();
    let approval = Edb::create(&pool, "approval.cli-email-block.example", true, None)
        .await
        .unwrap();
    Edb::create(
        &pool,
        "mx.approval.cli-email-block.example",
        true,
        Some(approval.id),
    )
    .await
    .unwrap();

    for (options, key) in [
        (ListOptions::default(), "list_all"),
        (
            ListOptions {
                only_blocked: true,
                only_with_approval: false,
            },
            "list_blocked",
        ),
        (
            ListOptions {
                only_blocked: false,
                only_with_approval: true,
            },
            "list_approval",
        ),
    ] {
        let lines = email_domain_blocks::list(&pool, options)
            .await
            .unwrap()
            .into_iter()
            .filter(|line| line.contains("cli-email-block.example"))
            .collect::<Vec<_>>();
        assert_eq!(format!("{}\n", lines.join("\n")), fixture[key]);
    }
    assert_eq!(
        email_domain_blocks::list(
            &pool,
            ListOptions {
                only_blocked: true,
                only_with_approval: true,
            },
        )
        .await
        .unwrap_err()
        .to_string(),
        fixture["list_conflict"]
    );

    let mixed = email_domain_blocks::add_with_resolver(
        &pool,
        &[
            "new.cli-email-block.example".to_owned(),
            "blocked.cli-email-block.example".to_owned(),
        ],
        AddOptions::default(),
        |_| async { Vec::new() },
    )
    .await
    .unwrap();
    assert_eq!(add_output(&mixed), fixture["add_mixed"]);
    let normalized = email_domain_blocks::add_with_resolver(
        &pool,
        &["BLOCKED.CLI-EMAIL-BLOCK.EXAMPLE".to_owned()],
        AddOptions::default(),
        |_| async { Vec::new() },
    )
    .await
    .unwrap();
    assert_eq!((normalized.processed, normalized.skipped), (0, 1));

    let dns = email_domain_blocks::add_with_resolver(
        &pool,
        &["dns.cli-email-block.example".to_owned()],
        AddOptions {
            with_dns_records: true,
            allow_with_approval: true,
        },
        |_| async {
            vec![
                "mx.new.cli-email-block.example".to_owned(),
                "mx.new.cli-email-block.example".to_owned(),
                "blocked.cli-email-block.example".to_owned(),
            ]
        },
    )
    .await
    .unwrap();
    assert_eq!(add_output(&dns), fixture["add_dns"]);
    let dns_parent = Edb::find_by_domain(&pool, "dns.cli-email-block.example")
        .await
        .unwrap()
        .unwrap();
    let dns_rows: Vec<(String, bool)> = sqlx::query_as(
        "SELECT domain,allow_with_approval FROM email_domain_blocks \
         WHERE id=$1 OR parent_id=$1 ORDER BY id",
    )
    .bind(dns_parent.id)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(serde_json::to_value(dns_rows).unwrap(), fixture["dns_rows"]);

    let removed = email_domain_blocks::remove(
        &pool,
        &[
            "DNS.CLI-EMAIL-BLOCK.EXAMPLE".to_owned(),
            "missing.cli-email-block.example".to_owned(),
        ],
    )
    .await
    .unwrap();
    assert_eq!(remove_output(&removed), fixture["remove"]);

    let tree = Edb::create(&pool, "tree.cli-email-block.example", false, None)
        .await
        .unwrap();
    let child = Edb::create(
        &pool,
        "child.tree.cli-email-block.example",
        false,
        Some(tree.id),
    )
    .await
    .unwrap();
    Edb::create(
        &pool,
        "grandchild.tree.cli-email-block.example",
        false,
        Some(child.id),
    )
    .await
    .unwrap();
    let removed = email_domain_blocks::remove(&pool, &["tree.cli-email-block.example".to_owned()])
        .await
        .unwrap();
    assert_eq!(removed.processed, 3);
    assert_eq!(
        email_domain_blocks::remove(&pool, &[])
            .await
            .unwrap_err()
            .to_string(),
        fixture["no_domains"]
    );
    let _ = sqlx::query(
        "DELETE FROM email_domain_blocks WHERE domain LIKE '%.cli-email-block.example'",
    )
    .execute(&pool)
    .await;
}
