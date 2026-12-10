use crate::support::jobs::stream_job_payloads;
use chrono::{Duration, NaiveDateTime, Utc};
use mastodon::models::announcement::{self, Announcement, Attributes};
use mastodon::models::announcement_mute::AnnouncementMute;
use mastodon::models::announcement_reaction::AnnouncementReaction;
use mastodon::validators::reaction;
use redis::aio::ConnectionManager;
use sqlx::PgPool;

struct Fixture {
    base: i64,
    suffix: &'static str,
}

impl Fixture {
    const ACCOUNT: i64 = 1;
    const OTHER_ACCOUNT: i64 = 2;
    const SUSPENDED_ACCOUNT: i64 = 3;
    const UNCONFIRMED_ACCOUNT: i64 = 4;
    const USER: i64 = 10;
    const STATUS: i64 = 100;

    fn id(&self, offset: i64) -> i64 {
        self.base + offset
    }

    fn accounts(&self) -> Vec<i64> {
        vec![
            self.id(Self::ACCOUNT),
            self.id(Self::OTHER_ACCOUNT),
            self.id(Self::SUSPENDED_ACCOUNT),
            self.id(Self::UNCONFIRMED_ACCOUNT),
        ]
    }

    fn users(&self) -> Vec<i64> {
        (0..4).map(|offset| self.id(Self::USER + offset)).collect()
    }

    fn statuses(&self) -> Vec<i64> {
        (0..6)
            .map(|offset| self.id(Self::STATUS + offset))
            .collect()
    }

    fn text(&self, label: &str) -> String {
        format!("{} {label}", self.text_prefix())
    }

    fn text_prefix(&self) -> String {
        format!("annfix-{}", self.suffix)
    }

    fn emoji(&self, label: &str) -> String {
        format!("annfix{}{label}", self.suffix)
    }

    fn tag(&self, label: &str) -> String {
        format!("annfix{}tag{label}", self.suffix)
    }
}

async fn connect() -> Option<(PgPool, ConnectionManager)> {
    crate::support::db::pg_and_redis("redis://127.0.0.1:6379/5").await
}

async fn cleanup(pool: &PgPool, redis: &mut ConnectionManager, fixture: &Fixture) {
    let pattern = format!("{}%", fixture.text_prefix());

    for table in ["announcement_reactions", "announcement_mutes"] {
        let _ = sqlx::query(sqlx::AssertSqlSafe(format!(
            "DELETE FROM {table} WHERE announcement_id IN \
             (SELECT id FROM announcements WHERE text LIKE $1)"
        )))
        .bind(&pattern)
        .execute(pool)
        .await;
    }
    let _ = sqlx::query("DELETE FROM announcements WHERE text LIKE $1")
        .bind(&pattern)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM custom_emojis WHERE shortcode LIKE $1")
        .bind(format!("{}%", fixture.emoji("")))
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM tags WHERE name LIKE $1")
        .bind(format!("{}%", fixture.tag("")))
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM statuses WHERE id = ANY($1)")
        .bind(fixture.statuses())
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id = ANY($1)")
        .bind(fixture.users())
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id = ANY($1)")
        .bind(fixture.accounts())
        .execute(pool)
        .await;

    let _ =
        mastodon::config::cache::delete_matched(redis, &format!("emoji:{}*", fixture.emoji("")))
            .await;
}

const QUEUE: &str = "default";

async fn seed(pool: &PgPool, redis: &mut ConnectionManager, fixture: &Fixture) {
    cleanup(pool, redis, fixture).await;

    for (offset, username) in [
        (Fixture::ACCOUNT, "one"),
        (Fixture::OTHER_ACCOUNT, "two"),
        (Fixture::SUSPENDED_ACCOUNT, "suspended"),
        (Fixture::UNCONFIRMED_ACCOUNT, "unconfirmed"),
    ] {
        sqlx::query(
            "INSERT INTO accounts (id, username, domain, uri, suspended_at, created_at, updated_at) \
             VALUES ($1, $2, NULL, NULL, $3, now(), now())",
        )
        .bind(fixture.id(offset))
        .bind(format!("annfix{}{username}", fixture.suffix))
        .bind((offset == Fixture::SUSPENDED_ACCOUNT).then(|| Utc::now().naive_utc()))
        .execute(pool)
        .await
        .expect("seed account");

        sqlx::query(
            "INSERT INTO users (id, account_id, email, confirmed_at, created_at, updated_at) \
             VALUES ($1, $2, $3, $4, now(), now())",
        )
        .bind(fixture.id(Fixture::USER + offset - 1))
        .bind(fixture.id(offset))
        .bind(format!("annfix{}{username}@example.com", fixture.suffix))
        .bind((offset != Fixture::UNCONFIRMED_ACCOUNT).then(|| Utc::now().naive_utc()))
        .execute(pool)
        .await
        .expect("seed user");
    }
}

async fn insert_announcement(
    pool: &PgPool,
    text: &str,
    starts_at: Option<NaiveDateTime>,
    scheduled_at: Option<NaiveDateTime>,
    published_at: Option<NaiveDateTime>,
    created_at: NaiveDateTime,
) -> Announcement {
    sqlx::query_as::<_, Announcement>(sqlx::AssertSqlSafe(format!(
        "INSERT INTO announcements \
         (text, starts_at, scheduled_at, published_at, published, created_at, updated_at) \
         VALUES ($1, $2, $3, $4, TRUE, $5, $5) RETURNING {}",
        announcement::COLUMNS
    )))
    .bind(text)
    .bind(starts_at)
    .bind(scheduled_at)
    .bind(published_at)
    .bind(created_at)
    .fetch_one(pool)
    .await
    .expect("seed announcement")
}

async fn seed_status(pool: &PgPool, fixture: &Fixture, id: i64, visibility: i32, deleted: bool) {
    let now = Utc::now().naive_utc();
    sqlx::query(
        "INSERT INTO statuses (id, account_id, text, visibility, deleted_at, created_at, updated_at) \
         VALUES ($1, $2, 'annfix status', $3, $4, $5, $5)",
    )
    .bind(id)
    .bind(fixture.id(Fixture::ACCOUNT))
    .bind(visibility)
    .bind(deleted.then_some(now))
    .bind(now)
    .execute(pool)
    .await
    .expect("seed status");
}

async fn seed_emoji(pool: &PgPool, shortcode: &str, disabled: bool, domain: Option<&str>) -> i64 {
    sqlx::query_scalar::<_, i64>(
        "INSERT INTO custom_emojis (shortcode, domain, disabled, created_at, updated_at) \
         VALUES ($1, $2, $3, now(), now()) RETURNING id",
    )
    .bind(shortcode)
    .bind(domain)
    .bind(disabled)
    .fetch_one(pool)
    .await
    .expect("seed emoji")
}

async fn insert_reaction(
    pool: &PgPool,
    announcement_id: i64,
    account_id: i64,
    name: &str,
    custom_emoji_id: Option<i64>,
    created_at: NaiveDateTime,
) {
    sqlx::query(
        "INSERT INTO announcement_reactions \
         (announcement_id, account_id, name, custom_emoji_id, created_at, updated_at) \
         VALUES ($1, $2, $3, $4, $5, $5)",
    )
    .bind(announcement_id)
    .bind(account_id)
    .bind(name)
    .bind(custom_emoji_id)
    .bind(created_at)
    .execute(pool)
    .await
    .expect("seed reaction");
}

async fn take_publish_jobs(
    redis: &mut ConnectionManager,
    announcement_id: i64,
) -> Vec<serde_json::Value> {
    let payloads = stream_job_payloads(redis, QUEUE).await;

    let mut consumed = Vec::new();
    let mut jobs = Vec::new();
    for payload in payloads {
        let Ok(job) = serde_json::from_str::<serde_json::Value>(&payload) else {
            continue;
        };
        if job["class"] != "PublishAnnouncementReactionWorker" || job["args"][0] != announcement_id
        {
            continue;
        }
        consumed.push(payload.clone());
        jobs.push(job);
    }
    discard_stream_jobs(redis, QUEUE, &consumed).await;
    jobs
}

#[tokio::test]
async fn a_missing_or_past_schedule_publishes_the_new_announcement() {
    let fixture = Fixture {
        base: 9_711_100_000,
        suffix: "pub",
    };
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    seed(&pool, &mut redis, &fixture).await;

    let now = Utc::now().naive_utc();

    let immediate = Announcement::create(
        &pool,
        &Attributes {
            text: fixture.text("immediate"),
            scheduled_at: None,
            starts_at: None,
            ends_at: None,
            all_day: false,
        },
        now,
    )
    .await
    .expect("create");
    assert!(immediate.published);
    assert_eq!(immediate.published_at, Some(now));
    assert_eq!(immediate.scheduled_at, None);

    let past = Announcement::create(
        &pool,
        &Attributes {
            text: fixture.text("past"),
            scheduled_at: Some(now - Duration::hours(1)),
            starts_at: None,
            ends_at: None,
            all_day: false,
        },
        now,
    )
    .await
    .expect("create");
    assert!(past.published);
    assert_eq!(past.published_at, Some(now));
    assert_eq!(
        past.scheduled_at,
        Some(now - Duration::hours(1)),
        "set_published leaves a past schedule on the record"
    );

    let future = Announcement::create(
        &pool,
        &Attributes {
            text: fixture.text("future"),
            scheduled_at: Some(now + Duration::hours(1)),
            starts_at: None,
            ends_at: None,
            all_day: false,
        },
        now,
    )
    .await
    .expect("create");
    assert!(!future.published);
    assert_eq!(future.published_at, None);

    let refused = Announcement::create(
        &pool,
        &Attributes {
            text: "   ".to_owned(),
            scheduled_at: None,
            starts_at: None,
            ends_at: Some(now),
            all_day: false,
        },
        now,
    )
    .await;
    assert_eq!(
        refused.unwrap_err().to_string(),
        "Validation failed: Text can't be blank, Starts at can't be blank"
    );

    cleanup(&pool, &mut redis, &fixture).await;
}

#[tokio::test]
async fn publishing_clears_the_schedule_and_stamps_the_time() {
    let fixture = Fixture {
        base: 9_711_200_000,
        suffix: "cycle",
    };
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    seed(&pool, &mut redis, &fixture).await;

    let now = Utc::now().naive_utc();
    let record = Announcement::create(
        &pool,
        &Attributes {
            text: fixture.text("scheduled"),
            scheduled_at: Some(now + Duration::hours(2)),
            starts_at: None,
            ends_at: None,
            all_day: false,
        },
        now,
    )
    .await
    .expect("create");
    assert!(!record.published);

    let published = record.publish(&pool, now).await.expect("publish");
    assert!(published.published);
    assert_eq!(published.published_at, Some(now));
    assert_eq!(published.scheduled_at, None);

    let unpublished = published.unpublish(&pool).await.expect("unpublish");
    assert!(!unpublished.published);
    assert_eq!(
        unpublished.published_at,
        Some(now),
        "unpublish! leaves published_at behind"
    );
    assert_eq!(unpublished.scheduled_at, None);

    assert!(!unpublished.notification_sent());
    let touched = unpublished
        .touch_notification_sent_at(&pool, now)
        .await
        .expect("touch");
    assert!(touched.notification_sent());
    assert_eq!(touched.notification_sent_at, Some(now));
    assert_eq!(touched.updated_at, now);
    assert_eq!(touched.to_log_human_identifier(), fixture.text("scheduled"));

    let edited = touched
        .update(
            &pool,
            &Attributes {
                text: fixture.text("edited"),
                scheduled_at: None,
                starts_at: Some(now),
                ends_at: Some(now + Duration::days(1)),
                all_day: true,
            },
        )
        .await
        .expect("update");
    assert_eq!(edited.text, fixture.text("edited"));
    assert!(edited.all_day);
    assert!(
        !edited.published,
        "update does not run the on-create publish callback"
    );

    cleanup(&pool, &mut redis, &fixture).await;
}

#[tokio::test]
async fn the_chronology_prefers_starts_at_then_scheduled_at_then_published_at_then_created_at() {
    let fixture = Fixture {
        base: 9_711_300_000,
        suffix: "order",
    };
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    seed(&pool, &mut redis, &fixture).await;

    let base = Utc::now().naive_utc() - Duration::days(400);

    let by_created = insert_announcement(
        &pool,
        &fixture.text("created"),
        None,
        None,
        None,
        base + Duration::days(3),
    )
    .await;
    let by_published = insert_announcement(
        &pool,
        &fixture.text("published"),
        None,
        None,
        Some(base + Duration::days(2)),
        base + Duration::days(90),
    )
    .await;
    let by_scheduled = insert_announcement(
        &pool,
        &fixture.text("scheduled"),
        None,
        Some(base + Duration::days(1)),
        Some(base + Duration::days(80)),
        base + Duration::days(90),
    )
    .await;
    let by_starts = insert_announcement(
        &pool,
        &fixture.text("starts"),
        Some(base),
        Some(base + Duration::days(70)),
        Some(base + Duration::days(80)),
        base + Duration::days(90),
    )
    .await;

    let ordered: Vec<i64> = Announcement::published_chronological(&pool)
        .await
        .expect("chronological")
        .into_iter()
        .filter(|record| record.text.starts_with(&fixture.text_prefix()))
        .map(|record| record.id)
        .collect();

    assert_eq!(
        ordered,
        vec![
            by_starts.id,
            by_scheduled.id,
            by_published.id,
            by_created.id
        ]
    );

    assert_eq!(
        Announcement::find_published(&pool, by_starts.id)
            .await
            .expect("find published")
            .id,
        by_starts.id
    );

    assert_eq!(
        by_starts
            .unpublish(&pool)
            .await
            .expect_err("refused")
            .to_string(),
        "Validation failed: Ends at can't be blank",
        "unpublish! runs the record's validations"
    );

    let hidden = by_created.unpublish(&pool).await.expect("unpublish");
    assert!(Announcement::find_published(&pool, hidden.id)
        .await
        .is_err());
    assert_eq!(
        Announcement::find(&pool, hidden.id).await.expect("find").id,
        hidden.id
    );

    cleanup(&pool, &mut redis, &fixture).await;
}

#[tokio::test]
async fn the_referenced_statuses_are_the_visible_undeleted_ones_newest_first() {
    let fixture = Fixture {
        base: 9_711_400_000,
        suffix: "stat",
    };
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    seed(&pool, &mut redis, &fixture).await;

    for (offset, visibility, deleted) in [
        (0, 0, false),
        (1, 1, false),
        (2, 2, false),
        (3, 3, false),
        (4, 0, true),
    ] {
        seed_status(
            &pool,
            &fixture,
            fixture.id(Fixture::STATUS + offset),
            visibility,
            deleted,
        )
        .await;
    }

    let now = Utc::now().naive_utc();
    let record =
        insert_announcement(&pool, &fixture.text("statuses"), None, None, Some(now), now).await;
    assert_eq!(
        record.statuses(&pool).await.expect("statuses"),
        Vec::new(),
        "a NULL status_ids is an empty list, not a full-table read"
    );

    let with_ids = record
        .write_status_ids(&pool, &fixture.statuses())
        .await
        .expect("write status_ids");
    let visible: Vec<i64> = with_ids
        .statuses(&pool)
        .await
        .expect("statuses")
        .into_iter()
        .map(|status| status.id)
        .collect();
    assert_eq!(
        visible,
        vec![fixture.id(Fixture::STATUS + 1), fixture.id(Fixture::STATUS)]
    );

    cleanup(&pool, &mut redis, &fixture).await;
}

#[tokio::test]
async fn the_text_resolves_its_own_tags_and_emojis() {
    let fixture = Fixture {
        base: 9_711_500_000,
        suffix: "text",
    };
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    seed(&pool, &mut redis, &fixture).await;

    seed_emoji(&pool, &fixture.emoji("local"), false, None).await;
    seed_emoji(&pool, &fixture.emoji("far"), false, Some("remote.example")).await;

    let now = Utc::now().naive_utc();
    let record = insert_announcement(
        &pool,
        &fixture.text(&format!(
            "#{}One and #{}Two with :{}: :{}:",
            fixture.tag(""),
            fixture.tag(""),
            fixture.emoji("local"),
            fixture.emoji("far")
        )),
        None,
        None,
        Some(now),
        now,
    )
    .await;

    let names: Vec<String> = record
        .tags(&pool)
        .await
        .expect("tags")
        .into_iter()
        .map(|tag| tag.name)
        .collect();
    assert_eq!(
        names,
        vec![
            format!("{}one", fixture.tag("")),
            format!("{}two", fixture.tag(""))
        ],
        "the hashtag names are normalized, and find_or_create_by_names keeps first-seen order"
    );

    let shortcodes: Vec<String> = record
        .emojis(&pool, &mut redis)
        .await
        .expect("emojis")
        .into_iter()
        .map(|emoji| emoji.shortcode)
        .collect();
    assert_eq!(
        shortcodes,
        vec![fixture.emoji("local")],
        "CustomEmoji.from_text(text) passes no domain, so only local emojis resolve"
    );

    cleanup(&pool, &mut redis, &fixture).await;
}

#[tokio::test]
async fn reactions_group_by_name_and_carry_the_viewer_flag() {
    let fixture = Fixture {
        base: 9_711_600_000,
        suffix: "group",
    };
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    seed(&pool, &mut redis, &fixture).await;

    let emoji = seed_emoji(&pool, &fixture.emoji("react"), false, None).await;
    let now = Utc::now().naive_utc();
    let record = insert_announcement(
        &pool,
        &fixture.text("reactions"),
        None,
        None,
        Some(now),
        now,
    )
    .await;
    let custom = fixture.emoji("react");

    insert_reaction(
        &pool,
        record.id,
        fixture.id(Fixture::ACCOUNT),
        "🀄",
        None,
        now,
    )
    .await;
    insert_reaction(
        &pool,
        record.id,
        fixture.id(Fixture::OTHER_ACCOUNT),
        "🀄",
        None,
        now + Duration::seconds(5),
    )
    .await;
    insert_reaction(
        &pool,
        record.id,
        fixture.id(Fixture::OTHER_ACCOUNT),
        &custom,
        Some(emoji),
        now - Duration::seconds(5),
    )
    .await;

    let anonymous = record.reactions(&pool, None).await.expect("reactions");
    assert_eq!(
        anonymous
            .iter()
            .map(|reaction| (reaction.name.as_str(), reaction.count, reaction.me))
            .collect::<Vec<_>>(),
        vec![(custom.as_str(), 1, false), ("🀄", 2, false)],
        "MIN(created_at) orders the groups, and `me` is FALSE without a viewer"
    );
    assert_eq!(
        anonymous[0]
            .custom_emoji
            .as_ref()
            .map(|emoji| emoji.shortcode.as_str()),
        Some(custom.as_str()),
        "the custom_emoji association is preloaded"
    );
    assert!(anonymous[1].custom_emoji.is_none());

    let mine = record
        .reactions(&pool, Some(fixture.id(Fixture::ACCOUNT)))
        .await
        .expect("reactions");
    assert_eq!(
        mine.iter()
            .map(|reaction| (reaction.name.as_str(), reaction.count, reaction.me))
            .collect::<Vec<_>>(),
        vec![(custom.as_str(), 1, false), ("🀄", 2, true)]
    );

    cleanup(&pool, &mut redis, &fixture).await;
}

#[tokio::test]
async fn a_reaction_resolves_a_local_enabled_emoji_and_enqueues_the_publisher() {
    let fixture = Fixture {
        base: 9_711_700_000,
        suffix: "react",
    };
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    seed(&pool, &mut redis, &fixture).await;

    let enabled = seed_emoji(&pool, &fixture.emoji("ok"), false, None).await;
    seed_emoji(&pool, &fixture.emoji("off"), true, None).await;
    seed_emoji(&pool, &fixture.emoji("far"), false, Some("remote.example")).await;

    let now = Utc::now().naive_utc();
    let record =
        insert_announcement(&pool, &fixture.text("reacting"), None, None, Some(now), now).await;

    let ok = fixture.emoji("ok");
    take_publish_jobs(&mut redis, record.id).await;

    let reaction = AnnouncementReaction::create(
        &pool,
        &mut redis,
        record.id,
        fixture.id(Fixture::ACCOUNT),
        &ok,
    )
    .await
    .expect("create reaction");
    assert_eq!(reaction.custom_emoji_id, Some(enabled));

    let jobs = take_publish_jobs(&mut redis, record.id).await;
    assert_eq!(jobs.len(), 1, "the reaction publisher is enqueued once");
    assert_eq!(
        jobs[0]["args"],
        serde_json::json!([record.id, ok]),
        "perform_async(announcement_id, name)"
    );
    assert_eq!(jobs[0]["queue"], "default");

    for shortcode in [fixture.emoji("off"), fixture.emoji("far")] {
        let refused = AnnouncementReaction::create(
            &pool,
            &mut redis,
            record.id,
            fixture.id(Fixture::ACCOUNT),
            &shortcode,
        )
        .await;
        assert_eq!(
            refused.expect_err("refused").to_string(),
            "Validation failed: Name is not a recognized emoji",
            "{shortcode} is not a local enabled emoji"
        );
    }

    let found =
        AnnouncementReaction::find_by_triple(&pool, record.id, fixture.id(Fixture::ACCOUNT), &ok)
            .await
            .expect("find");
    assert_eq!(found.id, reaction.id);
    assert!(AnnouncementReaction::find_by_triple(
        &pool,
        record.id,
        fixture.id(Fixture::OTHER_ACCOUNT),
        &ok
    )
    .await
    .is_err());

    found
        .destroy(&pool, &mut redis, false)
        .await
        .expect("destroy");
    assert_eq!(
        take_publish_jobs(&mut redis, record.id).await.len(),
        1,
        "removing a reaction republishes the group"
    );

    found
        .destroy(&pool, &mut redis, true)
        .await
        .expect("destroy");
    assert!(
        take_publish_jobs(&mut redis, record.id).await.is_empty(),
        "a reaction removed with its announcement publishes nothing"
    );

    cleanup(&pool, &mut redis, &fixture).await;
}

#[tokio::test]
async fn the_reaction_limit_counts_the_other_distinct_names_on_the_announcement() {
    let fixture = Fixture {
        base: 9_711_800_000,
        suffix: "limit",
    };
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    seed(&pool, &mut redis, &fixture).await;

    let now = Utc::now().naive_utc();
    let record =
        insert_announcement(&pool, &fixture.text("limit"), None, None, Some(now), now).await;

    let names = ["😀", "😁", "😂", "🤣", "😃", "😄", "😅", "😆"];
    assert_eq!(names.len() as i64, reaction::LIMIT);
    for (index, name) in names.iter().enumerate() {
        insert_reaction(
            &pool,
            record.id,
            fixture.id(Fixture::OTHER_ACCOUNT),
            name,
            None,
            now + Duration::seconds(index as i64),
        )
        .await;
    }

    let refused = AnnouncementReaction::create(
        &pool,
        &mut redis,
        record.id,
        fixture.id(Fixture::ACCOUNT),
        "😉",
    )
    .await;
    assert_eq!(
        refused.expect_err("refused").to_string(),
        "Validation failed: Limit of different reactions reached"
    );

    AnnouncementReaction::create(
        &pool,
        &mut redis,
        record.id,
        fixture.id(Fixture::ACCOUNT),
        "😀",
    )
    .await
    .expect("an already-used name is not a new reaction");

    take_publish_jobs(&mut redis, record.id).await;
    cleanup(&pool, &mut redis, &fixture).await;
}

#[tokio::test]
async fn a_mute_is_unique_per_account_and_announcement() {
    let fixture = Fixture {
        base: 9_711_900_000,
        suffix: "mute",
    };
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    seed(&pool, &mut redis, &fixture).await;

    let now = Utc::now().naive_utc();
    let record =
        insert_announcement(&pool, &fixture.text("muting"), None, None, Some(now), now).await;
    let account = fixture.id(Fixture::ACCOUNT);

    assert!(!AnnouncementMute::exists_for(&pool, account, record.id)
        .await
        .expect("exists"));

    let mute = AnnouncementMute::find_or_create(&pool, account, record.id)
        .await
        .expect("find_or_create");
    assert!(AnnouncementMute::exists_for(&pool, account, record.id)
        .await
        .expect("exists"));
    assert_eq!(
        AnnouncementMute::find_or_create(&pool, account, record.id)
            .await
            .expect("find_or_create")
            .id,
        mute.id,
        "dismissing twice returns the same row"
    );
    assert_eq!(
        AnnouncementMute::create(&pool, account, record.id)
            .await
            .expect_err("refused")
            .to_string(),
        "Validation failed: Account has already been taken"
    );

    AnnouncementMute::find_or_create(&pool, fixture.id(Fixture::OTHER_ACCOUNT), record.id)
        .await
        .expect("a different account may dismiss the same announcement");

    mute.destroy(&pool).await.expect("destroy");
    assert!(!AnnouncementMute::exists_for(&pool, account, record.id)
        .await
        .expect("exists"));

    cleanup(&pool, &mut redis, &fixture).await;
}

#[tokio::test]
async fn destroying_an_announcement_takes_its_mutes_and_reactions_with_it() {
    let fixture = Fixture {
        base: 9_712_000_000,
        suffix: "dep",
    };
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    seed(&pool, &mut redis, &fixture).await;

    let now = Utc::now().naive_utc();
    let record = insert_announcement(
        &pool,
        &fixture.text("dependents"),
        None,
        None,
        Some(now),
        now,
    )
    .await;

    insert_reaction(
        &pool,
        record.id,
        fixture.id(Fixture::ACCOUNT),
        "😀",
        None,
        now,
    )
    .await;
    AnnouncementMute::find_or_create(&pool, fixture.id(Fixture::ACCOUNT), record.id)
        .await
        .expect("mute");

    record.destroy(&pool).await.expect("destroy");

    assert!(Announcement::find(&pool, record.id).await.is_err());
    for table in ["announcement_mutes", "announcement_reactions"] {
        let remaining: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT COUNT(*) FROM {table} WHERE announcement_id = $1"
        )))
        .bind(record.id)
        .fetch_one(&pool)
        .await
        .expect("count");
        assert_eq!(remaining, 0, "{table} still has rows");
    }

    cleanup(&pool, &mut redis, &fixture).await;
}

#[tokio::test]
async fn the_notification_scope_is_confirmed_users_of_unsuspended_accounts() {
    let fixture = Fixture {
        base: 9_712_100_000,
        suffix: "notify",
    };
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    seed(&pool, &mut redis, &fixture).await;

    let notified = announcement::scope_for_notification(&pool)
        .await
        .expect("scope");
    let mine: Vec<i64> = fixture
        .users()
        .into_iter()
        .filter(|id| notified.contains(id))
        .collect();

    assert_eq!(
        mine,
        vec![fixture.id(Fixture::USER), fixture.id(Fixture::USER + 1),],
        "the suspended account's user and the unconfirmed user are both out"
    );

    cleanup(&pool, &mut redis, &fixture).await;
}

async fn discard_stream_jobs(
    redis: &mut redis::aio::ConnectionManager,
    queue: &str,
    payloads: &[String],
) {
    for (stream_id, job) in mastodon::app::jobs::pending(redis, queue)
        .await
        .unwrap_or_default()
    {
        let adapted = serde_json::json!({
            "class": job.kind,
            "args": job.payload,
            "queue": queue,
            "jid": job.id,
        })
        .to_string();
        if payloads.contains(&adapted) {
            let _ = mastodon::app::jobs::discard(redis, queue, &stream_id).await;
        }
    }
}
