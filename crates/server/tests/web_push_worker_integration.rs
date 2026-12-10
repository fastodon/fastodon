use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use chrono::Utc;
use mastodon::app::lib::inline_renderer::Renderer;
use mastodon::app::lib::request::{Environment, Transport};
use mastodon::app::workers::web_push_notification_worker::{self as worker, Config, Outcome};
use mastodon::config::{Env, RailsEnv};
use mastodon::models::web_push_subscription::{NewWebPushSubscription, WebPushSubscription};
use mastodon::vendor::cidr::Cidr;
use mastodon::vendor::webpush::VapidKey;
use openssl::bn::BigNumContext;
use openssl::ec::{EcGroup, EcKey, PointConversionForm};
use openssl::nid::Nid;
use sqlx::PgPool;

const APPLICATION: i64 = 9_699_000_001;
const RECIPIENT_ACCOUNT: i64 = 9_699_000_002;
const SENDER_ACCOUNT: i64 = 9_699_000_003;
const USER: i64 = 9_699_000_004;
const TOKEN: i64 = 9_699_000_005;
const STATUS: i64 = 9_699_000_006;
const MENTION: i64 = 9_699_000_007;
const NOTIFICATION: i64 = 9_699_000_008;
const SUBSCRIPTION: i64 = 9_699_000_009;

async fn cleanup(pool: &PgPool) {
    for (sql, id) in [
        (
            "DELETE FROM web_push_subscriptions WHERE id=$1",
            SUBSCRIPTION,
        ),
        ("DELETE FROM notifications WHERE id=$1", NOTIFICATION),
        ("DELETE FROM mentions WHERE id=$1", MENTION),
        ("DELETE FROM statuses WHERE id=$1", STATUS),
        ("DELETE FROM oauth_access_tokens WHERE id=$1", TOKEN),
        ("DELETE FROM users WHERE id=$1", USER),
        ("DELETE FROM oauth_applications WHERE id=$1", APPLICATION),
    ] {
        let _ = sqlx::query(sql).bind(id).execute(pool).await;
    }
    let _ = sqlx::query("DELETE FROM accounts WHERE id=ANY($1)")
        .bind(vec![RECIPIENT_ACCOUNT, SENDER_ACCOUNT])
        .execute(pool)
        .await;
}

fn urlsafe(bytes: &[u8]) -> String {
    mastodon::vendor::base64::strict_encode64(bytes)
        .replace('+', "-")
        .replace('/', "_")
}

fn ec_material() -> (String, String, VapidKey) {
    let group = EcGroup::from_curve_name(Nid::X9_62_PRIME256V1).unwrap();
    let client = EcKey::generate(&group).unwrap();
    let vapid = EcKey::generate(&group).unwrap();
    let mut context = BigNumContext::new().unwrap();
    let public = |key: &EcKey<_>, context: &mut BigNumContext| {
        key.public_key()
            .to_bytes(&group, PointConversionForm::UNCOMPRESSED, context)
            .unwrap()
    };
    let client_public = public(&client, &mut context);
    let vapid_public = public(&vapid, &mut context);
    (
        urlsafe(&client_public),
        urlsafe(b"0123456789abcdef"),
        VapidKey::from_keys(
            &urlsafe(&vapid_public),
            &urlsafe(&vapid.private_key().to_vec()),
        )
        .unwrap(),
    )
}

fn serve() -> (String, mpsc::Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        for response in [
            b"HTTP/1.1 201 Created\r\nContent-Length: 0\r\n\r\n".as_slice(),
            b"HTTP/1.1 410 Gone\r\nContent-Length: 0\r\n\r\n".as_slice(),
        ] {
            let (mut socket, _) = listener.accept().unwrap();
            let mut head = Vec::new();
            let mut byte = [0_u8; 1];
            while socket.read(&mut byte).unwrap_or(0) == 1 {
                head.push(byte[0]);
                if head.ends_with(b"\r\n\r\n") {
                    break;
                }
            }
            tx.send(String::from_utf8_lossy(&head).into_owned())
                .unwrap();
            socket.write_all(response).unwrap();
        }
    });
    (address, rx)
}

fn renderer() -> Renderer {
    let mut env = Env::new();
    env.insert("LOCAL_DOMAIN".to_owned(), "social.example".to_owned());
    env.insert("WEB_DOMAIN".to_owned(), "web.example".to_owned());
    env.insert("LOCAL_HTTPS".to_owned(), "true".to_owned());
    env.insert("RAILS_ENV".to_owned(), "test".to_owned());
    Renderer::resolve(&env, RailsEnv::Test)
}

#[tokio::test]
async fn sends_and_removes_a_permanently_gone_subscription() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    cleanup(&pool).await;
    let (endpoint, requests) = serve();
    let (p256dh, auth, vapid) = ec_material();

    sqlx::query(
        "INSERT INTO oauth_applications \
         (id,name,uid,secret,redirect_uri,scopes,confidential,superapp) \
         VALUES ($1,'push-worker','push-worker-uid','secret','https://callback.example','',TRUE,FALSE)",
    )
    .bind(APPLICATION)
    .execute(&pool)
    .await
    .unwrap();
    for (id, username) in [
        (RECIPIENT_ACCOUNT, "push-worker-recipient"),
        (SENDER_ACCOUNT, "push-worker-sender"),
    ] {
        sqlx::query(
            "INSERT INTO accounts (id,username,display_name,note,created_at,updated_at) \
             VALUES ($1,$2,'Sender','<p>profile</p>',now(),now())",
        )
        .bind(id)
        .bind(username)
        .execute(&pool)
        .await
        .unwrap();
    }
    sqlx::query(
        "INSERT INTO users (id,account_id,email,locale,created_at,updated_at) \
         VALUES ($1,$2,'push-worker@example.com','en',now(),now())",
    )
    .bind(USER)
    .bind(RECIPIENT_ACCOUNT)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO oauth_access_tokens \
         (id,application_id,resource_owner_id,token,scopes,created_at) \
         VALUES ($1,$2,$3,'PUSH_ACCESS_TOKEN','read',now())",
    )
    .bind(TOKEN)
    .bind(APPLICATION)
    .bind(USER)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO statuses \
         (id,account_id,text,spoiler_text,visibility,created_at,updated_at) \
         VALUES ($1,$2,'<p>Hello &amp; welcome</p>','',3,now(),now())",
    )
    .bind(STATUS)
    .bind(SENDER_ACCOUNT)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO mentions (id,status_id,account_id,silent,created_at,updated_at) \
         VALUES ($1,$2,$3,FALSE,now(),now())",
    )
    .bind(MENTION)
    .bind(STATUS)
    .bind(RECIPIENT_ACCOUNT)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO notifications \
         (id,account_id,activity_id,activity_type,type,from_account_id,filtered,created_at,updated_at) \
         VALUES ($1,$2,$3,'Mention','mention',$4,FALSE,now(),now())",
    )
    .bind(NOTIFICATION)
    .bind(RECIPIENT_ACCOUNT)
    .bind(MENTION)
    .bind(SENDER_ACCOUNT)
    .execute(&pool)
    .await
    .unwrap();
    WebPushSubscription::create(
        &pool,
        NewWebPushSubscription {
            id: Some(SUBSCRIPTION),
            data: Some(serde_json::json!({
                "policy": "all",
                "alerts": { "mention": true }
            })),
            endpoint: Some(format!("{endpoint}/push")),
            key_auth: Some(auth),
            key_p256dh: Some(p256dh),
            standard: true,
            access_token_id: Some(TOKEN),
            user_id: Some(USER),
        },
    )
    .await
    .unwrap();

    let config = Config {
        request: Environment {
            user_agent: "Mastodon/test".to_owned(),
            transport: Transport::default(),
            exceptions: vec![Cidr::parse("127.0.0.0/8").unwrap()],
        },
        vapid,
        contact_email: "admin@example.com".to_owned(),
        secret_key_base: "push-worker-secret".to_owned(),
    };
    let renderer = renderer();
    let now = Utc::now();

    assert_eq!(
        worker::perform(&pool, &renderer, &config, SUBSCRIPTION, NOTIFICATION, now)
            .await
            .unwrap(),
        Outcome::Sent(201)
    );
    let first = requests.recv_timeout(Duration::from_secs(2)).unwrap();
    assert!(first.starts_with("POST /push HTTP/1.1\r\n"));
    assert!(first.contains("\r\nContent-Encoding: aes128gcm\r\n"));
    assert!(first.contains("\r\nAuthorization: vapid t="));
    assert!(WebPushSubscription::find(&pool, SUBSCRIPTION).await.is_ok());

    assert_eq!(
        worker::perform(&pool, &renderer, &config, SUBSCRIPTION, NOTIFICATION, now)
            .await
            .unwrap(),
        Outcome::SubscriptionRemoved(410)
    );
    let second = requests.recv_timeout(Duration::from_secs(2)).unwrap();
    assert!(second.contains("\r\nUnsubscribe-URL: https://web.example/"));
    assert!(WebPushSubscription::find(&pool, SUBSCRIPTION)
        .await
        .is_err());

    cleanup(&pool).await;
}
