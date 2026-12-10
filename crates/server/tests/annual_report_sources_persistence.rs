use chrono::{TimeZone, Utc};
use mastodon::app::lib::annual_report_source::year_as_snowflake_range;
use mastodon::app::lib::annual_report_time_series as time_series;
use mastodon::app::lib::annual_report_top_hashtags as top_hashtags;
use mastodon::app::lib::annual_report_top_statuses as top_statuses;
use sqlx::PgPool;

const YEAR: i32 = 2019;

struct Fixture {
    account: i64,
    other: i64,
    window: i64,
    suffix: &'static str,
}

impl Fixture {
    fn status(&self, offset: i64) -> i64 {
        year_as_snowflake_range(YEAR).unwrap().0 + self.window + offset
    }

    fn tag_names(&self) -> Vec<String> {
        vec![
            format!("yearlyheavy{}", self.suffix),
            format!("yearlylight{}", self.suffix),
        ]
    }
}

async fn cleanup(pool: &PgPool, fixture: &Fixture) {
    let accounts = vec![fixture.account, fixture.other];

    for statement in [
        "DELETE FROM statuses_tags WHERE status_id IN (SELECT id FROM statuses WHERE account_id = ANY($1))",
        "DELETE FROM status_stats WHERE status_id IN (SELECT id FROM statuses WHERE account_id = ANY($1))",
        "DELETE FROM statuses WHERE account_id = ANY($1)",
    ] {
        let _ = sqlx::query(statement).bind(&accounts).execute(pool).await;
    }
    let _ = sqlx::query("DELETE FROM follows WHERE target_account_id = ANY($1)")
        .bind(&accounts)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM tags WHERE name = ANY($1)")
        .bind(fixture.tag_names())
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id = ANY($1)")
        .bind(&accounts)
        .execute(pool)
        .await;
}

async fn seed(pool: &PgPool, fixture: &Fixture) {
    cleanup(pool, fixture).await;

    for (id, username) in [
        (fixture.account, format!("annualsrc{}", fixture.suffix)),
        (fixture.other, format!("annualsrcother{}", fixture.suffix)),
    ] {
        sqlx::query(
            "INSERT INTO accounts (id, username, domain, uri, created_at, updated_at) \
             VALUES ($1, $2, NULL, NULL, now(), now())",
        )
        .bind(id)
        .bind(username)
        .execute(pool)
        .await
        .expect("seed account");
    }
}

async fn insert_status(pool: &PgPool, fixture: &Fixture, id: i64, visibility: i32, deleted: bool) {
    sqlx::query(
        "INSERT INTO statuses (id, account_id, text, visibility, deleted_at, created_at, updated_at) \
         VALUES ($1, $2, 'seed', $3, $4, now(), now())",
    )
    .bind(id)
    .bind(fixture.account)
    .bind(visibility)
    .bind(if deleted {
        Some(Utc::now().naive_utc())
    } else {
        None
    })
    .execute(pool)
    .await
    .expect("seed status");
}

#[tokio::test]
async fn the_year_range_covers_its_first_and_last_id_and_nothing_outside() {
    let fixture = Fixture {
        account: 9_700_100_001,
        other: 9_700_100_002,
        window: 0,
        suffix: "rng",
    };
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    seed(&pool, &fixture).await;

    let (first, last) = year_as_snowflake_range(YEAR).unwrap();
    let (next_first, _) = year_as_snowflake_range(YEAR + 1).unwrap();
    let (_, previous_last) = year_as_snowflake_range(YEAR - 1).unwrap();
    assert_eq!(first, fixture.status(0));

    insert_status(&pool, &fixture, first, 0, false).await;
    insert_status(&pool, &fixture, last, 0, false).await;
    insert_status(&pool, &fixture, next_first, 0, false).await;
    insert_status(&pool, &fixture, previous_last, 0, false).await;
    insert_status(&pool, &fixture, first + 1, 0, true).await;

    assert_eq!(
        time_series::statuses_this_year(&pool, fixture.account, YEAR)
            .await
            .expect("count"),
        2,
        "both boundary ids are inside; the neighbours and the discarded row are not"
    );

    cleanup(&pool, &fixture).await;
}

#[tokio::test]
async fn the_time_series_counts_this_years_statuses_and_new_followers() {
    let fixture = Fixture {
        account: 9_700_200_001,
        other: 9_700_200_002,
        window: 1_000,
        suffix: "ts",
    };
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    seed(&pool, &fixture).await;

    insert_status(&pool, &fixture, fixture.status(0), 0, false).await;
    insert_status(&pool, &fixture, fixture.status(1), 2, false).await;

    let created = Utc
        .with_ymd_and_hms(YEAR - 1, 6, 1, 0, 0, 0)
        .single()
        .unwrap()
        .naive_utc();
    sqlx::query(
        "INSERT INTO follows (account_id, target_account_id, created_at, updated_at) \
         VALUES ($1, $2, $3, $3)",
    )
    .bind(fixture.other)
    .bind(fixture.account)
    .bind(created)
    .execute(&pool)
    .await
    .expect("seed follow");

    let points = time_series::generate(&pool, fixture.account, YEAR)
        .await
        .expect("generate");
    assert_eq!(points.len(), 1);
    assert_eq!(points[0].month, 12);
    assert_eq!(
        points[0].statuses, 2,
        "a private status still counts towards the total"
    );
    assert_eq!(
        points[0].followers, 0,
        "a follow created in the previous year is not this year's follower"
    );
    assert!(time_series::is_eligible());

    cleanup(&pool, &fixture).await;
}

#[tokio::test]
async fn a_follow_created_in_the_year_is_counted() {
    let fixture = Fixture {
        account: 9_700_300_001,
        other: 9_700_300_002,
        window: 2_000,
        suffix: "fw",
    };
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    seed(&pool, &fixture).await;

    let created = Utc
        .with_ymd_and_hms(YEAR, 6, 1, 0, 0, 0)
        .single()
        .unwrap()
        .naive_utc();
    sqlx::query(
        "INSERT INTO follows (account_id, target_account_id, created_at, updated_at) \
         VALUES ($1, $2, $3, $3)",
    )
    .bind(fixture.other)
    .bind(fixture.account)
    .bind(created)
    .execute(&pool)
    .await
    .expect("seed follow");

    assert_eq!(
        time_series::followers_this_year(&pool, fixture.account, YEAR)
            .await
            .expect("count"),
        1
    );
    assert_eq!(
        time_series::followers_this_year(&pool, fixture.account, YEAR + 1)
            .await
            .expect("count"),
        0
    );

    cleanup(&pool, &fixture).await;
}

#[tokio::test]
async fn the_top_hashtag_needs_more_than_one_tagging_and_prefers_the_display_name() {
    let fixture = Fixture {
        account: 9_700_400_001,
        other: 9_700_400_002,
        window: 3_000,
        suffix: "th",
    };
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    seed(&pool, &fixture).await;

    for offset in 0..3 {
        insert_status(&pool, &fixture, fixture.status(offset), 0, false).await;
    }

    assert!(
        !top_hashtags::is_eligible(&pool, fixture.account, YEAR)
            .await
            .expect("eligible"),
        "an untagged year is not eligible"
    );

    let names = fixture.tag_names();
    let heavy: i64 = sqlx::query_scalar(
        "INSERT INTO tags (name, display_name, created_at, updated_at) \
         VALUES ($1, $2, now(), now()) RETURNING id",
    )
    .bind(&names[0])
    .bind(format!("Yearly{}", fixture.suffix.to_uppercase()))
    .fetch_one(&pool)
    .await
    .expect("tag");
    let light: i64 = sqlx::query_scalar(
        "INSERT INTO tags (name, created_at, updated_at) VALUES ($1, now(), now()) RETURNING id",
    )
    .bind(&names[1])
    .fetch_one(&pool)
    .await
    .expect("tag");

    for (offset, tag) in [(0_i64, heavy), (1, heavy), (2, light)] {
        sqlx::query("INSERT INTO statuses_tags (status_id, tag_id) VALUES ($1, $2)")
            .bind(fixture.status(offset))
            .bind(tag)
            .execute(&pool)
            .await
            .expect("tagging");
    }

    assert!(top_hashtags::is_eligible(&pool, fixture.account, YEAR)
        .await
        .expect("eligible"));

    let top = top_hashtags::generate(&pool, fixture.account, YEAR)
        .await
        .expect("generate");
    assert_eq!(top.len(), 1, "SET_SIZE caps the result at one hashtag");
    assert_eq!(
        top[0].name,
        format!("Yearly{}", fixture.suffix.to_uppercase()),
        "COALESCE(display_name, name) supplies the label"
    );
    assert_eq!(top[0].count, 2);

    sqlx::query("DELETE FROM statuses_tags WHERE tag_id = $1")
        .bind(heavy)
        .execute(&pool)
        .await
        .expect("untag");
    assert!(
        top_hashtags::generate(&pool, fixture.account, YEAR)
            .await
            .expect("generate")
            .is_empty(),
        "a hashtag used exactly MINIMUM_TAGGINGS times is excluded by the HAVING clause"
    );

    cleanup(&pool, &fixture).await;
}

#[tokio::test]
async fn the_top_status_is_the_most_reblogged_distributable_one() {
    let fixture = Fixture {
        account: 9_700_500_001,
        other: 9_700_500_002,
        window: 4_000,
        suffix: "tp",
    };
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    seed(&pool, &fixture).await;

    let quiet = fixture.status(0);
    let popular = fixture.status(1);
    let private = fixture.status(2);

    insert_status(&pool, &fixture, quiet, 0, false).await;
    insert_status(&pool, &fixture, popular, 1, false).await;
    insert_status(&pool, &fixture, private, 2, false).await;

    assert!(
        top_statuses::is_eligible(&pool, fixture.account, YEAR)
            .await
            .expect("eligible"),
        "a public status makes the year eligible"
    );
    assert_eq!(
        top_statuses::generate(&pool, fixture.account, YEAR)
            .await
            .expect("generate"),
        top_statuses::TopStatuses::default(),
        "with no status_stat rows the inner join finds nothing"
    );

    for (status, reblogs) in [(quiet, 3_i64), (popular, 9), (private, 99)] {
        sqlx::query(
            "INSERT INTO status_stats (status_id, reblogs_count, created_at, updated_at) \
             VALUES ($1, $2, now(), now())",
        )
        .bind(status)
        .bind(reblogs)
        .execute(&pool)
        .await
        .expect("seed stat");
    }

    let generated = top_statuses::generate(&pool, fixture.account, YEAR)
        .await
        .expect("generate");
    assert_eq!(
        generated.by_reblogs.as_deref(),
        Some(popular.to_string().as_str()),
        "the private status has the highest count but is not distributable"
    );
    assert_eq!(generated.by_favourites, None);
    assert_eq!(generated.by_replies, None);

    cleanup(&pool, &fixture).await;
}
