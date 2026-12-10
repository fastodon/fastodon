use mastodon::models::bookmark::Bookmark;
use mastodon::models::conversation::Conversation;
use mastodon::models::favourite::Favourite;
use mastodon::models::mention::Mention;
use mastodon::models::status::Counter;
use mastodon::models::status_pin::StatusPin;
use mastodon::models::status_stat::{self, StatusStat, MAX_UNTRUSTED_COUNT};
use redis::aio::ConnectionManager;
use sqlx::PgPool;

struct Fixture {
    base: i64,
    suffix: &'static str,
}

impl Fixture {
    const LOCAL: i64 = 1;
    const REMOTE: i64 = 2;
    const ORIGINAL: i64 = 101;
    const REBLOG: i64 = 102;
    const REMOTE_STATUS: i64 = 103;
    const DIRECT: i64 = 104;
    const CONVERSATION_PARENT: i64 = 105;
    const SPARE: i64 = 200;

    fn id(&self, offset: i64) -> i64 {
        self.base + offset
    }

    fn accounts(&self) -> Vec<i64> {
        vec![self.id(Self::LOCAL), self.id(Self::REMOTE)]
    }

    fn statuses(&self) -> Vec<i64> {
        let mut ids = vec![
            self.id(Self::ORIGINAL),
            self.id(Self::REBLOG),
            self.id(Self::REMOTE_STATUS),
            self.id(Self::DIRECT),
            self.id(Self::CONVERSATION_PARENT),
        ];
        ids.extend((0..12).map(|offset| self.id(Self::SPARE + offset)));
        ids
    }

    fn local_username(&self) -> String {
        format!("interactlocal{}", self.suffix)
    }

    fn remote_username(&self) -> String {
        format!("interactremote{}", self.suffix)
    }

    fn remote_uri(&self) -> String {
        format!("https://remote.example/users/{}", self.remote_username())
    }
}

async fn connect() -> Option<(PgPool, ConnectionManager)> {
    crate::support::db::pg_and_redis("redis://127.0.0.1:6379/5").await
}

async fn cleanup(pool: &PgPool, fixture: &Fixture) {
    let statuses = fixture.statuses();
    let accounts = fixture.accounts();

    let _ = sqlx::query(
        "DELETE FROM notifications WHERE activity_type = ANY(ARRAY['Favourite','Mention']) \
         AND (account_id = ANY($1) OR from_account_id = ANY($1))",
    )
    .bind(&accounts)
    .execute(pool)
    .await;
    for table in ["favourites", "bookmarks", "status_pins", "mentions"] {
        let _ = sqlx::query(sqlx::AssertSqlSafe(format!(
            "DELETE FROM {table} WHERE account_id = ANY($1) OR status_id = ANY($2)"
        )))
        .bind(&accounts)
        .bind(&statuses)
        .execute(pool)
        .await;
    }
    let _ = sqlx::query("DELETE FROM status_stats WHERE status_id = ANY($1)")
        .bind(&statuses)
        .execute(pool)
        .await;
    let _ =
        sqlx::query("DELETE FROM conversations WHERE parent_status_id = ANY($1) OR uri = ANY($2)")
            .bind(&statuses)
            .bind(vec![conversation_uri(fixture)])
            .execute(pool)
            .await;
    let _ = sqlx::query("UPDATE statuses SET reblog_of_id = NULL WHERE id = ANY($1)")
        .bind(&statuses)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM statuses WHERE id = ANY($1)")
        .bind(&statuses)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM account_statuses_cleanup_policies WHERE account_id = ANY($1)")
        .bind(&accounts)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id = ANY($1)")
        .bind(&accounts)
        .execute(pool)
        .await;
}

fn conversation_uri(fixture: &Fixture) -> String {
    format!("https://remote.example/conv/{}", fixture.suffix)
}

async fn seed(pool: &PgPool, fixture: &Fixture) {
    cleanup(pool, fixture).await;

    for (id, username, domain, uri) in [
        (
            fixture.id(Fixture::LOCAL),
            fixture.local_username(),
            None,
            String::new(),
        ),
        (
            fixture.id(Fixture::REMOTE),
            fixture.remote_username(),
            Some("remote.example"),
            fixture.remote_uri(),
        ),
    ] {
        sqlx::query(
            "INSERT INTO accounts (id, username, domain, uri, created_at, updated_at) \
             VALUES ($1, $2, $3, NULLIF($4, ''), now(), now())",
        )
        .bind(id)
        .bind(username)
        .bind(domain)
        .bind(uri)
        .execute(pool)
        .await
        .expect("seed account");
    }

    let local = fixture.id(Fixture::LOCAL);
    let remote = fixture.id(Fixture::REMOTE);
    let remote_status_uri = format!("https://remote.example/statuses/{}", fixture.suffix);

    for (id, account_id, visibility, is_local, uri, reblog_of_id) in [
        (
            fixture.id(Fixture::ORIGINAL),
            local,
            0_i32,
            Some(true),
            None,
            None,
        ),
        (
            fixture.id(Fixture::REBLOG),
            remote,
            0,
            Some(false),
            None,
            Some(fixture.id(Fixture::ORIGINAL)),
        ),
        (
            fixture.id(Fixture::REMOTE_STATUS),
            remote,
            0,
            Some(false),
            Some(remote_status_uri.as_str()),
            None,
        ),
        (
            fixture.id(Fixture::DIRECT),
            local,
            3,
            Some(true),
            None,
            None,
        ),
        (
            fixture.id(Fixture::CONVERSATION_PARENT),
            local,
            0,
            Some(true),
            None,
            None,
        ),
    ] {
        insert_status(
            pool,
            id,
            account_id,
            visibility,
            is_local,
            uri,
            reblog_of_id,
        )
        .await;
    }
}

async fn insert_status(
    pool: &PgPool,
    id: i64,
    account_id: i64,
    visibility: i32,
    local: Option<bool>,
    uri: Option<&str>,
    reblog_of_id: Option<i64>,
) {
    sqlx::query(
        "INSERT INTO statuses \
         (id, account_id, text, visibility, local, uri, reblog_of_id, created_at, updated_at) \
         VALUES ($1, $2, 'seed', $3, $4, $5, $6, now(), now())",
    )
    .bind(id)
    .bind(account_id)
    .bind(visibility)
    .bind(local)
    .bind(uri)
    .bind(reblog_of_id)
    .execute(pool)
    .await
    .expect("seed status");
}

async fn stat(pool: &PgPool, status_id: i64) -> Option<StatusStat> {
    StatusStat::find_by_status(pool, status_id)
        .await
        .expect("stat")
}

async fn seed_notification(
    pool: &PgPool,
    activity_type: &str,
    activity_id: i64,
    fixture: &Fixture,
) {
    sqlx::query(
        "INSERT INTO notifications \
         (account_id, activity_id, activity_type, from_account_id, type, created_at, updated_at) \
         VALUES ($1, $2, $3, $4, 'favourite', now(), now())",
    )
    .bind(fixture.id(Fixture::LOCAL))
    .bind(activity_id)
    .bind(activity_type)
    .bind(fixture.id(Fixture::REMOTE))
    .execute(pool)
    .await
    .expect("seed notification");
}

async fn notification_count(pool: &PgPool, activity_type: &str, activity_id: i64) -> i64 {
    sqlx::query_scalar(
        "SELECT COUNT(*) FROM notifications WHERE activity_type = $1 AND activity_id = $2",
    )
    .bind(activity_type)
    .bind(activity_id)
    .fetch_one(pool)
    .await
    .expect("count")
}

#[tokio::test]
async fn favouriting_a_reblog_credits_the_reblogged_status_and_moves_its_counter() {
    let fixture = Fixture {
        base: 9_698_100_000,
        suffix: "fav",
    };
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    seed(&pool, &fixture).await;

    let original = fixture.id(Fixture::ORIGINAL);
    let remote = fixture.id(Fixture::REMOTE);

    let favourite = Favourite::create(&pool, &mut redis, remote, fixture.id(Fixture::REBLOG))
        .await
        .expect("create");
    assert_eq!(
        favourite.status_id, original,
        "the before_validation hop must retarget the reblog"
    );
    assert_eq!(stat(&pool, original).await.unwrap().favourites_count(), 1);
    assert!(
        stat(&pool, fixture.id(Fixture::REBLOG)).await.is_none(),
        "the reblog itself must not gain a stat row"
    );

    assert_eq!(
        Favourite::create(&pool, &mut redis, remote, original)
            .await
            .unwrap_err()
            .to_string(),
        "Validation failed: Status has already been taken"
    );

    seed_notification(&pool, "Favourite", favourite.id, &fixture).await;

    favourite
        .destroy(&pool, &mut redis, false)
        .await
        .expect("destroy");

    assert_eq!(stat(&pool, original).await.unwrap().favourites_count(), 0);
    assert_eq!(
        notification_count(&pool, "Favourite", favourite.id).await,
        0,
        "dependent: :destroy must remove the notification"
    );
    assert!(Favourite::find_by_pair(&pool, remote, original)
        .await
        .expect("find")
        .is_none());

    cleanup(&pool, &fixture).await;
}

#[tokio::test]
async fn a_status_marked_for_destruction_keeps_its_counter() {
    let fixture = Fixture {
        base: 9_698_200_000,
        suffix: "mfd",
    };
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    seed(&pool, &fixture).await;

    let original = fixture.id(Fixture::ORIGINAL);
    let favourite = Favourite::create(&pool, &mut redis, fixture.id(Fixture::REMOTE), original)
        .await
        .expect("create");
    assert_eq!(stat(&pool, original).await.unwrap().favourites_count(), 1);

    favourite
        .destroy(&pool, &mut redis, true)
        .await
        .expect("destroy");
    assert_eq!(
        stat(&pool, original).await.unwrap().favourites_count(),
        1,
        "decrement_cache_counters returns early when the status is going away"
    );

    cleanup(&pool, &fixture).await;
}

#[tokio::test]
async fn the_untrusted_pair_moves_together_and_is_clamped_on_save() {
    let fixture = Fixture {
        base: 9_698_300_000,
        suffix: "unt",
    };
    let Some((pool, _redis)) = connect().await else {
        return;
    };
    seed(&pool, &fixture).await;

    let remote_status = fixture.id(Fixture::REMOTE_STATUS);

    status_stat::update_status_stat(
        &pool,
        remote_status,
        status_stat::Changes {
            favourites_count: Some(3),
            untrusted_favourites_count: Some(MAX_UNTRUSTED_COUNT + 500),
            ..status_stat::Changes::default()
        },
    )
    .await
    .expect("seed stat");

    let seeded = stat(&pool, remote_status).await.unwrap();
    assert_eq!(
        seeded.untrusted_favourites_count,
        Some(MAX_UNTRUSTED_COUNT),
        "clamp_untrusted_counts runs before every save"
    );

    let after = status_stat::increment_count(&pool, remote_status, false, Counter::Favourites)
        .await
        .expect("increment");
    assert_eq!(after.favourites_count(), 4);
    assert_eq!(
        after.untrusted_favourites_count,
        Some(MAX_UNTRUSTED_COUNT),
        "the incremented untrusted value clamps back to the ceiling"
    );

    let local_view = status_stat::increment_count(&pool, remote_status, true, Counter::Favourites)
        .await
        .expect("increment");
    assert_eq!(local_view.favourites_count(), 5);
    assert_eq!(
        local_view.untrusted_favourites_count,
        Some(MAX_UNTRUSTED_COUNT),
        "a local status cannot see, and so cannot move, the untrusted column"
    );

    let floored = status_stat::decrement_count(
        &pool,
        fixture.id(Fixture::ORIGINAL),
        true,
        Counter::Favourites,
    )
    .await
    .expect("decrement");
    assert_eq!(
        floored.favourites_count(),
        0,
        "decrementing a status with no stat row builds one and floors at zero"
    );
    assert_eq!(floored.untrusted_favourites_count, None);

    cleanup(&pool, &fixture).await;
}

#[tokio::test]
async fn bookmarking_a_reblog_retargets_it_and_the_pair_is_unique() {
    let fixture = Fixture {
        base: 9_698_400_000,
        suffix: "bmk",
    };
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    seed(&pool, &fixture).await;

    let original = fixture.id(Fixture::ORIGINAL);
    let remote = fixture.id(Fixture::REMOTE);

    let bookmark = Bookmark::create(&pool, &mut redis, remote, fixture.id(Fixture::REBLOG))
        .await
        .expect("create");
    assert_eq!(bookmark.status_id, original);
    assert!(
        stat(&pool, original).await.is_none(),
        "a bookmark has no counter callbacks"
    );

    assert_eq!(
        Bookmark::create(&pool, &mut redis, remote, original)
            .await
            .unwrap_err()
            .to_string(),
        "Validation failed: Status has already been taken"
    );

    bookmark.destroy(&pool, &mut redis).await.expect("destroy");
    assert!(Bookmark::find_by_pair(&pool, remote, original)
        .await
        .expect("find")
        .is_none());

    cleanup(&pool, &fixture).await;
}

#[tokio::test]
async fn unbookmarking_your_own_post_rewinds_the_cleanup_cursor() {
    let fixture = Fixture {
        base: 9_698_500_000,
        suffix: "cln",
    };
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    seed(&pool, &fixture).await;

    let local = fixture.id(Fixture::LOCAL);
    let original = fixture.id(Fixture::ORIGINAL);

    sqlx::query(
        "INSERT INTO account_statuses_cleanup_policies \
         (account_id, enabled, keep_direct, keep_media, keep_pinned, keep_polls, \
          keep_self_bookmark, keep_self_fav, min_status_age, created_at, updated_at) \
         VALUES ($1, TRUE, TRUE, TRUE, TRUE, TRUE, TRUE, TRUE, 1209600, now(), now())",
    )
    .bind(local)
    .execute(&pool)
    .await
    .expect("seed policy");

    let key = format!("account_cleanup:{local}");
    let _: () = redis::cmd("SET")
        .arg(&key)
        .arg(original + 1)
        .query_async(&mut redis)
        .await
        .expect("seed cursor");

    let bookmark = Bookmark::create(&pool, &mut redis, local, original)
        .await
        .expect("create");
    bookmark.destroy(&pool, &mut redis).await.expect("destroy");

    let cursor: Option<String> = redis::cmd("GET")
        .arg(&key)
        .query_async(&mut redis)
        .await
        .expect("read cursor");
    assert_eq!(
        cursor.as_deref(),
        Some(original.to_string().as_str()),
        "the cursor must rewind to the unbookmarked status"
    );

    let _: () = redis::cmd("DEL")
        .arg(&key)
        .query_async(&mut redis)
        .await
        .expect("clear cursor");
    cleanup(&pool, &fixture).await;
}

#[tokio::test]
async fn the_pin_validator_runs_against_the_database() {
    let fixture = Fixture {
        base: 9_698_600_000,
        suffix: "pin",
    };
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    seed(&pool, &fixture).await;

    let local = fixture.id(Fixture::LOCAL);
    let remote = fixture.id(Fixture::REMOTE);
    let original = fixture.id(Fixture::ORIGINAL);

    assert_eq!(
        StatusPin::create(&pool, local, fixture.id(Fixture::REBLOG))
            .await
            .unwrap_err()
            .to_string(),
        "Validation failed: A boost cannot be pinned, Someone else's post cannot be pinned"
    );
    assert_eq!(
        StatusPin::create(&pool, remote, original)
            .await
            .unwrap_err()
            .to_string(),
        "Validation failed: Someone else's post cannot be pinned"
    );
    assert_eq!(
        StatusPin::create(&pool, local, fixture.id(Fixture::DIRECT))
            .await
            .unwrap_err()
            .to_string(),
        "Validation failed: Posts that are only visible to mentioned users cannot be pinned"
    );

    let pin = StatusPin::create(&pool, local, original)
        .await
        .expect("create");
    assert_eq!(pin.status_id, original);

    for offset in 0..4 {
        let id = fixture.id(Fixture::SPARE + offset);
        insert_status(&pool, id, local, 0, Some(true), None, None).await;
        StatusPin::create(&pool, local, id).await.expect("create");
    }
    assert_eq!(
        StatusPin::count_for_account(&pool, local)
            .await
            .expect("count"),
        5
    );

    let sixth = fixture.id(Fixture::SPARE + 4);
    insert_status(&pool, sixth, local, 0, Some(true), None, None).await;
    assert_eq!(
        StatusPin::create(&pool, local, sixth)
            .await
            .unwrap_err()
            .to_string(),
        "Validation failed: You have already pinned the maximum number of posts"
    );

    assert!(
        StatusPin::create(&pool, remote, fixture.id(Fixture::REMOTE_STATUS))
            .await
            .is_ok(),
        "the pin limit applies only to LOCAL accounts"
    );

    pin.destroy(&pool, &mut redis).await.expect("destroy");
    assert!(StatusPin::find_by_pair(&pool, local, original)
        .await
        .expect("find")
        .is_none());
    StatusPin::create(&pool, local, sixth)
        .await
        .expect("a freed slot lets the sixth pin through");

    cleanup(&pool, &fixture).await;
}

#[tokio::test]
async fn mentions_split_by_silence_and_take_their_notification_with_them() {
    let fixture = Fixture {
        base: 9_698_700_000,
        suffix: "mnt",
    };
    let Some((pool, _redis)) = connect().await else {
        return;
    };
    seed(&pool, &fixture).await;

    let local = fixture.id(Fixture::LOCAL);
    let remote = fixture.id(Fixture::REMOTE);
    let status = fixture.id(Fixture::REMOTE_STATUS);

    let loud = Mention::create(&pool, local, status, false)
        .await
        .expect("create");
    let quiet = Mention::create(&pool, remote, status, true)
        .await
        .expect("create");

    assert_eq!(
        Mention::create(&pool, local, status, true)
            .await
            .unwrap_err()
            .to_string(),
        "Validation failed: Account has already been taken"
    );

    assert_eq!(
        Mention::active_for_status(&pool, status)
            .await
            .expect("active")
            .iter()
            .map(|mention| mention.id)
            .collect::<Vec<_>>(),
        vec![loud.id]
    );
    assert_eq!(
        Mention::silent_for_status(&pool, status)
            .await
            .expect("silent")
            .iter()
            .map(|mention| mention.id)
            .collect::<Vec<_>>(),
        vec![quiet.id]
    );
    assert_eq!(
        Mention::for_status(&pool, status).await.expect("all").len(),
        2
    );

    assert_eq!(
        loud.account_username(&pool).await.expect("username"),
        fixture.local_username()
    );
    assert_eq!(
        quiet.account_acct(&pool).await.expect("acct"),
        format!("{}@remote.example", fixture.remote_username())
    );

    seed_notification(&pool, "Mention", loud.id, &fixture).await;
    loud.destroy(&pool).await.expect("destroy");
    assert_eq!(notification_count(&pool, "Mention", loud.id).await, 0);

    cleanup(&pool, &fixture).await;
}

#[tokio::test]
async fn a_conversation_takes_its_parent_account_from_its_parent_status() {
    let fixture = Fixture {
        base: 9_698_800_000,
        suffix: "cnv",
    };
    let Some((pool, _redis)) = connect().await else {
        return;
    };
    seed(&pool, &fixture).await;

    let local = fixture.id(Fixture::LOCAL);
    let parent = fixture.id(Fixture::CONVERSATION_PARENT);

    let conversation = Conversation::create(&pool, None, Some(parent))
        .await
        .expect("create");
    assert_eq!(conversation.parent_account_id, Some(local));
    assert_eq!(conversation.to_param(), Some(format!("{local}-{parent}")));
    assert!(conversation.is_local());
    assert_eq!(conversation.object_type(), "conversation");

    let uri = conversation_uri(&fixture);
    let remote = Conversation::create(&pool, Some(&uri), None)
        .await
        .expect("create");
    assert!(!remote.is_local());
    assert_eq!(remote.parent_account_id, None);
    assert_eq!(remote.to_param(), None);

    assert_eq!(
        Conversation::create(&pool, Some(&uri), None)
            .await
            .unwrap_err()
            .to_string(),
        "Validation failed: Uri has already been taken"
    );

    let statuses = conversation.statuses(&pool).await.expect("statuses");
    assert!(statuses.is_empty());

    let locals = Conversation::local(&pool).await.expect("local scope");
    assert!(locals.iter().any(|row| row.id == conversation.id));
    assert!(locals.iter().all(|row| row.uri.is_none()));

    let _ = sqlx::query("DELETE FROM conversations WHERE id = ANY($1)")
        .bind(vec![conversation.id, remote.id])
        .execute(&pool)
        .await;
    cleanup(&pool, &fixture).await;
}
