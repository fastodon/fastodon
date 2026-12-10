use chrono::{TimeZone, Utc};
use mastodon::app::helpers::database_helper::Database;
use mastodon::app::lib::annual_report::{self, State};
use mastodon::config::env::RailsEnv;
use mastodon::models::async_refresh::{self, AsyncRefresh};
use mastodon::models::generated_annual_report::GeneratedAnnualReport;
use mastodon::models::setting;
use mastodon::vendor::psych::Value as Yaml;
use redis::aio::ConnectionManager;
use sqlx::PgPool;

const SETTINGS_YML: &str = include_str!("fixtures/settings.yml");
const SECRET: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const YEAR: i32 = 2019;

struct Fixture {
    account: i64,
    window: i64,
    suffix: &'static str,
}

impl Fixture {
    fn statuses(&self) -> Vec<i64> {
        let (first, _) = annual_report::source::year_as_snowflake_range(YEAR).unwrap();
        (0..8).map(|offset| first + self.window + offset).collect()
    }

    fn status(&self, offset: i64) -> i64 {
        annual_report::source::year_as_snowflake_range(YEAR)
            .unwrap()
            .0
            + self.window
            + offset
    }

    fn refresh_key(&self) -> String {
        annual_report::refresh_key(self.account, YEAR)
    }
}

fn defaults() -> Yaml {
    setting::default_settings(SETTINGS_YML, RailsEnv::Test).expect("settings.yml loads")
}

async fn connect() -> Option<(PgPool, ConnectionManager)> {
    crate::support::db::pg_and_redis("redis://127.0.0.1:6379/5").await
}

async fn cleanup(pool: &PgPool, redis: &mut ConnectionManager, fixture: &Fixture) {
    let _: Result<(), _> = redis::cmd("DEL")
        .arg(fixture.refresh_key())
        .query_async(redis)
        .await;
    let _ = sqlx::query("DELETE FROM statuses_tags WHERE status_id = ANY($1)")
        .bind(fixture.statuses())
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM status_stats WHERE status_id = ANY($1)")
        .bind(fixture.statuses())
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM statuses WHERE id = ANY($1)")
        .bind(fixture.statuses())
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM generated_annual_reports WHERE account_id = $1")
        .bind(fixture.account)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM follows WHERE target_account_id = $1")
        .bind(fixture.account)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id = $1")
        .bind(fixture.account)
        .execute(pool)
        .await;
}

async fn seed(pool: &PgPool, redis: &mut ConnectionManager, fixture: &Fixture) {
    cleanup(pool, redis, fixture).await;
    sqlx::query(
        "INSERT INTO accounts (id, username, domain, uri, created_at, updated_at) \
         VALUES ($1, $2, NULL, NULL, now(), now())",
    )
    .bind(fixture.account)
    .bind(format!("wrapped{}", fixture.suffix))
    .execute(pool)
    .await
    .expect("seed account");
}

async fn seed_public_status(pool: &PgPool, fixture: &Fixture, id: i64) {
    sqlx::query(
        "INSERT INTO statuses (id, account_id, text, visibility, created_at, updated_at) \
         VALUES ($1, $2, 'seed', 0, now(), now())",
    )
    .bind(id)
    .bind(fixture.account)
    .execute(pool)
    .await
    .expect("seed status");
}

async fn ttl(redis: &mut ConnectionManager, key: &str) -> i64 {
    redis::cmd("TTL")
        .arg(key)
        .query_async(redis)
        .await
        .expect("ttl")
}

#[tokio::test]
async fn an_async_refresh_lives_in_redis_and_is_addressed_by_a_signed_id() {
    let fixture = Fixture {
        account: 9_701_100_001,
        window: 0,
        suffix: "ar",
    };
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    seed(&pool, &mut redis, &fixture).await;

    let verifier = async_refresh::verifier(SECRET);
    let key = fixture.refresh_key();

    assert!(!AsyncRefresh::exists(&mut redis, &key)
        .await
        .expect("exists"));
    let absent = AsyncRefresh::new(&mut redis, &key).await.expect("new");
    assert_eq!(absent.status(), None);
    assert_eq!(absent.result_count(), None);
    assert!(!absent.is_running());

    let mut refresh = AsyncRefresh::create(&mut redis, &key, true)
        .await
        .expect("create");
    assert!(AsyncRefresh::exists(&mut redis, &key)
        .await
        .expect("exists"));
    assert_eq!(refresh.status(), Some("running"));
    assert_eq!(refresh.result_count(), Some(0));
    assert!(refresh.is_running());
    assert_eq!(
        ttl(&mut redis, &key).await,
        async_refresh::NEW_REFRESH_EXPIRATION_SECONDS
    );

    let id = refresh.id(&verifier);
    let found = AsyncRefresh::find(&mut redis, &verifier, &id)
        .await
        .expect("find")
        .expect("present");
    assert_eq!(found.redis_key(), key);
    assert_eq!(found.status(), Some("running"));

    assert!(AsyncRefresh::find(&mut redis, &verifier, "garbage")
        .await
        .expect("find")
        .is_none());
    let unsigned_other = verifier.generate_string("wrapstodon:0:1970");
    assert!(
        AsyncRefresh::find(&mut redis, &verifier, &unsigned_other)
            .await
            .expect("find")
            .is_none(),
        "a validly signed key with no redis entry is not found"
    );

    refresh
        .increment_result_count(&mut redis, 3)
        .await
        .expect("increment");
    assert_eq!(refresh.result_count(), Some(3));
    refresh
        .increment_result_count(&mut redis, 1)
        .await
        .expect("increment");
    assert_eq!(refresh.result_count(), Some(4));

    let json = refresh.to_json(&verifier);
    assert!(json.contains("\"status\":\"running\""), "{json}");
    assert!(json.contains("\"result_count\":4"), "{json}");
    assert!(json.contains(&format!("\"id\":\"{}\"", id.replace('/', "\\/"))) || json.contains(&id));

    refresh.finish(&mut redis).await.expect("finish");
    assert!(refresh.is_finished());
    assert!(!refresh.is_running());
    assert_eq!(
        ttl(&mut redis, &key).await,
        async_refresh::FINISHED_REFRESH_EXPIRATION_SECONDS
    );

    let mut reloaded = AsyncRefresh::new(&mut redis, &key).await.expect("new");
    assert!(reloaded.is_finished());
    assert_eq!(reloaded.result_count(), Some(4));
    reloaded.reload(&mut redis).await.expect("reload");
    assert!(reloaded.is_finished());

    cleanup(&pool, &mut redis, &fixture).await;
}

#[tokio::test]
async fn a_refresh_without_result_counting_leaves_the_count_nil() {
    let fixture = Fixture {
        account: 9_701_200_001,
        window: 1_000,
        suffix: "nc",
    };
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    seed(&pool, &mut redis, &fixture).await;

    let refresh = AsyncRefresh::create(&mut redis, &fixture.refresh_key(), false)
        .await
        .expect("create");
    assert_eq!(refresh.status(), Some("running"));
    assert_eq!(refresh.result_count(), None);

    let verifier = async_refresh::verifier(SECRET);
    assert!(refresh.to_json(&verifier).contains("\"result_count\":null"));

    cleanup(&pool, &mut redis, &fixture).await;
}

#[tokio::test]
async fn the_report_state_walks_available_generating_eligible_and_ineligible() {
    let fixture = Fixture {
        account: 9_701_300_001,
        window: 2_000,
        suffix: "st",
    };
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    seed(&pool, &mut redis, &fixture).await;

    let defaults = defaults();
    let prefix = setting::cache_prefix_by_startup(&defaults);
    let settings = mastodon::app::services::activitypub_context::Settings {
        defaults: defaults.clone(),
        prefix: prefix.clone(),
    };
    let outside = Utc.with_ymd_and_hms(YEAR, 6, 1, 0, 0, 0).single().unwrap();
    let inside = Utc
        .with_ymd_and_hms(YEAR, 12, 20, 0, 0, 0)
        .single()
        .unwrap();

    assert_eq!(
        state_at(&pool, &mut redis, &settings, fixture.account, outside).await,
        State::Ineligible,
        "outside the campaign window nothing is offered"
    );

    seed_public_status(&pool, &fixture, fixture.status(0)).await;
    let (first, _) = annual_report::source::year_as_snowflake_range(YEAR).unwrap();
    let tag: i64 = sqlx::query_scalar(
        "INSERT INTO tags (name, created_at, updated_at) VALUES ($1, now(), now()) RETURNING id",
    )
    .bind(format!("wrapped{}", fixture.suffix))
    .fetch_one(&pool)
    .await
    .expect("tag");
    seed_public_status(&pool, &fixture, fixture.status(1)).await;
    for offset in 0..2 {
        sqlx::query("INSERT INTO statuses_tags (status_id, tag_id) VALUES ($1, $2)")
            .bind(first + fixture.window + offset)
            .bind(tag)
            .execute(&pool)
            .await
            .expect("tagging");
    }

    assert_eq!(
        state_at(&pool, &mut redis, &settings, fixture.account, inside).await,
        State::Eligible,
        "in the window, with a tagged distributable status, the report is offered"
    );
    assert_eq!(
        state_at(&pool, &mut redis, &settings, fixture.account, outside).await,
        State::Ineligible,
        "eligibility alone is not enough outside the window"
    );

    AsyncRefresh::create(&mut redis, &fixture.refresh_key(), true)
        .await
        .expect("create");
    assert_eq!(
        state_at(&pool, &mut redis, &settings, fixture.account, inside).await,
        State::Generating,
        "a running refresh outranks eligibility"
    );

    let report = annual_report::generate(&Database::new(pool.clone(), None), fixture.account, YEAR)
        .await
        .expect("generate")
        .expect("a report");
    assert_eq!(
        state_at(&pool, &mut redis, &settings, fixture.account, inside).await,
        State::Available,
        "an existing report outranks the running refresh"
    );

    assert_eq!(report.schema_version, annual_report::SCHEMA);
    assert_eq!(report.year, YEAR);
    assert_eq!(
        report.share_key.as_ref().map(String::len),
        Some(annual_report::SHARE_KEY_BYTES * 2)
    );
    assert!(!report.is_viewed());
    assert_eq!(report.account_ids(), Some(vec![fixture.account]));

    let data = &report.data;
    assert_eq!(data["archetype"], serde_json::json!("lurker"));
    assert_eq!(data["time_series"][0]["month"], serde_json::json!(12));
    assert_eq!(data["time_series"][0]["statuses"], serde_json::json!(2));
    assert_eq!(data["time_series"][0]["followers"], serde_json::json!(0));
    assert_eq!(
        data["top_hashtags"][0]["name"],
        serde_json::json!(format!("wrapped{}", fixture.suffix))
    );
    assert_eq!(data["top_hashtags"][0]["count"], serde_json::json!(2));
    assert!(
        data["top_statuses"]["by_reblogs"].is_null(),
        "no status_stat rows means no top status"
    );
    assert!(data["top_statuses"]["by_favourites"].is_null());
    assert!(data["top_statuses"]["by_replies"].is_null());
    assert_eq!(report.status_ids().len(), 3);

    assert!(
        annual_report::generate(&Database::new(pool.clone(), None), fixture.account, YEAR)
            .await
            .expect("generate")
            .is_none(),
        "generate is idempotent once a report exists"
    );
    assert_eq!(
        GeneratedAnnualReport::pending(&pool, fixture.account)
            .await
            .expect("pending")
            .len(),
        1
    );

    let _ = sqlx::query("DELETE FROM statuses_tags WHERE tag_id = $1")
        .bind(tag)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM tags WHERE id = $1")
        .bind(tag)
        .execute(&pool)
        .await;
    cleanup(&pool, &mut redis, &fixture).await;
}

async fn state_at(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    settings: &mastodon::app::services::activitypub_context::Settings,
    account_id: i64,
    now: chrono::DateTime<Utc>,
) -> State {
    annual_report::state(
        &Database::new(pool.clone(), None),
        redis,
        settings,
        account_id,
        YEAR,
        now,
    )
    .await
    .expect("state")
    .0
}
