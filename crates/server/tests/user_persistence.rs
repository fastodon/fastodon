use std::time::Duration;

use chrono::Utc;
use futures_util::StreamExt;
use mailparse::MailHeaderMap;
use mastodon::app::controllers::application_controller;
use mastodon::app::jobs;
use mastodon::app::lib::inline_renderer::Renderer;
use mastodon::app::mailers::delivery::DeliveryConfig;
use mastodon::app::serializers::ap_serializer::render_rest;
use mastodon::app::serializers::rest_serializer;
use mastodon::app::workers::{mail_delivery_job, user_mail_delivery};
use mastodon::config::{Env, RailsEnv};
use mastodon::models::session_activation;
use mastodon::models::user::{PersistedUser, SignUp, SignUpContext};
use mastodon::models::user_invite_request::UserInviteRequest;
use mastodon::models::user_ip::UserIp;
use mastodon::models::web::setting::Setting as WebSetting;
use mastodon::models::webauthn_credential::{NewWebauthnCredential, WebauthnCredential};
use mastodon::vendor::active_record_encryption;
use sqlx::PgPool;

const ACCOUNT: i64 = 9_698_100_001;
const USER: i64 = 9_698_100_002;
const APPLICATION: i64 = 9_698_100_003;
const EXISTING_TOKEN: i64 = 9_698_100_004;
const GRANT: i64 = 9_698_100_005;
const REVOCABLE_TOKEN: i64 = 9_698_100_006;
const PUSH: i64 = 9_698_100_007;
const APPLICATIONLESS_TOKEN: i64 = 9_698_100_008;
const ROLE: i64 = 9_698_100_009;

async fn connect() -> Option<(PgPool, redis::aio::ConnectionManager)> {
    crate::support::db::pg_and_redis("redis://127.0.0.1:6379/5").await
}

async fn cleanup(pool: &PgPool) {
    let _ = sqlx::query("DELETE FROM web_settings WHERE user_id=$1")
        .bind(USER)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM web_push_subscriptions WHERE id=$1")
        .bind(PUSH)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM session_activations WHERE user_id=$1")
        .bind(USER)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM oauth_access_grants WHERE resource_owner_id=$1")
        .bind(USER)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM oauth_access_tokens WHERE resource_owner_id=$1")
        .bind(USER)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM oauth_applications WHERE id=$1")
        .bind(APPLICATION)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM webauthn_credentials WHERE user_id=$1")
        .bind(USER)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id=$1")
        .bind(USER)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id=$1")
        .bind(ACCOUNT)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM user_roles WHERE id=$1")
        .bind(ROLE)
        .execute(pool)
        .await;
}

#[tokio::test]
async fn api_sign_up_validation_matches_rails() {
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    let error = mastodon::models::user::create_sign_up(
        &pool,
        &mut redis,
        &SignUp {
            email: Some("bad".to_owned()),
            password: Some("x".to_owned()),
            password_confirmation: Some("x".to_owned()),
            agreement: true,
            username: Some(String::new()),
            ..SignUp::default()
        },
        &SignUpContext {
            registrations_mode: "open",
            require_invite_text: false,
            email_allowlist: "",
            email_denylist: "",
            min_age: None,
            postpone_confirmation_emails: false,
            rails_env: RailsEnv::Test,
            pepper: None,
        },
        Utc::now(),
    )
    .await
    .unwrap_err();
    let mastodon::error::AppError::RecordInvalid(error) = error else {
        panic!("expected RecordInvalid")
    };
    let actual = error
        .with_aliases(vec![("account.username".to_owned(), "username".to_owned())])
        .as_json("en");
    let fixture: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/admin_api_endpoints.json")).unwrap();
    let expected = fixture["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["name"] == "v1_accounts_create_invalid")
        .and_then(|case| case["body"].as_str())
        .map(|body| serde_json::from_str::<serde_json::Value>(body).unwrap())
        .unwrap();
    assert_eq!(actual, expected);
}

#[tokio::test]
async fn user_associations_tokens_two_factor_and_revocation_are_wired() {
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    cleanup(&pool).await;

    sqlx::query(
        "INSERT INTO accounts (id,username,created_at,updated_at) \
         VALUES ($1,'user-persistence',now(),now())",
    )
    .bind(ACCOUNT)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO users \
         (id,account_id,email,encrypted_password,confirmed_at,current_sign_in_at,\
          last_sign_in_at,sign_in_count,otp_required_for_login,otp_secret,\
          otp_backup_codes,sign_up_ip,created_at,updated_at) \
         VALUES ($1,$2,'persist@example.com','hash',now(),now()-interval '9 days',\
                 now()-interval '10 days',3,TRUE,'secret',ARRAY['one','two'],\
                 '192.0.2.10',now(),now())",
    )
    .bind(USER)
    .bind(ACCOUNT)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO oauth_applications \
         (id,name,uid,secret,redirect_uri,scopes,owner_id,owner_type,superapp,confidential) \
         VALUES ($1,'owned','owned-uid','secret','https://callback.example',\
                 'read write',$2,'User',TRUE,TRUE)",
    )
    .bind(APPLICATION)
    .bind(USER)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO oauth_access_tokens \
         (id,application_id,resource_owner_id,token,scopes,revoked_at,last_used_at,created_at) \
         VALUES ($1,$2,$3,'existing-revoked','wrong',now(),now()-interval '2 days',now())",
    )
    .bind(EXISTING_TOKEN)
    .bind(APPLICATION)
    .bind(USER)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO oauth_access_tokens \
         (id,resource_owner_id,token,scopes,last_used_at,created_at) \
         VALUES ($1,$2,'applicationless','read',now()-interval '1 day',now())",
    )
    .bind(APPLICATIONLESS_TOKEN)
    .bind(USER)
    .execute(&pool)
    .await
    .unwrap();

    let mut user = PersistedUser::find(&pool, USER).await.unwrap();
    assert!(user.is_confirmed());
    assert!(!user.is_unconfirmed());
    assert!(PersistedUser::confirmed(&pool)
        .await
        .unwrap()
        .contains(&USER));
    sqlx::query("UPDATE users SET confirmed_at=NULL WHERE id=$1")
        .bind(USER)
        .execute(&pool)
        .await
        .unwrap();
    assert!(PersistedUser::unconfirmed(&pool)
        .await
        .unwrap()
        .contains(&USER));
    sqlx::query("UPDATE users SET confirmed_at=now() WHERE id=$1")
        .bind(USER)
        .execute(&pool)
        .await
        .unwrap();
    let mut preferences = user.settings(&pool, "de").await.unwrap();
    preferences
        .update(
            &pool,
            &mut redis,
            USER,
            &[
                (
                    "noindex".to_owned(),
                    mastodon::models::user_settings::Value::Bool(true),
                ),
                (
                    "default_language".to_owned(),
                    mastodon::models::user_settings::Value::Str("fr".to_owned()),
                ),
                (
                    "web.display_media".to_owned(),
                    mastodon::models::user_settings::Value::Str("show_all".to_owned()),
                ),
            ],
        )
        .await
        .unwrap();
    assert!(preferences.prefers_noindex());
    assert_eq!(
        preferences.preferred_posting_language().as_deref(),
        Some("fr")
    );
    assert!(preferences.show_all_media());
    assert!(!preferences.hide_all_media());
    assert_eq!(preferences.setting_default_privacy(), "public");
    assert_eq!(preferences.setting_default_quote_policy(), "public");
    assert!(preferences.setting_delete_modal());
    assert!(preferences.setting_aggregate_reblogs());
    let web_setting =
        WebSetting::save_for_user(&pool, USER, &serde_json::json!({"onboarded": "true"}))
            .await
            .unwrap();
    assert_eq!(
        user.web_setting(&pool).await.unwrap(),
        Some(web_setting.clone())
    );
    assert_eq!(web_setting.user(&pool).await.unwrap().id, USER);
    let web_setting =
        WebSetting::save_for_user(&pool, USER, &serde_json::json!({"onboarded": "false"}))
            .await
            .unwrap();
    assert_eq!(
        WebSetting::find(&pool, web_setting.id).await.unwrap().data,
        Some(serde_json::json!({"onboarded": "false"}))
    );
    assert_eq!(
        mastodon::app::helpers::application_helper::web_settings_data(&pool, USER)
            .await
            .unwrap(),
        serde_json::json!({"onboarded": "false"})
    );
    web_setting.destroy(&pool).await.unwrap();
    assert!(user.web_setting(&pool).await.unwrap().is_none());
    let blank_request = UserInviteRequest::create(&pool, USER, None)
        .await
        .unwrap_err();
    assert_eq!(
        blank_request.to_string(),
        "Validation failed: Text can't be blank"
    );
    let invite_text = "界".repeat(420);
    let invite_request = UserInviteRequest::create(&pool, USER, Some(&invite_text))
        .await
        .unwrap();
    assert_eq!(
        user.invite_request(&pool).await.unwrap().unwrap().id,
        invite_request.id
    );
    invite_request.destroy(&pool).await.unwrap();
    assert!(user.invite_request(&pool).await.unwrap().is_none());
    let _: i64 = redis::cmd("DEL")
        .arg(jobs::queue_key(mail_delivery_job::NATIVE_QUEUE))
        .query_async(&mut redis)
        .await
        .unwrap();
    let raw_reset = user
        .send_reset_password_instructions(&pool, &mut redis, "user-persistence-secret")
        .await
        .unwrap()
        .unwrap();
    let stored_reset: String =
        sqlx::query_scalar("SELECT reset_password_token FROM users WHERE id=$1")
            .bind(USER)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(
        stored_reset,
        mastodon::vendor::devise::token_digest(
            &mastodon::vendor::devise::token_key("user-persistence-secret", "reset_password_token"),
            &raw_reset
        )
    );
    let reset_job = jobs::pending(&mut redis, mail_delivery_job::NATIVE_QUEUE)
        .await
        .unwrap()
        .into_iter()
        .map(|(_, job)| job)
        .find(|job| job.payload.to_string().contains(&raw_reset))
        .expect("reset-password mail job");
    assert_eq!(reset_job.kind, mail_delivery_job::ACTIVE_JOB_KIND);
    let payload =
        mail_delivery_job::decode_active_job_mail(&pool, &reset_job.kind, &reset_job.payload)
            .await
            .unwrap();
    assert_eq!(
        payload,
        mail_delivery_job::Payload::User {
            user_id: USER,
            action: user_mail_delivery::Action::ResetPasswordInstructions {
                token: raw_reset.clone(),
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
        "RAILS_ROOT".to_owned(),
        std::path::Path::new(env!("MASTODON_WORKSPACE_ROOT"))
            .display()
            .to_string(),
    );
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
        secret_key_base: "native-user-mail-secret",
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
    assert_eq!(parsed.subparts.len(), 2);
    assert_eq!(
        parsed.headers.get_first_value("To").as_deref(),
        Some("persist@example.com")
    );
    let text = parsed.subparts[0].get_body().unwrap();
    assert!(text.contains(&format!(
        "https://web.example/auth/password/edit?reset_password_token={raw_reset}"
    )));
    let html = parsed.subparts[1].get_body().unwrap();
    assert!(html.contains(&crate::support::vite::path(
        "images/mailer-new/heading/password.png"
    )));
    crate::support::vite::assert_links_resolve(&html);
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
        Some("persist@example.com")
    );
    let _: i64 = redis::cmd("DEL")
        .arg(jobs::queue_key(mail_delivery_job::NATIVE_QUEUE))
        .query_async(&mut redis)
        .await
        .unwrap();

    assert_eq!(
        user.token_for_app(&pool, Some(APPLICATION)).await.unwrap(),
        Some(EXISTING_TOKEN),
        "find_or_create_by reuses even a revoked token with different scopes"
    );
    let mut applications_last_used = user.applications_last_used(&pool).await.unwrap();
    applications_last_used.sort_by_key(|(application_id, _)| *application_id);
    assert_eq!(applications_last_used.len(), 2);
    assert_eq!(applications_last_used[0].0, None);
    assert_eq!(applications_last_used[1].0, Some(APPLICATION));

    let first = user
        .activate_session(&pool, &mut redis, None, Some("127.0.0.1"), 1)
        .await
        .unwrap();
    assert_eq!(
        sqlx::query_scalar::<_, String>(
            "SELECT user_agent FROM session_activations WHERE session_id=$1"
        )
        .bind(&first)
        .fetch_one(&pool)
        .await
        .unwrap(),
        ""
    );
    let first_token: i64 =
        sqlx::query_scalar("SELECT access_token_id FROM session_activations WHERE session_id=$1")
            .bind(&first)
            .fetch_one(&pool)
            .await
            .unwrap();
    let redis_url =
        std::env::var("TEST_REDIS_URL").unwrap_or_else(|_| "redis://127.0.0.1:6379/5".to_owned());
    let client = redis::Client::open(redis_url).unwrap();
    let mut pubsub = client.get_async_pubsub().await.unwrap();
    pubsub
        .subscribe(format!("timeline:access_token:{first_token}"))
        .await
        .unwrap();
    let mut messages = pubsub.on_message();
    let second = user
        .activate_session(&pool, &mut redis, Some("second"), Some("127.0.0.2"), 1)
        .await
        .unwrap();
    let kill = tokio::time::timeout(Duration::from_secs(2), messages.next())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        kill.get_channel_name(),
        format!("timeline:access_token:{first_token}")
    );
    assert_eq!(kill.get_payload::<String>().unwrap(), r#"{"event":"kill"}"#);
    assert!(!session_activation::active(&pool, Some(&first))
        .await
        .unwrap());
    assert!(session_activation::active(&pool, Some(&second))
        .await
        .unwrap());
    sqlx::query(
        "UPDATE session_activations SET ip='127.0.0.2',updated_at=now()-interval '25 hours' WHERE session_id=$1",
    )
    .bind(&second)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("UPDATE users SET current_sign_in_at=now() WHERE id=$1")
        .bind(USER)
        .execute(&pool)
        .await
        .unwrap();
    let cookie = application_controller::signed_session_cookie(
        &second,
        "user-persistence-cookie-secret",
        Utc::now() + chrono::Duration::days(365),
        false,
    );
    let cookie = cookie.split(';').next().unwrap();
    let signed_in = application_controller::authenticate(
        &pool,
        &mut redis,
        Some(cookie),
        "user-persistence-cookie-secret",
        Utc::now(),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(signed_in.user.id, USER);
    assert_eq!(signed_in.session.session_id, second);
    assert_eq!(signed_in.session.ip.as_deref(), Some("127.0.0.2/32"));
    assert!(signed_in.session.updated_at > (Utc::now() - chrono::Duration::hours(1)).naive_utc());
    assert_eq!(signed_in.actor().current_user_id, Some(USER));
    sqlx::query(
        "INSERT INTO user_roles \
         (id,name,permissions,position,created_at,updated_at) \
         VALUES ($1,'dashboard-route',$2,1,now(),now())",
    )
    .bind(ROLE)
    .bind(mastodon::models::user_role::Privilege::ViewDashboard.bit())
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("UPDATE users SET role_id=$2 WHERE id=$1")
        .bind(USER)
        .bind(ROLE)
        .execute(&pool)
        .await
        .unwrap();
    let mut env = mastodon::config::Env::new();
    env.insert("RAILS_ENV".to_owned(), "test".to_owned());
    env.insert("LOCAL_DOMAIN".to_owned(), "example.test".to_owned());
    env.insert(
        "SECRET_KEY_BASE".to_owned(),
        "user-persistence-cookie-secret".to_owned(),
    );
    let vite_config = mastodon::vendor::vite_ruby::Config::resolve(
        &mastodon::config::Env::new(),
        mastodon::config::RailsEnv::Test,
        env!("CARGO_MANIFEST_DIR"),
    );
    let vite_manifest = mastodon::vendor::vite_ruby::Manifest::load(
        &vite_config,
        &[r#"{
            "themes/default.css":{"file":"assets/default.css","name":"themes/default","isEntry":true},
            "entrypoints/common.ts":{"file":"assets/common.js"},
            "entrypoints/public.tsx":{"file":"assets/public.js"},
            "entrypoints/admin.tsx":{"file":"assets/admin.js"},
            "styles/entrypoints/inert.scss":{"file":"assets/inert.css"},
            "locales/en.json":{"file":"assets/en.json"}
        }"#],
    );
    let state = mastodon::AppState::new(mastodon::AppStateData {
        database: mastodon::app::helpers::database_helper::Database::new(pool.clone(), None),
        redis: redis.clone(),
        worker_redis: redis.clone(),
        env: env.clone(),
        request: mastodon::app::lib::request::Environment::resolve(
            &env,
            mastodon::config::RailsEnv::Test,
        )
        .unwrap(),
        runtime: std::sync::Arc::new(
            mastodon::app::services::activitypub_context::Runtime::resolve(
                &env,
                mastodon::config::RailsEnv::Test,
                mastodon::app::lib::request::Environment::resolve(
                    &env,
                    mastodon::config::RailsEnv::Test,
                )
                .unwrap(),
            ),
        ),
        vite: mastodon::ViteRuntime {
            config: vite_config,
            manifest: vite_manifest,
        },
        web: mastodon::app::views::page::WebRuntime::resolve(std::path::Path::new(env!(
            "MASTODON_WORKSPACE_ROOT"
        ))),
    });
    let response = mastodon::app::controllers::admin::dashboard_controller::admin_redirect().await;
    assert_eq!(response.status(), axum::http::StatusCode::FOUND);
    assert_eq!(
        response.headers()[axum::http::header::LOCATION],
        "/admin/dashboard"
    );
    let response = mastodon::app::controllers::admin::dashboard_controller::show(
        axum::extract::State(state.clone()),
        None,
        axum::http::HeaderMap::new(),
    )
    .await;
    assert_eq!(response.status(), axum::http::StatusCode::FOUND);
    assert_eq!(
        response.headers()[axum::http::header::LOCATION],
        "/auth/sign_in"
    );
    assert_eq!(response.headers()["cache-control"], "private, no-store");
    assert_eq!(response.headers()["referrer-policy"], "same-origin");
    let mut headers = axum::http::HeaderMap::new();
    headers.insert(axum::http::header::COOKIE, cookie.parse().unwrap());
    headers.insert("x-forwarded-for", "127.0.0.99".parse().unwrap());
    let response = mastodon::app::controllers::admin::dashboard_controller::show(
        axum::extract::State(state),
        None,
        headers,
    )
    .await;
    assert_eq!(response.status(), axum::http::StatusCode::OK);
    assert_eq!(response.headers()["cache-control"], "private, no-store");
    assert_eq!(response.headers()["referrer-policy"], "same-origin");
    assert!(response.headers().contains_key("content-security-policy"));
    assert_eq!(
        response.headers()[axum::http::header::CONTENT_TYPE],
        "text/html; charset=utf-8"
    );
    let refreshed = response.headers()[axum::http::header::SET_COOKIE]
        .to_str()
        .unwrap();
    assert!(refreshed.starts_with("_session_id="));
    assert!(refreshed.contains("Expires="));
    assert!(refreshed.contains("HttpOnly; SameSite=Lax"));
    let body = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    let body = String::from_utf8(body.to_vec()).unwrap();
    assert!(body.starts_with("<!DOCTYPE html>"));
    assert!(body.contains("<h1>Dashboard</h1>"));
    assert!(body.contains("data-admin-component=\"Counter\""));
    assert!(body.contains("data-admin-component=\"Retention\""));
    assert!(body.contains("href=\"/admin/reports\""));
    assert!(body.contains("name=\"csrf-token\""));
    assert!(body.contains("id=\"initial-state\""));
    assert!(body.contains("\"media_attachments\""));
    assert!(body.contains("\"push_subscription\":null"));
    assert!(body.contains("\"role\":{"));
    assert!(body.contains("id=\"admin\""));
    assert!(body.contains("id=\"dashboard\" class=\"selected simple-navigation-active-leaf\""));
    assert_eq!(
        sqlx::query_scalar::<_, String>(
            "SELECT ip::text FROM session_activations WHERE session_id=$1"
        )
        .bind(&second)
        .fetch_one(&pool)
        .await
        .unwrap(),
        "127.0.0.99/32"
    );
    user.activate_session(&pool, &mut redis, Some("no-ip"), None, 10)
        .await
        .unwrap();
    let ips = user.ips(&pool).await.unwrap();
    assert_eq!(ips.len(), 3);
    assert!(ips.iter().any(|row| row.ip.is_none()));
    assert!(ips
        .iter()
        .any(|row| row.ip.as_deref() == Some("192.0.2.10")));
    let account_ips = UserIp::for_account(&pool, ACCOUNT).await.unwrap();
    assert_eq!(account_ips.len(), ips.len());
    assert!(account_ips.iter().all(|row| row.user_id == USER));
    let latest = UserIp::for_user_by_latest(&pool, USER).await.unwrap();
    assert!(latest
        .windows(2)
        .all(|rows| rows[0].used_at >= rows[1].used_at));
    let subnet = UserIp::user_contained_by(&pool, USER, "192.0.2.0/24")
        .await
        .unwrap();
    assert_eq!(subnet.len(), 1);
    assert_eq!(subnet[0].user(&pool).await.unwrap().id, USER);
    assert!(subnet[0].readonly());
    assert!(UserIp::containing(&pool, "192.0.2.10")
        .await
        .unwrap()
        .iter()
        .any(|row| row.user_id == USER));
    assert!(UserIp::contained_by(&pool, "127.0.0.0/8")
        .await
        .unwrap()
        .iter()
        .any(|row| row.user_id == USER));
    assert_eq!(UserIp::find(&pool, USER).await.unwrap().user_id, USER);
    assert_eq!(
        render_rest(&rest_serializer::admin_ip(&rest_serializer::AdminIp {
            ip: None,
            used_at: None,
        })),
        serde_json::json!({"ip": null, "used_at": null})
    );

    let encryption = active_record_encryption::Config {
        primary_key: "test_primary_key_DO_NOT_USE_IN_PRODUCTION".to_owned(),
        deterministic_key: "test_deterministic_key_DO_NOT_USE_IN_PRODUCTION".to_owned(),
        key_derivation_salt: "test_salt_DO_NOT_USE_IN_PRODUCTION".to_owned(),
    };
    let secret = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";
    user.set_otp_secret(&pool, &encryption, secret)
        .await
        .unwrap();
    assert_eq!(
        user.otp_secret(&pool, &encryption)
            .await
            .unwrap()
            .as_deref(),
        Some(secret)
    );
    let epoch = Utc::now().timestamp();
    let code = mastodon::vendor::rotp::totp_at(secret, epoch).unwrap();
    assert!(user
        .verify_and_consume_otp(&pool, &encryption, &code, epoch)
        .await
        .unwrap());
    assert!(
        !user
            .verify_and_consume_otp(&pool, &encryption, &code, epoch)
            .await
            .unwrap(),
        "the consumed timestep rejects a replay"
    );

    let negative_credential = WebauthnCredential::create(
        &pool,
        NewWebauthnCredential {
            external_id: Some("negative".to_owned()),
            nickname: Some("negative".to_owned()),
            public_key: Some("public".to_owned()),
            sign_count: Some(-1),
            user_id: Some(USER),
        },
    )
    .await
    .unwrap_err();
    assert_eq!(
        negative_credential.to_string(),
        "Validation failed: Sign count must be greater than or equal to 0"
    );
    let credential = WebauthnCredential::create(
        &pool,
        NewWebauthnCredential {
            external_id: Some("credential".to_owned()),
            nickname: Some("security key".to_owned()),
            public_key: Some("public".to_owned()),
            sign_count: Some(0),
            user_id: Some(USER),
        },
    )
    .await
    .unwrap();
    let duplicate = WebauthnCredential::create(
        &pool,
        NewWebauthnCredential {
            external_id: Some("credential".to_owned()),
            nickname: Some("security key".to_owned()),
            public_key: Some("other".to_owned()),
            sign_count: Some(0),
            user_id: Some(USER),
        },
    )
    .await
    .unwrap_err();
    assert_eq!(
        duplicate.to_string(),
        "Validation failed: External has already been taken, Nickname has already been taken"
    );
    assert_eq!(
        user.webauthn_credentials(&pool).await.unwrap(),
        [credential]
    );
    user.disable_two_factor(&pool).await.unwrap();
    let two_factor: (bool, Option<String>, Option<Vec<String>>) = sqlx::query_as(
        "SELECT otp_required_for_login,otp_secret,otp_backup_codes FROM users WHERE id=$1",
    )
    .bind(USER)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(two_factor, (false, None, Some(Vec::new())));
    assert!(user.webauthn_credentials(&pool).await.unwrap().is_empty());

    sqlx::query(
        "INSERT INTO oauth_access_grants \
         (id,application_id,resource_owner_id,token,expires_in,redirect_uri,scopes,created_at) \
         VALUES ($1,$2,$3,'grant',600,'https://callback.example','read',now())",
    )
    .bind(GRANT)
    .bind(APPLICATION)
    .bind(USER)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO oauth_access_tokens \
         (id,application_id,resource_owner_id,token,scopes,created_at) \
         VALUES ($1,$2,$3,'revocable','read',now())",
    )
    .bind(REVOCABLE_TOKEN)
    .bind(APPLICATION)
    .bind(USER)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO web_push_subscriptions \
         (id,user_id,access_token_id,endpoint,key_p256dh,key_auth,data,standard,created_at,updated_at) \
         VALUES ($1,$2,$3,'https://push.example','key','auth','{}',TRUE,now(),now())",
    )
    .bind(PUSH)
    .bind(USER)
    .bind(REVOCABLE_TOKEN)
    .execute(&pool)
    .await
    .unwrap();

    user.revoke_access(&pool, &mut redis, Utc::now().naive_utc())
        .await
        .unwrap();
    let revoked: bool = sqlx::query_scalar(
        "SELECT bool_and(revoked_at IS NOT NULL) FROM oauth_access_tokens \
         WHERE resource_owner_id=$1",
    )
    .bind(USER)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(revoked);
    let push_exists: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM web_push_subscriptions WHERE id=$1)")
            .bind(PUSH)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(!push_exists);

    user.disable(&pool, &mut redis).await.unwrap();
    assert!(user.disabled);
    user.enable(&pool, &mut redis, chrono::Utc::now())
        .await
        .unwrap();
    assert!(!user.disabled);

    let old_digest = user.encrypted_password.clone();
    let session = user
        .activate_session(
            &pool,
            &mut redis,
            Some("invalid-password"),
            Some("127.0.0.3"),
            10,
        )
        .await
        .unwrap();
    user.change_password(&pool, &mut redis, "short", None, 4, Utc::now().naive_utc())
        .await
        .unwrap();
    assert_eq!(
        sqlx::query_scalar::<_, String>("SELECT encrypted_password FROM users WHERE id=$1")
            .bind(USER)
            .fetch_one(&pool)
            .await
            .unwrap(),
        old_digest,
        "the ignored non-bang update leaves an invalid password unchanged"
    );
    assert!(
        !session_activation::active(&pool, Some(&session))
            .await
            .unwrap(),
        "sessions are still destroyed when the password update is invalid"
    );

    async fn mail_jobs(redis: &mut redis::aio::ConnectionManager) -> Vec<String> {
        let queued: Vec<String> = redis::cmd("LRANGE")
            .arg("queue:mailers")
            .arg(0)
            .arg(-1)
            .query_async(redis)
            .await
            .unwrap();
        let mine: Vec<String> = queued
            .into_iter()
            .filter(|job| job.contains(&format!("gid://mastodon/User/{USER}\"")))
            .collect();
        for job in &mine {
            let _: i64 = redis::cmd("LREM")
                .arg("queue:mailers")
                .arg(0)
                .arg(job)
                .query_async(redis)
                .await
                .unwrap();
        }
        mine
    }
    mail_jobs(&mut redis).await;
    user.change_password(
        &pool,
        &mut redis,
        "a-long-enough-password",
        None,
        4,
        Utc::now().naive_utc(),
    )
    .await
    .unwrap();
    let queued = mail_jobs(&mut redis).await;
    assert!(
        queued.iter().any(|job| job.contains("\"password_change\"")),
        "the owner is told of the new password: {queued:?}"
    );

    cleanup(&pool).await;
}
