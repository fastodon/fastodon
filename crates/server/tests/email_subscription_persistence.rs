use std::time::Duration;

use chrono::{TimeZone, Utc};
use mailparse::MailHeaderMap;
use mastodon::app::mailers::delivery::DeliveryConfig;
use mastodon::models::email_subscription::EmailSubscription;
use mastodon::{
    app::jobs,
    app::models::user_role::Privilege,
    app::workers::{self, email_distribution_worker, mail_delivery_job},
};
use sqlx::PgPool;

const ACCOUNT_ID: i64 = 9_673_025_001;
const USER_ID: i64 = 9_673_025_002;
const ROLE_ID: i64 = 9_673_025_003;
const STATUS_ID: i64 = 9_673_025_004;
const REPLY_ID: i64 = 9_673_025_005;
const REBLOG_ID: i64 = 9_673_025_006;
const PRIVATE_ID: i64 = 9_673_025_007;

async fn connect() -> Option<(PgPool, redis::aio::ConnectionManager)> {
    crate::support::db::pg_and_redis("redis://127.0.0.1:6379/5").await
}

async fn cleanup(pool: &PgPool, redis: &mut redis::aio::ConnectionManager) {
    let _ = sqlx::query("DELETE FROM statuses WHERE account_id=$1")
        .bind(ACCOUNT_ID)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM email_subscriptions WHERE account_id=$1")
        .bind(ACCOUNT_ID)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE account_id=$1")
        .bind(ACCOUNT_ID)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id=$1")
        .bind(ACCOUNT_ID)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM user_roles WHERE id=$1")
        .bind(ROLE_ID)
        .execute(pool)
        .await;
    let _: i64 = redis::cmd("DEL")
        .arg(jobs::queue_key(mail_delivery_job::NATIVE_QUEUE))
        .arg(jobs::SCHEDULE_KEY)
        .arg(jobs::DEAD_KEY)
        .arg(format!("email_subscriptions:{ACCOUNT_ID}:next_batch"))
        .query_async(redis)
        .await
        .unwrap_or_default();
}

#[tokio::test]
async fn email_subscription_validation_confirmation_association_and_mail_are_wired() {
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    cleanup(&pool, &mut redis).await;
    sqlx::query("INSERT INTO accounts (id,username,created_at,updated_at) VALUES ($1,'email-subscription-account',now(),now())")
        .bind(ACCOUNT_ID)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        EmailSubscription::create(&pool, &mut redis, ACCOUNT_ID, " ", "en", true, "")
            .await
            .unwrap_err()
            .to_string(),
        "Validation failed: Email can't be blank"
    );
    assert_eq!(
        EmailSubscription::create(
            &pool,
            &mut redis,
            ACCOUNT_ID,
            "not an address",
            "en",
            true,
            "",
        )
        .await
        .unwrap_err()
        .to_string(),
        "Validation failed: Email is invalid"
    );
    let subscription = EmailSubscription::create(
        &pool,
        &mut redis,
        ACCOUNT_ID,
        "  Reader@Example.COM  ",
        "fr",
        true,
        "",
    )
    .await
    .unwrap();
    assert_eq!(subscription.email, "reader@example.com");
    assert!(!subscription.is_confirmed());
    assert_eq!(
        subscription.confirmation_token.as_deref().unwrap().len(),
        20
    );
    assert_eq!(subscription.account(&pool).await.unwrap().id, ACCOUNT_ID);
    assert!(EmailSubscription::unconfirmed(&pool)
        .await
        .unwrap()
        .iter()
        .any(|row| row.id == subscription.id));
    assert_eq!(
        EmailSubscription::find_by_confirmation_token(
            &pool,
            subscription.confirmation_token.as_deref().unwrap(),
        )
        .await
        .unwrap()
        .id,
        subscription.id
    );
    let pending = jobs::pending(&mut redis, mail_delivery_job::NATIVE_QUEUE)
        .await
        .unwrap();
    assert_eq!(pending.len(), 1);
    let queued = pending[0].1.clone();
    assert_eq!(queued.kind, mail_delivery_job::ACTIVE_JOB_KIND);
    assert_eq!(
        mail_delivery_job::decode_active_job_mail(&pool, &queued.kind, &queued.payload)
            .await
            .unwrap(),
        mail_delivery_job::Payload::EmailSubscriptionConfirmation {
            subscription_id: subscription.id,
            locale: "fr".to_owned(),
        }
    );
    let mut env = mastodon::config::Env::new();
    env.insert("LOCAL_DOMAIN".to_owned(), "social.example".to_owned());
    env.insert("WEB_DOMAIN".to_owned(), "web.example".to_owned());
    env.insert("LOCAL_HTTPS".to_owned(), "true".to_owned());
    env.insert("RAILS_ENV".to_owned(), "test".to_owned());
    env.insert(
        "SMTP_FROM_ADDRESS".to_owned(),
        "notifications@social.example".to_owned(),
    );
    let smtp = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let smtp_port = smtp.local_addr().unwrap().port();
    let smtp_task = tokio::spawn(crate::support::smtp::receive(smtp));
    env.insert("SMTP_SERVER".to_owned(), "127.0.0.1".to_owned());
    env.insert("SMTP_PORT".to_owned(), smtp_port.to_string());
    env.insert("SMTP_ENABLE_STARTTLS".to_owned(), "never".to_owned());
    let renderer = mastodon::app::lib::inline_renderer::Renderer::resolve(
        &env,
        mastodon::config::RailsEnv::Test,
    );
    let mut delivery_env = env.clone();
    delivery_env.insert("RAILS_ENV".to_owned(), "production".to_owned());
    let delivery = DeliveryConfig::from_env(&delivery_env, "social.example");
    let defaults = mastodon::vendor::psych::Value::Hash(Vec::new());
    let prefix = mastodon::models::setting::cache_prefix_by_startup(&defaults);
    let settings = mastodon::app::services::activitypub_context::Settings {
        defaults: defaults.clone(),
        prefix: prefix.clone(),
    };
    let rails_root = std::path::Path::new(env!("MASTODON_WORKSPACE_ROOT"));
    let payload = mail_delivery_job::Payload::EmailSubscriptionConfirmation {
        subscription_id: subscription.id,
        locale: "fr".to_owned(),
    };
    let prepared = mail_delivery_job::prepare(
        &mut mail_delivery_job::Context {
            pool: &pool,
            redis: &mut redis,
            renderer: &renderer,
            delivery: &delivery,
            secret_key_base: "native-mail-secret",
            local_domain: "social.example",
            rails_root,
            logo_url: &crate::support::vite::url("images/mailer-new/common/logo-header.png"),
            vite: &crate::support::vite::runtime(),
            settings: &settings,
            omniauth_only: false,
            sso_account_sign_up: None,
        },
        &payload,
        Utc.with_ymd_and_hms(2026, 8, 2, 3, 4, 5).unwrap(),
    )
    .await
    .unwrap();
    let expected_subject = {
        let parsed = mailparse::parse_mail(prepared.formatted()).unwrap();
        assert_eq!(
            parsed.headers.get_first_value("To").as_deref(),
            Some("reader@example.com")
        );
        assert_eq!(parsed.subparts.len(), 2);
        let text = parsed.subparts[0].get_body().unwrap();
        let html = parsed.subparts[1].get_body().unwrap();
        crate::support::vite::assert_links_resolve(&html);
        let confirmation_token = subscription.confirmation_token.as_deref().unwrap();
        assert!(text.contains(&format!(
            "https://web.example/?confirmation_token={confirmation_token}"
        )));
        assert!(html.contains(&format!(
            "https://web.example/email_subscriptions/confirmation?confirmation_token={confirmation_token}"
        )));
        assert!(text.contains("https://web.example/unsubscribe?token="));
        assert!(html.contains("https://web.example/unsubscribe?token="));
        parsed.headers.get_first_value("Subject").unwrap()
    };
    mastodon::app::mailers::delivery::deliver(&delivery, prepared, false)
        .await
        .unwrap();
    let delivered = tokio::time::timeout(Duration::from_secs(2), smtp_task)
        .await
        .unwrap()
        .unwrap();
    let delivered = mailparse::parse_mail(&delivered).unwrap();
    assert_eq!(
        delivered.headers.get_first_value("To").as_deref(),
        Some("reader@example.com")
    );
    assert_eq!(
        delivered.headers.get_first_value("Subject").as_deref(),
        Some(expected_subject.as_str())
    );
    assert!(EmailSubscription::create(
        &pool,
        &mut redis,
        ACCOUNT_ID,
        "reader@example.com",
        "en",
        true,
        "",
    )
    .await
    .unwrap_err()
    .to_string()
    .contains("already been taken"));
    let confirmed = subscription.confirm(&pool).await.unwrap();
    assert!(confirmed.is_confirmed());
    assert!(EmailSubscription::confirmed(&pool)
        .await
        .unwrap()
        .iter()
        .any(|row| row.id == confirmed.id));

    sqlx::query(
        "INSERT INTO user_roles (id,name,permissions,created_at,updated_at) VALUES ($1,'email-subscriptions-role',$2,now(),now())",
    )
    .bind(ROLE_ID)
    .bind(Privilege::ManageEmailSubscriptions.bit())
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO users (id,account_id,email,role_id,settings,created_at,updated_at) VALUES ($1,$2,'owner@example.com',$3,'{\"email_subscriptions\":true}',now(),now())",
    )
    .bind(USER_ID)
    .bind(ACCOUNT_ID)
    .bind(ROLE_ID)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO statuses (id,account_id,text,local,visibility,created_at,updated_at) VALUES ($1,$5,'Native public update',TRUE,0,$6,$6),($2,$5,'Reply excluded',TRUE,0,$6,$6),($3,$5,'Reblog excluded',TRUE,0,$6,$6),($4,$5,'Private excluded',TRUE,3,$6,$6)",
    )
    .bind(STATUS_ID)
    .bind(REPLY_ID)
    .bind(REBLOG_ID)
    .bind(PRIVATE_ID)
    .bind(ACCOUNT_ID)
    .bind(Utc.with_ymd_and_hms(2026, 8, 2, 22, 12, 0).unwrap())
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("UPDATE statuses SET reply=TRUE WHERE id=$1")
        .bind(REPLY_ID)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE statuses SET reblog_of_id=$2 WHERE id=$1")
        .bind(REBLOG_ID)
        .bind(STATUS_ID)
        .execute(&pool)
        .await
        .unwrap();
    let _: i64 = redis::cmd("DEL")
        .arg(jobs::queue_key(mail_delivery_job::NATIVE_QUEUE))
        .arg(jobs::SCHEDULE_KEY)
        .query_async(&mut redis)
        .await
        .unwrap();
    let _: i64 = redis::cmd("DEL")
        .arg(jobs::SCHEDULE_KEY)
        .query_async(&mut redis)
        .await
        .unwrap();
    jobs::delete_all_unique_locks(&mut redis).await.unwrap();
    for _ in 0..2 {
        workers::perform_in(
            &mut redis,
            workers::email_distribution(),
            5.0 * 60.0,
            vec![serde_json::json!(ACCOUNT_ID)],
        )
        .await
        .unwrap();
    }
    let scheduled: Vec<String> = redis::cmd("ZRANGE")
        .arg(jobs::SCHEDULE_KEY)
        .arg(0)
        .arg(-1)
        .query_async(&mut redis)
        .await
        .unwrap();
    assert_eq!(scheduled.len(), 1);
    let scheduled: serde_json::Value = serde_json::from_str(&scheduled[0]).unwrap();
    assert_eq!(scheduled["class"], "EmailDistributionWorker");
    assert_eq!(scheduled["queue"], "default");
    assert_eq!(scheduled["args"], serde_json::json!([ACCOUNT_ID]));
    assert_eq!(scheduled["lock"], "until_executed");
    assert_eq!(scheduled["lock_ttl"], 86_400);
    let _: i64 = redis::cmd("DEL")
        .arg(jobs::SCHEDULE_KEY)
        .query_async(&mut redis)
        .await
        .unwrap();
    let pending_key = format!("email_subscriptions:{ACCOUNT_ID}:next_batch");
    let _: i64 = redis::cmd("SADD")
        .arg(&pending_key)
        .arg(&[STATUS_ID, REPLY_ID, REBLOG_ID, PRIVATE_ID])
        .query_async(&mut redis)
        .await
        .unwrap();
    let defaults = mastodon::vendor::psych::Value::Hash(vec![(
        mastodon::vendor::psych::Value::Str("email_subscriptions".to_owned()),
        mastodon::vendor::psych::Value::Bool(true),
    )]);
    let prefix = mastodon::models::setting::cache_prefix_by_startup(&defaults);
    let settings = mastodon::app::services::activitypub_context::Settings {
        defaults: defaults.clone(),
        prefix: prefix.clone(),
    };
    email_distribution_worker::perform(
        &mut email_distribution_worker::Context {
            pool: &pool,
            redis: &mut redis,
            configured: true,
            settings: &settings,
        },
        ACCOUNT_ID,
    )
    .await
    .unwrap();
    assert_eq!(
        redis::cmd("EXISTS")
            .arg(&pending_key)
            .query_async::<i64>(&mut redis)
            .await
            .unwrap(),
        0
    );
    let pending = jobs::pending(&mut redis, mail_delivery_job::NATIVE_QUEUE)
        .await
        .unwrap();
    assert_eq!(pending.len(), 1);
    let queued = pending[0].1.clone();
    let notification_payload =
        mail_delivery_job::decode_active_job_mail(&pool, &queued.kind, &queued.payload)
            .await
            .unwrap();
    assert_eq!(
        notification_payload,
        mail_delivery_job::Payload::EmailSubscriptionNotification {
            subscription_id: confirmed.id,
            status_ids: vec![STATUS_ID],
            locale: "fr".to_owned(),
        }
    );
    let prepared = mail_delivery_job::prepare(
        &mut mail_delivery_job::Context {
            pool: &pool,
            redis: &mut redis,
            renderer: &renderer,
            delivery: &delivery,
            secret_key_base: "native-mail-secret",
            local_domain: "social.example",
            rails_root,
            logo_url: &crate::support::vite::url("images/mailer-new/common/logo-header.png"),
            vite: &crate::support::vite::runtime(),
            settings: &settings,
            omniauth_only: false,
            sso_account_sign_up: None,
        },
        &notification_payload,
        Utc.with_ymd_and_hms(2026, 8, 2, 23, 0, 0).unwrap(),
    )
    .await
    .unwrap();
    let parsed = mailparse::parse_mail(prepared.formatted()).unwrap();
    assert_eq!(parsed.subparts.len(), 2);
    assert_eq!(
        parsed
            .headers
            .get_first_value("List-Unsubscribe-Post")
            .as_deref(),
        Some("List-Unsubscribe=One-Click")
    );
    let text = parsed.subparts[0].get_body().unwrap();
    let html = parsed.subparts[1].get_body().unwrap();
    crate::support::vite::assert_links_resolve(&html);
    assert!(text.contains("Native public update"));
    assert!(text.contains(&format!(
        "https://web.example/web/@email-subscription-account/{STATUS_ID}"
    )));
    assert!(html.contains("Native public update"));
    assert!(!text.contains("Reply excluded"));
    assert!(!html.contains("Reblog excluded"));
    assert!(!html.contains("Private excluded"));
    let bulk_smtp = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let bulk_port = bulk_smtp.local_addr().unwrap().port();
    let bulk_task = tokio::spawn(crate::support::smtp::receive(bulk_smtp));
    let mut bulk_env = env.clone();
    bulk_env.insert("BULK_SMTP_SERVER".to_owned(), "127.0.0.1".to_owned());
    bulk_env.insert("BULK_SMTP_PORT".to_owned(), bulk_port.to_string());
    bulk_env.insert("BULK_SMTP_ENABLE_STARTTLS".to_owned(), "never".to_owned());
    bulk_env.insert("RAILS_ENV".to_owned(), "production".to_owned());
    let bulk_delivery = DeliveryConfig::from_env(&bulk_env, "social.example");
    mail_delivery_job::perform(
        &mut mail_delivery_job::Context {
            pool: &pool,
            redis: &mut redis,
            renderer: &renderer,
            delivery: &bulk_delivery,
            secret_key_base: "native-mail-secret",
            local_domain: "social.example",
            rails_root,
            logo_url: &crate::support::vite::url("images/mailer-new/common/logo-header.png"),
            vite: &crate::support::vite::runtime(),
            settings: &settings,
            omniauth_only: false,
            sso_account_sign_up: None,
        },
        &notification_payload,
        Utc.with_ymd_and_hms(2026, 8, 2, 23, 0, 0).unwrap(),
    )
    .await
    .unwrap();
    let delivered = tokio::time::timeout(Duration::from_secs(2), bulk_task)
        .await
        .unwrap()
        .unwrap();
    let delivered = mailparse::parse_mail(&delivered).unwrap();
    assert_eq!(
        delivered.headers.get_first_value("To").as_deref(),
        Some("reader@example.com")
    );
    confirmed.destroy(&pool).await.unwrap();
    assert!(EmailSubscription::find(&pool, confirmed.id).await.is_err());
    cleanup(&pool, &mut redis).await;
}
