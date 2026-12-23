use std::time::Duration;

use chrono::Utc;
use mailparse::MailHeaderMap;
use mastodon::app::jobs;
use mastodon::app::lib::inline_renderer::Renderer;
use mastodon::app::mailers::delivery::DeliveryConfig;
use mastodon::app::workers::{admin_mail_delivery, mail_delivery_job, scheduler};
use mastodon::config::{Env, RailsEnv};
use mastodon::error::AppError;
use mastodon::models::appeal::Appeal;
use mastodon::models::user_role::Privilege;
use redis::aio::ConnectionManager;
use sqlx::PgPool;

const ACCT: i64 = 9_620_201;
const MOD_ACCT: i64 = 9_620_202;
const STAFF_ACCT: i64 = 9_620_203;
const STAFF_USER: i64 = 9_620_204;
const STAFF_ROLE: i64 = 9_620_205;

async fn connect_redis() -> Option<ConnectionManager> {
    let url =
        std::env::var("TEST_REDIS_URL").unwrap_or_else(|_| "redis://127.0.0.1:6379/5".to_owned());
    ConnectionManager::new(redis::Client::open(url).ok()?)
        .await
        .ok()
}

async fn seed_account(pool: &PgPool, id: i64, slug: &str) {
    sqlx::query(
        "INSERT INTO accounts (id, username, created_at, updated_at) VALUES ($1, $2, now(), now())",
    )
    .bind(id)
    .bind(format!("appeal-persistence-{slug}"))
    .execute(pool)
    .await
    .unwrap();
}

async fn seed_strike(pool: &PgPool, age_seconds: i64) -> i64 {
    sqlx::query_scalar::<_, i64>(
        "INSERT INTO account_warnings (account_id, target_account_id, action, text, created_at, updated_at) \
         VALUES ($1, $1, 0, '', now() - ($2 || ' seconds')::interval, now()) RETURNING id",
    )
    .bind(ACCT)
    .bind(age_seconds.to_string())
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn cleanup(pool: &PgPool) {
    let _ = sqlx::query("DELETE FROM appeals WHERE account_id = $1")
        .bind(ACCT)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM account_warnings WHERE account_id = $1")
        .bind(ACCT)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id = ANY($1)")
        .bind(vec![ACCT, MOD_ACCT])
        .execute(pool)
        .await;
}

async fn cleanup_mail(pool: &PgPool, redis: &mut ConnectionManager) {
    let defaults = mastodon::vendor::psych::Value::Hash(Vec::new());
    let prefix = mastodon::models::setting::cache_prefix_by_startup(&defaults);
    let _settings = mastodon::app::services::activitypub_context::Settings {
        defaults: defaults.clone(),
        prefix: prefix.clone(),
    };
    let _ = sqlx::query("DELETE FROM settings WHERE var='registrations_mode'")
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id=$1")
        .bind(STAFF_USER)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM user_roles WHERE id=$1")
        .bind(STAFF_ROLE)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id=$1")
        .bind(STAFF_ACCT)
        .execute(pool)
        .await;
    let _: i64 = redis::cmd("DEL")
        .arg(jobs::queue_key(mail_delivery_job::NATIVE_QUEUE))
        .arg(jobs::SCHEDULE_KEY)
        .arg(jobs::DEAD_KEY)
        .arg(mastodon::models::setting::cache_key(
            &prefix,
            "registrations_mode",
        ))
        .query_async(redis)
        .await
        .unwrap_or_default();
}

#[tokio::test]
async fn create_validates_and_persists() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    cleanup(&pool).await;
    seed_account(&pool, ACCT, "acct").await;
    seed_account(&pool, MOD_ACCT, "mod").await;

    let strike = seed_strike(&pool, 60).await;
    let mut appeal = Appeal::create(&pool, ACCT, strike, "please reconsider")
        .await
        .unwrap();
    assert!(appeal.is_pending());
    assert_eq!(appeal.to_log_route_param(), strike);
    assert_eq!(
        appeal.to_log_human_identifier(&pool).await.unwrap(),
        "appeal-persistence-acct"
    );

    let err = Appeal::create(&pool, ACCT, seed_strike(&pool, 60).await, "   ")
        .await
        .unwrap_err();
    assert!(matches!(&err, AppError::Validation(m) if m.contains("Text can't be blank")));

    let err = Appeal::create(&pool, ACCT, seed_strike(&pool, 60).await, &"x".repeat(2001))
        .await
        .unwrap_err();
    assert!(matches!(&err, AppError::Validation(m) if m.contains("too long")));

    let err = Appeal::create(&pool, ACCT, strike, "again")
        .await
        .unwrap_err();
    assert!(matches!(&err, AppError::Validation(m) if m.contains("has already been taken")));

    let old = seed_strike(&pool, 21 * 24 * 60 * 60).await;
    let err = Appeal::create(&pool, ACCT, old, "too slow")
        .await
        .unwrap_err();
    assert!(matches!(&err, AppError::Validation(m) if m.contains("too late")));

    appeal.approve(&pool, MOD_ACCT).await.unwrap();
    assert!(appeal.is_approved());
    assert!(!appeal.is_pending());
    assert_eq!(appeal.approved_by_account_id, Some(MOD_ACCT));
    assert_eq!(Appeal::approved(&pool).await.unwrap().len(), 1);

    let s2 = seed_strike(&pool, 60).await;
    let mut a2 = Appeal::create(&pool, ACCT, s2, "second").await.unwrap();
    a2.reject(&pool, MOD_ACCT).await.unwrap();
    assert!(a2.is_rejected());
    assert_eq!(Appeal::rejected(&pool).await.unwrap().len(), 1);
    assert!(Appeal::pending(&pool).await.unwrap().is_empty());

    assert_eq!(
        Appeal::find(&pool, appeal.id).await.unwrap().unwrap().id,
        appeal.id
    );

    cleanup(&pool).await;
}

#[tokio::test]
async fn appeal_service_schedules_and_delivers_the_native_admin_mail() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    let Some(mut redis) = connect_redis().await else {
        return;
    };
    cleanup(&pool).await;
    cleanup_mail(&pool, &mut redis).await;
    seed_account(&pool, ACCT, "native-target").await;
    seed_account(&pool, MOD_ACCT, "native-moderator").await;
    seed_account(&pool, STAFF_ACCT, "native-staff").await;
    sqlx::query(
        "INSERT INTO user_roles \
         (id,name,permissions,position,created_at,updated_at) \
         VALUES ($1,'appeal-mail-staff',$2,1,now(),now())",
    )
    .bind(STAFF_ROLE)
    .bind(Privilege::ManageAppeals.bit() | Privilege::ManageSettings.bit())
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO users \
         (id,account_id,email,role_id,confirmed_at,approved,created_at,updated_at) \
         VALUES ($1,$2,'appeal-staff@example.com',$3,now(),TRUE,now(),now())",
    )
    .bind(STAFF_USER)
    .bind(STAFF_ACCT)
    .bind(STAFF_ROLE)
    .execute(&pool)
    .await
    .unwrap();
    let strike_id: i64 = sqlx::query_scalar(
        "INSERT INTO account_warnings \
         (account_id,target_account_id,action,text,created_at,updated_at) \
         VALUES ($1,$2,4000,'',now(),now()) RETURNING id",
    )
    .bind(MOD_ACCT)
    .bind(ACCT)
    .fetch_one(&pool)
    .await
    .unwrap();
    let strike = mastodon::models::account_warning::AccountWarning::find(&pool, strike_id)
        .await
        .unwrap()
        .unwrap();
    let appeal = mastodon::app::services::appeal_service::call(
        &pool,
        &mut redis,
        &strike,
        "Please reconsider the native decision.",
    )
    .await
    .unwrap();
    let queued = jobs::pending(&mut redis, mail_delivery_job::NATIVE_QUEUE)
        .await
        .unwrap();
    assert_eq!(queued.len(), 1);
    let job = queued[0].1.clone();
    assert_eq!(job.kind, mail_delivery_job::ACTIVE_JOB_KIND);
    let payload = mail_delivery_job::decode_active_job_mail(&pool, &job.kind, &job.payload)
        .await
        .unwrap();
    assert_eq!(
        payload,
        mail_delivery_job::Payload::Admin {
            recipient_account_id: STAFF_ACCT,
            action: admin_mail_delivery::Action::NewAppeal {
                appeal_id: appeal.id,
            },
            locale: "en".to_owned(),
        }
    );
    let smtp = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let smtp_port = smtp.local_addr().unwrap().port();
    let smtp_task = tokio::spawn(crate::support::smtp::receive(smtp));
    let mut env = Env::new();
    env.insert("LOCAL_DOMAIN".to_owned(), "social.example".to_owned());
    env.insert("WEB_DOMAIN".to_owned(), "web.example".to_owned());
    env.insert("LOCAL_HTTPS".to_owned(), "true".to_owned());
    env.insert("RAILS_ENV".to_owned(), "test".to_owned());
    env.insert(
        "SMTP_FROM_ADDRESS".to_owned(),
        "notifications@social.example".to_owned(),
    );
    env.insert("SMTP_SERVER".to_owned(), "127.0.0.1".to_owned());
    env.insert("SMTP_PORT".to_owned(), smtp_port.to_string());
    env.insert("SMTP_ENABLE_STARTTLS".to_owned(), "never".to_owned());
    let renderer = Renderer::resolve(&env, RailsEnv::Test);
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
    let mut context = mail_delivery_job::Context {
        pool: &pool,
        redis: &mut redis,
        renderer: &renderer,
        delivery: &delivery,
        secret_key_base: "native-admin-mail-secret",
        local_domain: "social.example",
        rails_root,
        logo_url: &crate::support::vite::url("images/mailer-new/common/logo-header.png"),
        vite: &crate::support::vite::runtime(),
        settings: &settings,
        omniauth_only: false,
        sso_account_sign_up: None,
    };
    let now = Utc::now();
    let prepared = mail_delivery_job::prepare(&mut context, &payload, now)
        .await
        .unwrap();
    let parsed = mailparse::parse_mail(prepared.formatted()).unwrap();
    assert!(parsed.subparts.is_empty());
    assert_eq!(
        parsed.headers.get_first_value("To").as_deref(),
        Some("appeal-staff@example.com")
    );
    let text = parsed.get_body().unwrap();
    assert!(text.contains("Please reconsider the native decision."));
    assert!(text.contains(&format!("https://web.example/disputes/strikes/{strike_id}")));
    assert!(text.contains("appeal-persistence-native-target"));
    assert!(text.contains("appeal-persistence-native-moderator"));
    mail_delivery_job::perform(&mut context, &payload, now)
        .await
        .unwrap();
    let delivered = tokio::time::timeout(Duration::from_secs(2), smtp_task)
        .await
        .unwrap()
        .unwrap();
    let delivered = mailparse::parse_mail(&delivered).unwrap();
    assert_eq!(
        delivered.headers.get_first_value("To").as_deref(),
        Some("appeal-staff@example.com")
    );
    let _: i64 = redis::cmd("DEL")
        .arg(jobs::queue_key(mail_delivery_job::NATIVE_QUEUE))
        .query_async(&mut redis)
        .await
        .unwrap();
    mastodon::models::setting::write(
        &pool,
        &mut redis,
        &prefix,
        "registrations_mode",
        &mastodon::vendor::psych::Value::Str("open".to_owned()),
    )
    .await
    .unwrap();
    let scheduled = scheduler::auto_close_registrations_scheduler::perform(
        &mut scheduler::auto_close_registrations_scheduler::Context {
            pool: &pool,
            redis: &mut redis,
            env: &env,
            settings: &settings,
            now,
        },
    )
    .await
    .unwrap();
    assert_eq!(scheduled, 1);
    assert_eq!(
        mastodon::models::setting::read(
            &pool,
            &mut redis,
            &prefix,
            &defaults,
            "registrations_mode",
        )
        .await
        .unwrap(),
        mastodon::vendor::psych::Value::Str("approved".to_owned())
    );
    let queued = jobs::pending(&mut redis, mail_delivery_job::NATIVE_QUEUE)
        .await
        .unwrap();
    assert_eq!(queued.len(), 1);
    let job = queued[0].1.clone();
    let payload = mail_delivery_job::decode_active_job_mail(&pool, &job.kind, &job.payload)
        .await
        .unwrap();
    assert_eq!(
        payload,
        mail_delivery_job::Payload::Admin {
            recipient_account_id: STAFF_ACCT,
            action: admin_mail_delivery::Action::AutoCloseRegistrations,
            locale: "en".to_owned(),
        }
    );
    let mut context = mail_delivery_job::Context {
        pool: &pool,
        redis: &mut redis,
        renderer: &renderer,
        delivery: &delivery,
        secret_key_base: "native-admin-mail-secret",
        local_domain: "social.example",
        rails_root,
        logo_url: &crate::support::vite::url("images/mailer-new/common/logo-header.png"),
        vite: &crate::support::vite::runtime(),
        settings: &settings,
        omniauth_only: false,
        sso_account_sign_up: None,
    };
    let prepared = mail_delivery_job::prepare(&mut context, &payload, now)
        .await
        .unwrap();
    let parsed = mailparse::parse_mail(prepared.formatted()).unwrap();
    assert!(parsed
        .get_body()
        .unwrap()
        .contains("https://web.example/admin/settings/registrations"));
    cleanup(&pool).await;
    cleanup_mail(&pool, &mut redis).await;
}
