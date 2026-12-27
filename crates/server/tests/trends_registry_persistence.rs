use chrono::{DateTime, Utc};
use mastodon::app::workers::{admin_mail_delivery, mail_delivery_job};
use mastodon::models::preview_card::PreviewCard;
use mastodon::models::status::StatusRow;
use mastodon::models::tag::TagRow;
use mastodon::models::trends::{self, history::History};
use mastodon::models::user_role::Privilege;
use redis::AsyncCommands;
use sqlx::PgPool;

const ACCOUNT: i64 = 9_699_830_001;
const STATUS: i64 = 9_699_830_002;
const TAG: i64 = 9_699_830_003;
const CARD: i64 = 9_699_830_004;
const DOMAIN: &str = "trends.registry.example";

const REVIEWER_ACCOUNT: i64 = 9_699_830_011;
const REVIEWER_USER: i64 = 9_699_830_012;
const REVIEWER_ROLE: i64 = 9_699_830_013;
const OPTED_OUT_ACCOUNT: i64 = 9_699_830_014;
const OPTED_OUT_USER: i64 = 9_699_830_015;
const BYSTANDER_ACCOUNT: i64 = 9_699_830_016;
const BYSTANDER_USER: i64 = 9_699_830_017;
const REVIEW_TAG: i64 = 9_699_830_018;

async fn connect() -> Option<(PgPool, redis::aio::ConnectionManager)> {
    crate::support::db::pg_and_redis("redis://127.0.0.1:6379/5").await
}

async fn cleanup(pool: &PgPool, redis: &mut redis::aio::ConnectionManager, at_time: DateTime<Utc>) {
    let _ = sqlx::query("DELETE FROM preview_card_trends WHERE preview_card_id=$1")
        .bind(CARD)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM status_trends WHERE status_id=$1")
        .bind(STATUS)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM tag_trends WHERE tag_id=$1")
        .bind(TAG)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM preview_cards_statuses WHERE preview_card_id=$1")
        .bind(CARD)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM statuses_tags WHERE status_id=$1 OR tag_id=$2")
        .bind(STATUS)
        .bind(TAG)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM status_stats WHERE status_id=$1")
        .bind(STATUS)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM statuses WHERE id=$1")
        .bind(STATUS)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM tags WHERE id=$1")
        .bind(TAG)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM preview_cards WHERE id=$1")
        .bind(CARD)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM preview_card_providers WHERE domain=$1")
        .bind(DOMAIN)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id=$1")
        .bind(ACCOUNT)
        .execute(pool)
        .await;
    let mut keys = vec![
        trends::base::used_key(trends::links::PREFIX, at_time),
        trends::base::used_key(trends::tags::PREFIX, at_time),
        trends::base::used_key(trends::statuses::PREFIX, at_time),
    ];
    for (prefix, id) in [("links", CARD), ("tags", TAG)] {
        for day in [at_time, at_time - chrono::Duration::days(1)] {
            let history = History::new(prefix, id).get(day);
            keys.push(history.uses_key());
            keys.push(history.accounts_key());
        }
    }
    let _: Result<i64, _> = redis.del(keys).await;
}

#[tokio::test]
async fn trends_registry_registers_refreshes_queries_and_requests_review() {
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    let at_time = Utc::now();
    cleanup(&pool, &mut redis, at_time).await;
    sqlx::query(
        "INSERT INTO accounts (id,username,discoverable,trendable,created_at,updated_at) \
         VALUES ($1,'trends-registry',TRUE,FALSE,now(),now())",
    )
    .bind(ACCOUNT)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO statuses (id,account_id,text,language,visibility,created_at,updated_at) \
         VALUES ($1,$2,'','en',0,now()-interval '2 hours',now())",
    )
    .bind(STATUS)
    .bind(ACCOUNT)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO status_stats \
         (status_id,reblogs_count,favourites_count,created_at,updated_at) \
         VALUES ($1,5,5,now(),now())",
    )
    .bind(STATUS)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO tags (id,name,created_at,updated_at) VALUES ($1,'registrytag',now(),now())",
    )
    .bind(TAG)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO statuses_tags (status_id,tag_id) VALUES ($1,$2)")
        .bind(STATUS)
        .bind(TAG)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO preview_cards \
         (id,url,title,description,provider_name,image_file_name,language,link_type,type,created_at,updated_at) \
         VALUES ($1,$2,'Title','Description','Provider','image.png','en',1,0,now(),now())",
    )
    .bind(CARD)
    .bind(format!("https://{DOMAIN}/article"))
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO preview_cards_statuses (preview_card_id,status_id,url) VALUES ($1,$2,$3)",
    )
    .bind(CARD)
    .bind(STATUS)
    .bind(format!("https://{DOMAIN}/article"))
    .execute(&pool)
    .await
    .unwrap();

    let status = StatusRow::find(&pool, STATUS).await.unwrap();
    trends::register(&pool, &mut redis, &status, at_time)
        .await
        .unwrap();
    let card = PreviewCard::find(&pool, CARD).await.unwrap();
    let tag = TagRow::find(&pool, TAG).await.unwrap();
    for account_id in 2..=6 {
        trends::links::add(&mut redis, &card, account_id, at_time)
            .await
            .unwrap();
        trends::tags::add(&mut redis, tag.id, account_id, at_time)
            .await
            .unwrap();
    }
    trends::refresh(&pool, &mut redis, at_time, false)
        .await
        .unwrap();
    assert!(sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT 1 FROM preview_card_trends WHERE preview_card_id=$1 AND score>0)"
    )
    .bind(CARD)
    .fetch_one(&pool)
    .await
    .unwrap());
    assert!(sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT 1 FROM tag_trends WHERE tag_id=$1 AND score>0)"
    )
    .bind(TAG)
    .fetch_one(&pool)
    .await
    .unwrap());
    assert!(sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT 1 FROM status_trends WHERE status_id=$1 AND score>0)"
    )
    .bind(STATUS)
    .fetch_one(&pool)
    .await
    .unwrap());

    let review = trends::request_review(&pool, &mut redis, at_time, true, false)
        .await
        .unwrap();
    assert!(review.links.iter().any(|row| row.id == CARD));
    assert!(review.tags.iter().any(|row| row.id == TAG));
    assert!(review.statuses.iter().any(|row| row.id == STATUS));
    assert!(sqlx::query_scalar::<_, bool>(
        "SELECT requested_review_at IS NOT NULL FROM preview_card_providers WHERE domain=$1"
    )
    .bind(DOMAIN)
    .fetch_one(&pool)
    .await
    .unwrap());

    sqlx::query("UPDATE preview_card_trends SET allowed=TRUE WHERE preview_card_id=$1")
        .bind(CARD)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE tag_trends SET allowed=TRUE WHERE tag_id=$1")
        .bind(TAG)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE status_trends SET allowed=TRUE WHERE status_id=$1")
        .bind(STATUS)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        trends::links::query()
            .allowed()
            .in_locale(["en".to_owned()])
            .offset(0)
            .limit(1)
            .links(&pool)
            .await
            .unwrap()[0]
            .id,
        CARD
    );
    assert!(trends::tags::query()
        .allowed()
        .tags(&pool)
        .await
        .unwrap()
        .iter()
        .any(|row| row.id == TAG));
    assert!(trends::statuses::query()
        .allowed()
        .statuses(&pool)
        .await
        .unwrap()
        .iter()
        .any(|row| row.id == STATUS));
    assert!(trends::available_locales().contains(&"en".to_owned()));
    assert!(
        trends::request_review(&pool, &mut redis, at_time, false, false)
            .await
            .unwrap()
            .is_empty()
    );
    cleanup(&pool, &mut redis, at_time).await;
}

async fn cleanup_reviewers(pool: &PgPool, redis: &mut redis::aio::ConnectionManager) {
    for user_id in [REVIEWER_USER, OPTED_OUT_USER, BYSTANDER_USER] {
        let _ = sqlx::query("DELETE FROM users WHERE id=$1")
            .bind(user_id)
            .execute(pool)
            .await;
    }
    let _ = sqlx::query("DELETE FROM user_roles WHERE id=$1")
        .bind(REVIEWER_ROLE)
        .execute(pool)
        .await;
    for account_id in [REVIEWER_ACCOUNT, OPTED_OUT_ACCOUNT, BYSTANDER_ACCOUNT] {
        let _ = sqlx::query("DELETE FROM accounts WHERE id=$1")
            .bind(account_id)
            .execute(pool)
            .await;
    }
    let _ = sqlx::query("DELETE FROM tags WHERE id=$1")
        .bind(REVIEW_TAG)
        .execute(pool)
        .await;
    let _: Result<i64, _> = redis
        .del(mastodon::app::jobs::queue_key(
            mail_delivery_job::NATIVE_QUEUE,
        ))
        .await;
}

#[tokio::test]
async fn a_review_batch_mails_every_taxonomy_reviewer_who_has_not_opted_out() {
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    cleanup_reviewers(&pool, &mut redis).await;

    sqlx::query(
        "INSERT INTO user_roles (id,name,permissions,position,created_at,updated_at) \
         VALUES ($1,'trends-reviewer',$2,5,now(),now())",
    )
    .bind(REVIEWER_ROLE)
    .bind(Privilege::ManageTaxonomies.bit())
    .execute(&pool)
    .await
    .unwrap();

    for (account_id, user_id, username, role_id, settings) in [
        (
            REVIEWER_ACCOUNT,
            REVIEWER_USER,
            "trends-reviewer",
            Some(REVIEWER_ROLE),
            "{}",
        ),
        (
            OPTED_OUT_ACCOUNT,
            OPTED_OUT_USER,
            "trends-optedout",
            Some(REVIEWER_ROLE),
            "{\"notification_emails.trends\":false}",
        ),
        (
            BYSTANDER_ACCOUNT,
            BYSTANDER_USER,
            "trends-bystander",
            None,
            "{}",
        ),
    ] {
        sqlx::query(
            "INSERT INTO accounts (id,username,created_at,updated_at) VALUES ($1,$2,now(),now())",
        )
        .bind(account_id)
        .bind(username)
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO users \
             (id,account_id,email,role_id,settings,confirmed_at,approved,created_at,updated_at) \
             VALUES ($1,$2,$3,$4,$5,now(),TRUE,now(),now())",
        )
        .bind(user_id)
        .bind(account_id)
        .bind(format!("{username}@example.com"))
        .bind(role_id)
        .bind(settings)
        .execute(&pool)
        .await
        .unwrap();
    }

    let empty = trends::ReviewBatch {
        links: Vec::new(),
        tags: Vec::new(),
        statuses: Vec::new(),
    };
    assert_eq!(
        trends::notify_reviewers(&pool, &mut redis, &empty)
            .await
            .unwrap(),
        0
    );
    assert!(
        mastodon::app::jobs::pending(&mut redis, mail_delivery_job::NATIVE_QUEUE)
            .await
            .unwrap()
            .is_empty()
    );

    sqlx::query(
        "INSERT INTO tags (id,name,created_at,updated_at) VALUES ($1,'reviewtag',now(),now())",
    )
    .bind(REVIEW_TAG)
    .execute(&pool)
    .await
    .unwrap();
    let batch = trends::ReviewBatch {
        links: Vec::new(),
        tags: vec![TagRow::find(&pool, REVIEW_TAG).await.unwrap()],
        statuses: Vec::new(),
    };
    assert_eq!(
        trends::notify_reviewers(&pool, &mut redis, &batch)
            .await
            .unwrap(),
        1
    );

    let queued = mastodon::app::jobs::pending(&mut redis, mail_delivery_job::NATIVE_QUEUE)
        .await
        .unwrap();
    assert_eq!(queued.len(), 1);
    assert_eq!(queued[0].1.kind, mail_delivery_job::ACTIVE_JOB_KIND);
    assert_eq!(
        mail_delivery_job::decode_active_job_mail(&pool, &queued[0].1.kind, &queued[0].1.payload)
            .await
            .unwrap(),
        mail_delivery_job::Payload::Admin {
            recipient_account_id: REVIEWER_ACCOUNT,
            action: admin_mail_delivery::Action::NewTrends {
                link_ids: Vec::new(),
                tag_ids: vec![REVIEW_TAG],
                status_ids: Vec::new(),
            },
            locale: "en".to_owned(),
        }
    );

    cleanup_reviewers(&pool, &mut redis).await;
}
