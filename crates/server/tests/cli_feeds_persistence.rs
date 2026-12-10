use chrono::{TimeZone, Utc};
use mastodon::support::mastodon::cli::feeds::{self, BuildOptions, BuildOutcome, Summary};
use redis::aio::ConnectionManager;
use redis::AsyncCommands;
use serde_json::Value;
use sqlx::PgPool;

const ACTIVE: i64 = 9_846_100_001;
const INACTIVE: i64 = 9_846_100_002;
const UNCONFIRMED: i64 = 9_846_100_003;
const SUSPENDED: i64 = 9_846_100_004;
const ACTIVE_LIST: i64 = 9_846_200_001;
const INACTIVE_LIST: i64 = 9_846_200_002;
const SUSPENDED_LIST: i64 = 9_846_200_003;
const ACCOUNTS: [i64; 4] = [ACTIVE, INACTIVE, UNCONFIRMED, SUSPENDED];
const LISTS: [i64; 3] = [ACTIVE_LIST, INACTIVE_LIST, SUSPENDED_LIST];

async fn connect() -> Option<(PgPool, ConnectionManager)> {
    crate::support::db::pg_and_redis("redis://127.0.0.1:6379").await
}

async fn cleanup(pool: &PgPool, redis: &mut ConnectionManager) {
    let _ = sqlx::query("DELETE FROM lists WHERE id=ANY($1)")
        .bind(&LISTS[..])
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id=ANY($1)")
        .bind(&ACCOUNTS[..])
        .execute(pool)
        .await;
    let mut keys = ACCOUNTS
        .iter()
        .map(|id| format!("feed:home:{id}"))
        .chain(LISTS.iter().map(|id| format!("feed:list:{id}")))
        .collect::<Vec<_>>();
    keys.extend([
        "feed:home:garbage".to_owned(),
        "cli-feed-clear:home".to_owned(),
        "cli-feed-clear:list".to_owned(),
        "cli-feed-survivor:home".to_owned(),
    ]);
    redis.del::<_, ()>(keys).await.unwrap();
}

#[tokio::test]
async fn feeds_cli_matches_ruby_scope_messages_and_safe_redis_cleanup() {
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    cleanup(&pool, &mut redis).await;
    let now = Utc.with_ymd_and_hms(2026, 8, 9, 12, 0, 0).unwrap();
    let active_days = mastodon::models::user::active_duration_days();
    let cutoff = now - chrono::Duration::days(active_days);
    let baseline: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM accounts INNER JOIN users ON users.account_id=accounts.id \
         WHERE users.confirmed_at IS NOT NULL AND users.current_sign_in_at >= $1 \
           AND accounts.suspended_at IS NULL",
    )
    .bind(cutoff.naive_utc())
    .fetch_one(&pool)
    .await
    .unwrap();

    for (id, username, suspended) in [
        (ACTIVE, "cli-feed-active", false),
        (INACTIVE, "cli-feed-inactive", false),
        (UNCONFIRMED, "cli-feed-unconfirmed", false),
        (SUSPENDED, "cli-feed-suspended", true),
    ] {
        sqlx::query(
            "INSERT INTO accounts (id,username,suspended_at,created_at,updated_at) \
             VALUES ($1,$2,CASE WHEN $3 THEN now() ELSE NULL END,now(),now())",
        )
        .bind(id)
        .bind(username)
        .bind(suspended)
        .execute(&pool)
        .await
        .unwrap();
    }
    for (id, account_id, confirmed, current_sign_in_at) in [
        (ACTIVE + 100, ACTIVE, true, now),
        (
            INACTIVE + 100,
            INACTIVE,
            true,
            cutoff - chrono::Duration::seconds(1),
        ),
        (UNCONFIRMED + 100, UNCONFIRMED, false, now),
        (SUSPENDED + 100, SUSPENDED, true, now),
    ] {
        sqlx::query(
            "INSERT INTO users \
             (id,account_id,email,confirmed_at,current_sign_in_at,created_at,updated_at) \
             VALUES ($1,$2,$3,CASE WHEN $4 THEN now() ELSE NULL END,$5,now(),now())",
        )
        .bind(id)
        .bind(account_id)
        .bind(format!("{id}@cli-feed.example"))
        .bind(confirmed)
        .bind(current_sign_in_at.naive_utc())
        .execute(&pool)
        .await
        .unwrap();
    }
    for (id, account_id) in [
        (ACTIVE_LIST, ACTIVE),
        (INACTIVE_LIST, INACTIVE),
        (SUSPENDED_LIST, SUSPENDED),
    ] {
        sqlx::query(
            "INSERT INTO lists \
             (id,account_id,title,replies_policy,exclusive,created_at,updated_at) \
             VALUES ($1,$2,'CLI feed',0,false,now(),now())",
        )
        .bind(id)
        .bind(account_id)
        .execute(&pool)
        .await
        .unwrap();
    }

    let options = BuildOptions {
        dry_run: true,
        ..BuildOptions::default()
    };
    let outcome = feeds::build(&pool, None, None, &options, now)
        .await
        .unwrap();
    let BuildOutcome::All(summary) = outcome else {
        panic!("expected all-account build");
    };
    assert_eq!(summary.processed as i64, baseline + 1);
    assert!(matches!(
        feeds::build(&pool, None, Some("CLI-FEED-ACTIVE"), &options, now)
            .await
            .unwrap(),
        BuildOutcome::Single
    ));
    assert!(matches!(
        feeds::build(&pool, None, Some("missing"), &options, now).await,
        Err(feeds::Error::NoSuchAccount)
    ));
    assert!(matches!(
        feeds::build(&pool, None, Some(" "), &options, now).await,
        Err(feeds::Error::NoAccounts)
    ));
    assert!(matches!(
        feeds::build(
            &pool,
            None,
            None,
            &BuildOptions {
                concurrency: 0,
                dry_run: true,
                ..BuildOptions::default()
            },
            now
        )
        .await,
        Err(feeds::Error::InvalidConcurrency)
    ));

    let fixture: Value = serde_json::from_str(include_str!("fixtures/cli_feeds.json")).unwrap();
    assert_eq!(
        format!(
            "{}\n",
            feeds::build_message(
                &BuildOutcome::All(Summary {
                    processed: 2,
                    errors: Vec::new()
                }),
                false
            )
        ),
        fixture["all"]
    );
    assert_eq!(
        format!("{}\n", feeds::build_message(&BuildOutcome::Single, true)),
        fixture["single_dry_run"]
    );

    let home_keys = ACCOUNTS
        .iter()
        .map(|id| format!("feed:home:{id}"))
        .chain(["feed:home:garbage".to_owned()])
        .collect::<Vec<_>>();
    let list_keys = LISTS
        .iter()
        .map(|id| format!("feed:list:{id}"))
        .collect::<Vec<_>>();
    for key in home_keys.iter().chain(&list_keys) {
        redis.set::<_, _, ()>(key, "feed").await.unwrap();
    }
    feeds::prune_home_keys(&pool, &mut redis, now, &home_keys)
        .await
        .unwrap();
    feeds::prune_list_keys(&pool, &mut redis, now, &list_keys)
        .await
        .unwrap();
    assert!(redis
        .exists::<_, bool>(format!("feed:home:{ACTIVE}"))
        .await
        .unwrap());
    assert!(redis
        .exists::<_, bool>(format!("feed:home:{SUSPENDED}"))
        .await
        .unwrap());
    assert!(!redis
        .exists::<_, bool>(format!("feed:home:{INACTIVE}"))
        .await
        .unwrap());
    assert!(!redis
        .exists::<_, bool>(format!("feed:home:{UNCONFIRMED}"))
        .await
        .unwrap());
    assert!(!redis.exists::<_, bool>("feed:home:garbage").await.unwrap());
    assert!(redis
        .exists::<_, bool>(format!("feed:list:{ACTIVE_LIST}"))
        .await
        .unwrap());
    assert!(redis
        .exists::<_, bool>(format!("feed:list:{SUSPENDED_LIST}"))
        .await
        .unwrap());
    assert!(!redis
        .exists::<_, bool>(format!("feed:list:{INACTIVE_LIST}"))
        .await
        .unwrap());

    redis
        .set::<_, _, ()>("cli-feed-clear:home", "feed")
        .await
        .unwrap();
    redis
        .set::<_, _, ()>("cli-feed-clear:list", "feed")
        .await
        .unwrap();
    redis
        .set::<_, _, ()>("cli-feed-survivor:home", "feed")
        .await
        .unwrap();
    feeds::clear_matching(&mut redis, "cli-feed-clear:*")
        .await
        .unwrap();
    assert!(!redis
        .exists::<_, bool>("cli-feed-clear:home")
        .await
        .unwrap());
    assert!(!redis
        .exists::<_, bool>("cli-feed-clear:list")
        .await
        .unwrap());
    assert!(redis
        .exists::<_, bool>("cli-feed-survivor:home")
        .await
        .unwrap());
    assert_eq!(
        format!(
            "{}\n{}\n",
            feeds::VACUUM_HOME_MESSAGE,
            feeds::VACUUM_LIST_MESSAGE
        ),
        fixture["vacuum"]
    );
    cleanup(&pool, &mut redis).await;
}
