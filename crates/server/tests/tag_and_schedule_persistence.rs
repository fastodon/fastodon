use crate::support::jobs::stream_job_payloads;
use chrono::{Duration, NaiveDateTime, Utc};
use mastodon::app::helpers::routing_helper::AssetConfig;
use mastodon::app::lib::activitypub::tag_manager::Uris;
use mastodon::app::lib::ostatus::tag_manager::OStatusTagManager;
use mastodon::app::serializers::ap_serializer::Ctx;
use mastodon::app::services::create_featured_tag_service::{
    self, NameOrTag, Outcome, PayloadContext,
};
use mastodon::app::services::process_hashtags_service;
use mastodon::app::workers::remove_featured_tag_worker;
use mastodon::config::routes::Routes;
use mastodon::models::account;
use mastodon::models::featured_tag::{self, FeaturedTag};
use mastodon::models::generated_annual_report::GeneratedAnnualReport;
use mastodon::models::scheduled_status::{self, ScheduledStatus};
use mastodon::models::tag::TagRow;
use mastodon::models::tag_follow::{self, TagFollow};
use mastodon::vendor::json_ld::context::NoRemoteContexts;
use redis::aio::ConnectionManager;
use sqlx::PgPool;

struct Fixture {
    base: i64,
    suffix: &'static str,
}

impl Fixture {
    const LOCAL: i64 = 1;
    const REMOTE: i64 = 2;
    const STATUS: i64 = 100;

    fn id(&self, offset: i64) -> i64 {
        self.base + offset
    }

    fn accounts(&self) -> Vec<i64> {
        vec![self.id(Self::LOCAL), self.id(Self::REMOTE)]
    }

    fn statuses(&self) -> Vec<i64> {
        (0..20)
            .map(|offset| self.id(Self::STATUS + offset))
            .collect()
    }

    fn tag_name(&self, index: usize) -> String {
        format!("feat{}{index}", self.suffix)
    }
}

async fn connect() -> Option<(PgPool, ConnectionManager)> {
    crate::support::db::pg_and_redis("redis://127.0.0.1:6379/5").await
}

async fn cleanup(pool: &PgPool, fixture: &Fixture) {
    let accounts = fixture.accounts();
    let statuses = fixture.statuses();
    let mut names: Vec<String> = (0..14).map(|index| fixture.tag_name(index)).collect();
    names.extend([
        format!("servicetag{}", fixture.suffix),
        format!("invalidtag{}", fixture.suffix),
        format!("old{}", fixture.suffix),
        format!("one{}", fixture.suffix),
        format!("two{}", fixture.suffix),
        format!("supplied{}", fixture.suffix),
        format!("ignored{}", fixture.suffix),
        format!("private{}", fixture.suffix),
    ]);

    let _ = sqlx::query("DELETE FROM statuses_tags WHERE status_id = ANY($1)")
        .bind(&statuses)
        .execute(pool)
        .await;
    for table in ["featured_tags", "tag_follows"] {
        let _ = sqlx::query(sqlx::AssertSqlSafe(format!(
            "DELETE FROM {table} WHERE account_id = ANY($1)"
        )))
        .bind(&accounts)
        .execute(pool)
        .await;
    }
    let _ = sqlx::query("DELETE FROM generated_annual_reports WHERE account_id = ANY($1)")
        .bind(&accounts)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM media_attachments WHERE account_id = ANY($1)")
        .bind(&accounts)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM scheduled_statuses WHERE account_id = ANY($1)")
        .bind(&accounts)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM statuses WHERE id = ANY($1)")
        .bind(&statuses)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE account_id = ANY($1)")
        .bind(&accounts)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id = ANY($1)")
        .bind(&accounts)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM tags WHERE name = ANY($1)")
        .bind(&names)
        .execute(pool)
        .await;
}

async fn seed_accounts(pool: &PgPool, fixture: &Fixture) {
    cleanup(pool, fixture).await;

    for (id, username, domain, uri) in [
        (
            fixture.id(Fixture::LOCAL),
            format!("tagslocal{}", fixture.suffix),
            None,
            String::new(),
        ),
        (
            fixture.id(Fixture::REMOTE),
            format!("tagsremote{}", fixture.suffix),
            Some("remote.example"),
            format!("https://remote.example/users/{}", fixture.suffix),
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
}

async fn seed_status(
    pool: &PgPool,
    id: i64,
    account_id: i64,
    visibility: i32,
    created_at: NaiveDateTime,
    deleted: bool,
) {
    sqlx::query(
        "INSERT INTO statuses \
         (id, account_id, text, visibility, deleted_at, created_at, updated_at) \
         VALUES ($1, $2, 'seed', $3, $4, $5, $5)",
    )
    .bind(id)
    .bind(account_id)
    .bind(visibility)
    .bind(if deleted { Some(created_at) } else { None })
    .bind(created_at)
    .execute(pool)
    .await
    .expect("seed status");
}

async fn tag_status(pool: &PgPool, status_id: i64, tag_id: i64) {
    sqlx::query("INSERT INTO statuses_tags (status_id, tag_id) VALUES ($1, $2)")
        .bind(status_id)
        .bind(tag_id)
        .execute(pool)
        .await
        .expect("tag status");
}

#[tokio::test]
async fn featuring_a_tag_counts_only_the_statuses_the_public_can_see() {
    let fixture = Fixture {
        base: 9_699_100_000,
        suffix: "ft",
    };
    let Some((pool, _redis)) = connect().await else {
        return;
    };
    seed_accounts(&pool, &fixture).await;

    let local = fixture.id(Fixture::LOCAL);
    let name = fixture.tag_name(0);
    let tag = TagRow::find_or_create_by_names(&pool, &[name.as_str()])
        .await
        .expect("tag")
        .remove(0);

    let base = Utc::now().naive_utc() - Duration::days(10);
    let public = fixture.id(Fixture::STATUS);
    let unlisted = fixture.id(Fixture::STATUS + 1);
    let private = fixture.id(Fixture::STATUS + 2);
    let discarded = fixture.id(Fixture::STATUS + 3);

    seed_status(&pool, public, local, 0, base, false).await;
    seed_status(&pool, unlisted, local, 1, base + Duration::hours(1), false).await;
    seed_status(&pool, private, local, 2, base + Duration::hours(2), false).await;
    seed_status(&pool, discarded, local, 0, base + Duration::hours(3), true).await;
    for status in [public, unlisted, private, discarded] {
        tag_status(&pool, status, tag.id).await;
    }

    let featured = FeaturedTag::create(&pool, local, &format!("#{name}"))
        .await
        .expect("create");
    assert_eq!(featured.tag_id, tag.id);
    assert_eq!(featured.name.as_deref(), Some(name.as_str()));
    assert_eq!(
        featured.statuses_count, 2,
        "private and discarded statuses are excluded"
    );
    assert_eq!(
        featured.last_status_at.map(|at| at.and_utc().timestamp()),
        Some((base + Duration::hours(1)).and_utc().timestamp()),
        "the newest VISIBLE tagged status wins, not the newest tagged status"
    );

    assert_eq!(
        FeaturedTag::create(&pool, local, &name)
            .await
            .unwrap_err()
            .to_string(),
        "Validation failed: Tag has already been taken"
    );
    assert_eq!(
        FeaturedTag::create(&pool, local, "   ")
            .await
            .unwrap_err()
            .to_string(),
        "Validation failed: Name can't be blank"
    );
    assert_eq!(
        FeaturedTag::create(&pool, local, "not a tag")
            .await
            .unwrap_err()
            .to_string(),
        "Validation failed: Name is invalid"
    );

    assert_eq!(
        FeaturedTag::by_name(&pool, local, &name)
            .await
            .expect("by_name")
            .map(|row| row.id),
        Some(featured.id)
    );
    assert_eq!(featured.display_name(&tag), name);
    assert!(featured.sign());

    cleanup(&pool, &fixture).await;
}

#[tokio::test]
async fn processing_hashtags_replaces_associations_and_updates_only_distributable_features() {
    let fixture = Fixture {
        base: 9_699_800_000,
        suffix: "phs",
    };
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    seed_accounts(&pool, &fixture).await;

    let local = fixture.id(Fixture::LOCAL);
    let public_status = fixture.id(Fixture::STATUS);
    let remote_status = fixture.id(Fixture::STATUS + 1);
    let private_status = fixture.id(Fixture::STATUS + 2);
    let created_at = Utc::now().naive_utc() - Duration::hours(2);
    seed_status(&pool, public_status, local, 0, created_at, false).await;
    seed_status(&pool, remote_status, local, 0, created_at, false).await;
    seed_status(&pool, private_status, local, 2, created_at, false).await;
    sqlx::query(
        "UPDATE statuses SET text = CASE id \
         WHEN $1 THEN '#OnePhs and #TwoPhs' \
         WHEN $2 THEN '#IgnoredPhs' \
         ELSE '#PrivatePhs' END, \
         uri = CASE WHEN id = $2 THEN 'https://remote.example/statuses/phs' ELSE NULL END \
         WHERE id = ANY($3)",
    )
    .bind(public_status)
    .bind(remote_status)
    .bind(vec![public_status, remote_status, private_status])
    .execute(&pool)
    .await
    .expect("status contents");

    let old = TagRow::find_or_create_by_names(&pool, &["OldPhs"])
        .await
        .expect("old tag")
        .remove(0);
    let one = TagRow::find_or_create_by_names(&pool, &["OnePhs"])
        .await
        .expect("one tag")
        .remove(0);
    let private = TagRow::find_or_create_by_names(&pool, &["PrivatePhs"])
        .await
        .expect("private tag")
        .remove(0);
    tag_status(&pool, public_status, old.id).await;
    let old_feature = FeaturedTag::create_for_tag(&pool, local, &old)
        .await
        .expect("old feature");
    let one_feature = FeaturedTag::create_for_tag(&pool, local, &one)
        .await
        .expect("one feature");
    let private_feature = FeaturedTag::create_for_tag(&pool, local, &private)
        .await
        .expect("private feature");
    assert_eq!(old_feature.statuses_count, 1);
    assert_eq!(one_feature.statuses_count, 0);
    assert_eq!(private_feature.statuses_count, 0);

    let public = mastodon::models::status::StatusRow::find(&pool, public_status)
        .await
        .expect("public status");
    process_hashtags_service::call(&pool, &mut redis, &public, &["IgnoredPhs".to_owned()])
        .await
        .expect("local hashtags");
    let local_names = process_hashtags_service::status_tags(&pool, public_status)
        .await
        .expect("local tags")
        .into_iter()
        .map(|tag| tag.name)
        .collect::<std::collections::HashSet<_>>();
    assert_eq!(
        local_names,
        ["onephs".to_owned(), "twophs".to_owned()]
            .into_iter()
            .collect()
    );
    assert_eq!(
        FeaturedTag::find(&pool, old_feature.id)
            .await
            .expect("old feature")
            .statuses_count,
        0
    );
    assert_eq!(
        FeaturedTag::find(&pool, one_feature.id)
            .await
            .expect("one feature")
            .statuses_count,
        1
    );

    let remote = mastodon::models::status::StatusRow::find(&pool, remote_status)
        .await
        .expect("remote status");
    process_hashtags_service::call(&pool, &mut redis, &remote, &["SuppliedPhs".to_owned()])
        .await
        .expect("remote hashtags");
    assert_eq!(
        process_hashtags_service::status_tags(&pool, remote_status)
            .await
            .expect("remote tags")
            .into_iter()
            .map(|tag| tag.name)
            .collect::<Vec<_>>(),
        ["suppliedphs"]
    );

    let hidden = mastodon::models::status::StatusRow::find(&pool, private_status)
        .await
        .expect("private status");
    process_hashtags_service::call(&pool, &mut redis, &hidden, &[])
        .await
        .expect("private hashtags");
    assert_eq!(
        FeaturedTag::find(&pool, private_feature.id)
            .await
            .expect("private feature")
            .statuses_count,
        0
    );

    cleanup(&pool, &fixture).await;
}

#[tokio::test]
async fn the_featured_tag_counter_walks_back_to_the_previous_visible_status() {
    let fixture = Fixture {
        base: 9_699_200_000,
        suffix: "fc",
    };
    let Some((pool, _redis)) = connect().await else {
        return;
    };
    seed_accounts(&pool, &fixture).await;

    let local = fixture.id(Fixture::LOCAL);
    let name = fixture.tag_name(0);
    let tag = TagRow::find_or_create_by_names(&pool, &[name.as_str()])
        .await
        .expect("tag")
        .remove(0);

    let base = Utc::now().naive_utc() - Duration::days(10);
    let older = fixture.id(Fixture::STATUS);
    let newest = fixture.id(Fixture::STATUS + 1);
    seed_status(&pool, older, local, 0, base, false).await;
    seed_status(&pool, newest, local, 0, base + Duration::hours(5), false).await;
    tag_status(&pool, older, tag.id).await;
    tag_status(&pool, newest, tag.id).await;

    let featured = FeaturedTag::create(&pool, local, &name)
        .await
        .expect("create");
    assert_eq!(featured.statuses_count, 2);

    let bumped = featured
        .increment(&pool, base + Duration::hours(9))
        .await
        .expect("increment");
    assert_eq!(bumped.statuses_count, 3);
    assert_eq!(
        bumped.last_status_at.map(|at| at.and_utc().timestamp()),
        Some((base + Duration::hours(9)).and_utc().timestamp())
    );

    let unchanged_timestamp = bumped
        .decrement(&pool, older, base)
        .await
        .expect("decrement");
    assert_eq!(unchanged_timestamp.statuses_count, 2);
    assert_eq!(
        unchanged_timestamp
            .last_status_at
            .map(|at| at.and_utc().timestamp()),
        Some((base + Duration::hours(9)).and_utc().timestamp()),
        "deleting an older status must not move last_status_at"
    );

    let walked = unchanged_timestamp
        .decrement(&pool, newest, base + Duration::hours(20))
        .await
        .expect("decrement");
    assert_eq!(walked.statuses_count, 1);
    assert_eq!(
        walked.last_status_at.map(|at| at.and_utc().timestamp()),
        Some(base.and_utc().timestamp()),
        "the newest remaining status below the deleted id supplies the timestamp"
    );

    let emptied = walked
        .decrement(&pool, older, base)
        .await
        .expect("decrement");
    assert_eq!(emptied.statuses_count, 0);
    assert_eq!(emptied.last_status_at, None);

    cleanup(&pool, &fixture).await;
}

#[tokio::test]
async fn the_featured_tag_limit_is_local_only() {
    let fixture = Fixture {
        base: 9_699_300_000,
        suffix: "fl",
    };
    let Some((pool, _redis)) = connect().await else {
        return;
    };
    seed_accounts(&pool, &fixture).await;

    let local = fixture.id(Fixture::LOCAL);
    let remote = fixture.id(Fixture::REMOTE);

    for index in 0..featured_tag::LIMIT {
        let name = fixture.tag_name(index as usize);
        FeaturedTag::create(&pool, local, &name)
            .await
            .expect("create");
        FeaturedTag::create(&pool, remote, &name)
            .await
            .expect("create");
    }
    assert_eq!(
        FeaturedTag::count_for_account(&pool, local)
            .await
            .expect("count"),
        featured_tag::LIMIT
    );

    let overflow = fixture.tag_name(featured_tag::LIMIT as usize);
    assert_eq!(
        FeaturedTag::create(&pool, local, &overflow)
            .await
            .unwrap_err()
            .to_string(),
        "Validation failed: You have already featured the maximum number of hashtags"
    );
    FeaturedTag::create(&pool, remote, &overflow)
        .await
        .expect("a remote account is not held to the limit");

    let owned = FeaturedTag::for_account(&pool, local).await.expect("list");
    assert_eq!(owned.len(), featured_tag::LIMIT as usize);
    owned[0].destroy(&pool).await.expect("destroy");
    FeaturedTag::create(&pool, local, &overflow)
        .await
        .expect("a freed slot lets the next tag through");

    cleanup(&pool, &fixture).await;
}

#[tokio::test]
async fn scheduling_a_status_enforces_the_offset_and_both_limits() {
    let fixture = Fixture {
        base: 9_699_400_000,
        suffix: "ss",
    };
    let Some((pool, _redis)) = connect().await else {
        return;
    };
    seed_accounts(&pool, &fixture).await;

    let local = fixture.id(Fixture::LOCAL);
    let now = Utc::now().naive_utc();

    assert_eq!(
        ScheduledStatus::create(&pool, local, Some(now + Duration::minutes(4)), None)
            .await
            .unwrap_err()
            .to_string(),
        "Validation failed: Scheduled at date must be in the future"
    );

    let params = serde_json::json!({"text": "hello"});
    let scheduled =
        ScheduledStatus::create(&pool, local, Some(now + Duration::hours(2)), Some(&params))
            .await
            .expect("create");
    assert_eq!(scheduled.params.as_ref(), Some(&params));
    assert_eq!(
        ScheduledStatus::find_for_account(&pool, local, scheduled.id)
            .await
            .expect("find")
            .id,
        scheduled.id
    );

    let same_day = now + Duration::hours(2);
    for _ in 1..scheduled_status::DAILY_LIMIT {
        ScheduledStatus::create(&pool, local, Some(same_day), None)
            .await
            .expect("create");
    }
    assert_eq!(
        ScheduledStatus::daily_count(&pool, local, Some(same_day))
            .await
            .expect("count"),
        scheduled_status::DAILY_LIMIT
    );
    assert_eq!(
        ScheduledStatus::create(&pool, local, Some(same_day), None)
            .await
            .unwrap_err()
            .to_string(),
        "Validation failed: You have exceeded the limit of 25 scheduled posts for today"
    );
    // The limit messages are `I18n.t(..., count:)` in the request's locale.
    let localized = mastodon::app::controllers::concerns::localized::scope_request(
        mastodon::app::controllers::concerns::localized::LocaleRequest {
            lang: Some("de".to_owned()),
            accept_language: None,
        },
        ScheduledStatus::create(&pool, local, Some(same_day), None),
    )
    .await
    .unwrap_err();
    assert!(
        matches!(
            &localized,
            mastodon::error::AppError::Validation(message)
                if message == "Du hast das Limit von 25 geplanten Beiträgen für heute erreicht"
        ),
        "{localized:?}"
    );
    ScheduledStatus::create(&pool, local, Some(now + Duration::days(2)), None)
        .await
        .expect("another day has its own daily budget");

    let media_id = 9_699_400_900_i64;
    sqlx::query(
        "INSERT INTO media_attachments \
         (id, account_id, scheduled_status_id, created_at, updated_at) \
         VALUES ($1, $2, $3, now(), now())",
    )
    .bind(media_id)
    .bind(local)
    .bind(scheduled.id)
    .execute(&pool)
    .await
    .expect("seed media");

    scheduled.destroy(&pool).await.expect("destroy");
    let orphaned: Option<i64> =
        sqlx::query_scalar("SELECT scheduled_status_id FROM media_attachments WHERE id = $1")
            .bind(media_id)
            .fetch_one(&pool)
            .await
            .expect("read media");
    assert_eq!(orphaned, None, "dependent: :nullify must clear the link");
    let _ = sqlx::query("DELETE FROM media_attachments WHERE id = $1")
        .bind(media_id)
        .execute(&pool)
        .await;

    cleanup(&pool, &fixture).await;
}

#[tokio::test]
async fn an_annual_report_is_generated_once_and_viewed_once() {
    let fixture = Fixture {
        base: 9_699_500_000,
        suffix: "ar",
    };
    let Some((pool, _redis)) = connect().await else {
        return;
    };
    seed_accounts(&pool, &fixture).await;

    let local = fixture.id(Fixture::LOCAL);
    let data = serde_json::json!({
        "archetype": "oracle",
        "top_statuses": {"by_reblogs": "12", "by_favourites": null, "by_replies": null},
    });

    assert!(!GeneratedAnnualReport::exists(&pool, local, 2025)
        .await
        .expect("exists"));

    let report = GeneratedAnnualReport::create(&pool, local, 2025, 2, &data, "deadbeefdeadbeef")
        .await
        .expect("create");
    assert!(GeneratedAnnualReport::exists(&pool, local, 2025)
        .await
        .expect("exists"));
    assert!(!report.is_viewed());
    assert_eq!(report.account_ids(), Some(vec![local]));
    assert_eq!(report.status_ids().len(), 3);

    assert_eq!(
        GeneratedAnnualReport::pending(&pool, local)
            .await
            .expect("pending")
            .len(),
        1
    );

    let viewed = report.view(&pool).await.expect("view");
    assert!(viewed.is_viewed());
    assert!(GeneratedAnnualReport::pending(&pool, local)
        .await
        .expect("pending")
        .is_empty());

    cleanup(&pool, &fixture).await;
}

#[tokio::test]
async fn tag_follows_for_local_distribution_need_a_recently_signed_in_user() {
    let fixture = Fixture {
        base: 9_699_600_000,
        suffix: "tf",
    };
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    seed_accounts(&pool, &fixture).await;

    let local = fixture.id(Fixture::LOCAL);
    let remote = fixture.id(Fixture::REMOTE);
    let name = fixture.tag_name(0);
    let tag = TagRow::find_or_create_by_names(&pool, &[name.as_str()])
        .await
        .expect("tag")
        .remove(0);

    let follow = TagFollow::create(&pool, &mut redis, local, tag.id, false)
        .await
        .expect("create");
    TagFollow::create(&pool, &mut redis, remote, tag.id, false)
        .await
        .expect("create");
    assert_eq!(
        TagFollow::find_by_pair(&pool, local, tag.id)
            .await
            .expect("find")
            .map(|row| row.id),
        Some(follow.id)
    );

    assert!(
        tag_follow::for_local_distribution(&pool, tag.id)
            .await
            .expect("distribution")
            .is_empty(),
        "neither follower has a user row yet"
    );

    for (account_id, days_ago) in [(local, 1_i64), (remote, 400)] {
        sqlx::query(
            "INSERT INTO users (account_id, email, current_sign_in_at, created_at, updated_at) \
             VALUES ($1, $2, now() - make_interval(days => $3::int), now(), now())",
        )
        .bind(account_id)
        .bind(format!("{}-{account_id}@example.com", fixture.suffix))
        .bind(days_ago as i32)
        .execute(&pool)
        .await
        .expect("seed user");
    }

    assert_eq!(
        tag_follow::for_local_distribution(&pool, tag.id)
            .await
            .expect("distribution"),
        vec![local],
        "only the recently signed-in follower is fanned out to"
    );

    follow.destroy(&pool).await.expect("destroy");
    assert!(TagFollow::find_by_pair(&pool, local, tag.id)
        .await
        .expect("find")
        .is_none());

    cleanup(&pool, &fixture).await;
}

#[tokio::test]
async fn featured_tag_services_persist_idempotently_and_distribute_exact_activities() {
    let fixture = Fixture {
        base: 9_699_700_000,
        suffix: "fsvc",
    };
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    seed_accounts(&pool, &fixture).await;

    let local = account::find(&pool, fixture.id(Fixture::LOCAL))
        .await
        .expect("local account");
    let remote = account::find(&pool, fixture.id(Fixture::REMOTE))
        .await
        .expect("remote account");
    let routes = Routes::new("web.example", true);
    let serializer = Ctx {
        uris: Uris::new(routes.clone()),
        routes,
        ostatus: OStatusTagManager::new("local.example"),
        assets: AssetConfig {
            asset_host: None,
            relative_url_root: None,
            use_s3: false,
            use_swift: false,
        },
    };
    let context = PayloadContext {
        serializer: &serializer,
        loader: &NoRemoteContexts,
        authorized_fetch_mode: true,
        created: "2026-08-02T00:00:00Z",
    };
    let queue = "push";
    let before: Vec<String> = stream_job_payloads(&mut redis, queue).await;

    let first = create_featured_tag_service::call(
        &pool,
        &mut redis,
        &local,
        NameOrTag::Name("#ServiceTagFsvc"),
        true,
        &context,
    )
    .await
    .expect("create service");
    let featured_tag = match first {
        Outcome::Persisted {
            featured_tag,
            created: true,
        } => featured_tag,
        _ => panic!("first call must persist"),
    };
    let tag = TagRow::find(&pool, featured_tag.tag_id).await.expect("tag");

    assert!(matches!(
        create_featured_tag_service::call(
            &pool,
            &mut redis,
            &local,
            NameOrTag::Tag(&tag),
            true,
            &context,
        )
        .await
        .expect("idempotent create"),
        Outcome::Persisted { created: false, .. }
    ));
    assert!(matches!(
        create_featured_tag_service::call(
            &pool,
            &mut redis,
            &local,
            NameOrTag::Name("invalid tag fsvc"),
            false,
            &context,
        )
        .await
        .expect("non-raising validation"),
        Outcome::Invalid { .. }
    ));
    assert!(create_featured_tag_service::call(
        &pool,
        &mut redis,
        &remote,
        NameOrTag::Name("remote"),
        true,
        &context,
    )
    .await
    .is_err());

    remove_featured_tag_worker::perform(&pool, &mut redis, local.id, featured_tag.id, &context)
        .await
        .expect("remove worker");
    remove_featured_tag_worker::perform(&pool, &mut redis, local.id, featured_tag.id, &context)
        .await
        .expect("missing featured tag");
    assert!(FeaturedTag::find_by_pair(&pool, local.id, tag.id)
        .await
        .expect("lookup")
        .is_none());

    let after: Vec<String> = stream_job_payloads(&mut redis, queue).await;
    let new_jobs = after
        .iter()
        .filter(|raw| !before.contains(raw))
        .filter_map(|raw| serde_json::from_str::<serde_json::Value>(raw).ok())
        .filter(|job| {
            job["class"] == "ActivityPub::AccountRawDistributionWorker"
                && job["args"][1] == local.id
        })
        .collect::<Vec<_>>();
    assert_eq!(new_jobs.len(), 2);
    let mut activities = new_jobs
        .iter()
        .map(|job| {
            serde_json::from_str::<serde_json::Value>(job["args"][0].as_str().unwrap()).unwrap()
        })
        .collect::<Vec<_>>();
    activities.sort_by_key(|activity| activity["type"].as_str().unwrap().to_owned());
    assert_eq!(activities[0]["type"], "Add");
    assert_eq!(activities[1]["type"], "Remove");
    for activity in &activities {
        assert_eq!(
            activity["actor"],
            format!("https://web.example/ap/users/{}", local.id)
        );
        assert_eq!(
            activity["target"],
            format!(
                "https://web.example/ap/users/{}/collections/featured",
                local.id
            )
        );
        assert_eq!(
            activity["object"],
            serde_json::json!({
                "type": "Hashtag",
                "href": format!("https://web.example/tags/{}", tag.name),
                "name": format!("#{}", featured_tag.display_name(&tag))
            })
        );
    }

    let fresh: Vec<String> = after
        .iter()
        .filter(|raw| !before.contains(raw))
        .cloned()
        .collect();
    discard_stream_jobs(&mut redis, queue, &fresh).await;
    cleanup(&pool, &fixture).await;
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
