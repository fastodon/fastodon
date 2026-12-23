use std::time::Duration;

use chrono::Utc;
use mailparse::MailHeaderMap;
use mastodon::app::jobs;
use mastodon::app::lib::inline_renderer::Renderer;
use mastodon::app::mailers::delivery::DeliveryConfig;
use mastodon::app::services::notify_service::{call, NotificationSubject};
use mastodon::app::workers::mail_delivery_job;
use mastodon::config::{Env, RailsEnv};
use redis::aio::ConnectionManager;
use sqlx::PgPool;

const RECIPIENT: i64 = 9_698_200_001;
const SENDER: i64 = 9_698_200_002;
const USER: i64 = 9_698_200_003;
const FOLLOW: i64 = 9_698_200_004;

async fn connect() -> Option<(PgPool, ConnectionManager)> {
    crate::support::db::pg_and_redis("redis://127.0.0.1:6379/5").await
}

async fn cleanup(pool: &PgPool, redis: &mut ConnectionManager) {
    let _ = sqlx::query(
        "DELETE FROM notifications WHERE account_id=$1 AND activity_type='Follow' AND activity_id=$2",
    )
    .bind(RECIPIENT)
    .bind(FOLLOW)
    .execute(pool)
    .await;
    let _ = sqlx::query("DELETE FROM follows WHERE id=$1")
        .bind(FOLLOW)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id=$1")
        .bind(USER)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id=ANY($1)")
        .bind(vec![RECIPIENT, SENDER])
        .execute(pool)
        .await;
    let _: i64 = redis::cmd("DEL")
        .arg(jobs::queue_key(mail_delivery_job::NATIVE_QUEUE))
        .arg(jobs::SCHEDULE_KEY)
        .arg(jobs::DEAD_KEY)
        .query_async(redis)
        .await
        .unwrap_or_default();
}

fn environment() -> Env {
    let mut env = Env::new();
    env.insert("LOCAL_DOMAIN".to_owned(), "social.example".to_owned());
    env.insert("WEB_DOMAIN".to_owned(), "web.example".to_owned());
    env.insert("LOCAL_HTTPS".to_owned(), "true".to_owned());
    env.insert("RAILS_ENV".to_owned(), "test".to_owned());
    env.insert(
        "SMTP_FROM_ADDRESS".to_owned(),
        "notifications@social.example".to_owned(),
    );
    env
}

#[tokio::test]
async fn a_follow_notification_schedules_the_real_mail_delivery_job() {
    let Some((pool, mut redis)) = connect().await else {
        eprintln!("skipping: PostgreSQL or Redis unavailable");
        return;
    };
    cleanup(&pool, &mut redis).await;
    sqlx::query(
        "INSERT INTO accounts (id,username,created_at,updated_at) VALUES \
         ($1,'notify-call-recipient',now()-interval '1 year',now()),\
         ($2,'notify-call-sender',now()-interval '1 year',now())",
    )
    .bind(RECIPIENT)
    .bind(SENDER)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO users (id,account_id,email,confirmed_at,approved,created_at,updated_at) \
         VALUES ($1,$2,'notify-call@example.com',now(),TRUE,now(),now())",
    )
    .bind(USER)
    .bind(RECIPIENT)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO follows (id,account_id,target_account_id,created_at,updated_at) \
         VALUES ($1,$2,$3,now()-interval '10 days',now())",
    )
    .bind(FOLLOW)
    .bind(SENDER)
    .bind(RECIPIENT)
    .execute(&pool)
    .await
    .unwrap();

    let env = environment();
    let renderer = Renderer::resolve(&env, RailsEnv::Test);
    let before = Utc::now();
    let legacy_before: Vec<String> = redis::cmd("ZRANGE")
        .arg("schedule")
        .arg(0)
        .arg(-1)
        .query_async(&mut redis)
        .await
        .unwrap();
    let deliveries = call(
        &pool,
        &mut redis,
        &renderer,
        &NotificationSubject {
            notification_type: "follow",
            recipient_id: RECIPIENT,
            sender_id: SENDER,
            target_status: None,
            silenced_option: false,
            blocked_mention: false,
        },
        FOLLOW,
        "Follow",
        before,
    )
    .await
    .unwrap();
    assert!(deliveries.send_email);
    let notification_id = deliveries.notification_id.unwrap();

    let scheduled: Vec<(String, f64)> = redis::cmd("ZRANGE")
        .arg(jobs::SCHEDULE_KEY)
        .arg(0)
        .arg(-1)
        .arg("WITHSCORES")
        .query_async(&mut redis)
        .await
        .unwrap();
    let (encoded, score) = scheduled
        .into_iter()
        .find(|(encoded, _)| {
            serde_json::from_str::<serde_json::Value>(encoded).is_ok_and(|job| {
                job["args"][0]["arguments"][3]["params"]["notification"]["_aj_globalid"]
                    == format!("gid://mastodon/Notification/{notification_id}")
            })
        })
        .expect("the notification's mail job is scheduled");
    let job: serde_json::Value = serde_json::from_str(&encoded).unwrap();
    assert_eq!(job["class"], mail_delivery_job::ACTIVE_JOB_KIND);
    assert_eq!(job["wrapped"], "ActionMailer::MailDeliveryJob");
    assert_eq!(job["retry"], true);
    let payload = mail_delivery_job::decode_active_job_mail(
        &pool,
        mail_delivery_job::ACTIVE_JOB_KIND,
        &job["args"],
    )
    .await
    .unwrap();
    assert_eq!(
        payload,
        mail_delivery_job::Payload::Notification {
            recipient_account_id: RECIPIENT,
            notification_id,
            action: mail_delivery_job::NotificationAction::Follow,
            locale: "en".to_owned(),
        }
    );
    assert!((score - (before.timestamp_millis() + 120_000) as f64 / 1000.0).abs() < 5.0);
    let legacy: Vec<String> = redis::cmd("ZRANGE")
        .arg("schedule")
        .arg(0)
        .arg(-1)
        .query_async(&mut redis)
        .await
        .unwrap();
    assert_eq!(legacy.len(), legacy_before.len() + 1);
    assert!(legacy.contains(&encoded));

    let smtp = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let smtp_port = smtp.local_addr().unwrap().port();
    let smtp_task = tokio::spawn(crate::support::smtp::receive(smtp));
    let mut delivery_env = env.clone();
    delivery_env.insert("SMTP_SERVER".to_owned(), "127.0.0.1".to_owned());
    delivery_env.insert("SMTP_PORT".to_owned(), smtp_port.to_string());
    delivery_env.insert("SMTP_ENABLE_STARTTLS".to_owned(), "never".to_owned());
    delivery_env.insert("RAILS_ENV".to_owned(), "production".to_owned());
    let delivery = DeliveryConfig::from_env(&delivery_env, "social.example");
    let defaults = mastodon::vendor::psych::Value::Hash(Vec::new());
    let prefix = mastodon::models::setting::cache_prefix_by_startup(&defaults);
    let settings = mastodon::app::services::activitypub_context::Settings {
        defaults: defaults.clone(),
        prefix: prefix.clone(),
    };
    let rails_root = std::path::Path::new(env!("MASTODON_WORKSPACE_ROOT"));
    let mut context = mail_delivery_job::Context {
        pool: &pool,
        redis: &mut redis,
        renderer: &renderer,
        delivery: &delivery,
        secret_key_base: "native-notification-mail-secret",
        local_domain: "social.example",
        rails_root,
        logo_url: &crate::support::vite::url("images/mailer-new/common/logo-header.png"),
        vite: &crate::support::vite::runtime(),
        settings: &settings,
        omniauth_only: false,
        sso_account_sign_up: None,
    };
    let prepared = mail_delivery_job::prepare(&mut context, &payload, before)
        .await
        .unwrap();
    let parsed = mailparse::parse_mail(prepared.formatted()).unwrap();
    assert_eq!(parsed.subparts.len(), 2);
    assert_eq!(
        parsed.headers.get_first_value("To").as_deref(),
        Some("\"notify-call-recipient\" <notify-call@example.com>")
    );
    assert_eq!(
        parsed.headers.get_first_value("List-ID").as_deref(),
        Some("<follow.notify-call-recipient.social.example>")
    );
    assert_eq!(
        parsed
            .headers
            .get_first_value("List-Unsubscribe-Post")
            .as_deref(),
        Some("List-Unsubscribe=One-Click")
    );
    let text = parsed.subparts[0].get_body().unwrap();
    let html = parsed.subparts[1].get_body().unwrap();
    assert!(text.contains("https://web.example/web/@notify-call-sender"));
    assert!(text.contains("type=follow"));
    assert!(html.contains("notify-call-sender@social.example"));
    assert!(html.contains(&crate::support::vite::path(
        "images/mailer-new/heading/user.png"
    )));
    crate::support::vite::assert_links_resolve(&html);
    assert!(html.contains("https://web.example/settings/preferences/notifications"));
    mail_delivery_job::perform(&mut context, &payload, before)
        .await
        .unwrap();
    let delivered = tokio::time::timeout(Duration::from_secs(2), smtp_task)
        .await
        .unwrap()
        .unwrap();
    let delivered = mailparse::parse_mail(&delivered).unwrap();
    assert_eq!(
        delivered.headers.get_first_value("To").as_deref(),
        Some("\"notify-call-recipient\" <notify-call@example.com>")
    );
    cleanup(&pool, &mut redis).await;
}
