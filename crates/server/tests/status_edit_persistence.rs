static BINARIES: std::sync::LazyLock<mastodon::models::media_attachment::Binaries> =
    std::sync::LazyLock::new(mastodon::models::media_attachment::Binaries::from_process);

use std::collections::HashMap;

use mastodon::app::lib::inline_renderer::Renderer;
use mastodon::app::lib::request::{Environment, Transport};
use mastodon::app::services::activitypub_process_activity_service::{ActorVerifier, Context};
use mastodon::config::{Env, MastodonConfig, RailsEnv};
use mastodon::models::account::AccountRow;
use mastodon::models::concerns::attachmentable::Storage;
use mastodon::models::status_edit::{self, PollSnapshot, PreservedMediaAttachment, StatusEdit};
use mastodon::support::paperclip::storage::Backend;
use mastodon::vendor::json_ld::context::NoRemoteContexts;
use mastodon::{AppState, AppStateData};
use redis::AsyncCommands;
use sqlx::PgPool;

const ACCOUNT: i64 = 9_693_000_001;
const USER: i64 = 9_693_000_002;
const TOKEN: i64 = 9_693_000_003;
const APPLICATION: i64 = 9_693_000_004;
const STATUS: i64 = 9_693_100_001;
const QUOTED: i64 = 9_693_100_002;
const QUOTE: i64 = 9_693_100_003;
const SPAM_TEXT: &str = "status-edit-silent-drop-marker";
const MEDIA: [i64; 5] = [
    9_693_200_001,
    9_693_200_002,
    9_693_200_003,
    9_693_200_004,
    9_693_200_005,
];

struct RefusingVerifier;

impl ActorVerifier for RefusingVerifier {
    fn verify_actor(
        &self,
        _: &serde_json::Value,
    ) -> impl std::future::Future<Output = mastodon::error::AppResult<Option<AccountRow>>> {
        std::future::ready(Ok(None))
    }
}

async fn endpoint_request(
    method: &str,
    endpoint: String,
    token: Option<&str>,
    content_type: Option<&str>,
    body: Vec<u8>,
) -> mastodon::support::paperclip::storage::http::Response {
    let method = method.to_owned();
    let token = token.map(str::to_owned);
    let content_type = content_type.map(str::to_owned);
    tokio::task::spawn_blocking(move || {
        let endpoint =
            mastodon::support::paperclip::storage::http::Endpoint::parse(&endpoint).unwrap();
        let mut headers = Vec::new();
        if let Some(token) = token {
            headers.push(("Authorization".to_owned(), format!("Bearer {token}")));
        }
        if let Some(content_type) = content_type {
            headers.push(("Content-Type".to_owned(), content_type));
        }
        mastodon::support::paperclip::storage::http::perform(
            &method,
            &endpoint,
            &headers,
            &body,
            mastodon::support::paperclip::storage::http::Timeouts::default(),
        )
        .unwrap()
    })
    .await
    .unwrap()
}

async fn cleanup(pool: &PgPool) {
    let _ = sqlx::query("DELETE FROM oauth_access_tokens WHERE id = $1")
        .bind(TOKEN)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(USER)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM oauth_applications WHERE id = $1")
        .bind(APPLICATION)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM status_edits WHERE status_id = $1 OR account_id = $2")
        .bind(STATUS)
        .bind(ACCOUNT)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM reports WHERE target_account_id = $1 OR account_id = $1")
        .bind(ACCOUNT)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM media_attachments WHERE id = ANY($1)")
        .bind(MEDIA.as_slice())
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM quotes WHERE account_id = $1 OR quoted_account_id = $1")
        .bind(ACCOUNT)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM statuses WHERE account_id = $1")
        .bind(ACCOUNT)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id = $1")
        .bind(ACCOUNT)
        .execute(pool)
        .await;
}

#[tokio::test]
async fn a_snapshot_round_trips_and_answers_what_status_edit_answers() {
    let Some(pool) = crate::support::db::pg().await else {
        eprintln!("skipping: PostgreSQL unavailable");
        return;
    };
    let Ok(mut redis) = mastodon::config::redis::connect().await else {
        eprintln!("skipping: Redis unavailable");
        return;
    };
    cleanup(&pool).await;

    sqlx::query(
        "INSERT INTO accounts (id,username,created_at,updated_at) \
         VALUES ($1,'status-edit',now(),now())",
    )
    .bind(ACCOUNT)
    .execute(&pool)
    .await
    .unwrap();
    for id in [QUOTED, STATUS] {
        sqlx::query(
            "INSERT INTO statuses (id,account_id,text,spoiler_text,sensitive,created_at,updated_at) \
             VALUES ($1,$2,'hello :thing:','cw :thing:',TRUE,now(),now())",
        )
        .bind(id)
        .bind(ACCOUNT)
        .execute(&pool)
        .await
        .unwrap();
    }
    for id in MEDIA {
        sqlx::query(
            "INSERT INTO media_attachments (id,account_id,status_id,created_at,updated_at) \
             VALUES ($1,$2,$3,now(),now())",
        )
        .bind(id)
        .bind(ACCOUNT)
        .bind(STATUS)
        .execute(&pool)
        .await
        .unwrap();
    }
    sqlx::query("UPDATE statuses SET ordered_media_attachment_ids = $2 WHERE id = $1")
        .bind(STATUS)
        .bind(MEDIA.as_slice())
        .execute(&pool)
        .await
        .unwrap();

    let status = mastodon::models::status::StatusRow::find(&pool, STATUS)
        .await
        .unwrap();
    let descriptions: HashMap<i64, Option<String>> = MEDIA
        .iter()
        .enumerate()
        .map(|(index, id)| (*id, Some(format!("alt {index}"))))
        .collect();
    let poll_options = ["yes".to_owned(), "no".to_owned()];

    let edit = status_edit::snapshot(
        &pool,
        &mut redis,
        &status,
        &status_edit::Snapshot {
            all_media_attachment_ids: MEDIA.as_slice(),
            descriptions: &descriptions,
            poll_options: Some(&poll_options),
            account_id: None,
            at_time: None,
            quote_id: Some(QUOTED),
            rate_limit: false,
        },
        true,
        chrono::Utc::now().timestamp(),
    )
    .await
    .unwrap();

    assert_eq!(edit.status_id, STATUS);
    assert_eq!(edit.account_id, Some(ACCOUNT));
    assert_eq!(edit.text, "hello :thing:");
    assert_eq!(edit.spoiler_text, "cw :thing:");
    assert_eq!(edit.sensitive, Some(true));
    assert_eq!(edit.quote_id, Some(QUOTED));
    assert_eq!(
        edit.ordered_media_attachment_ids.as_deref(),
        Some(MEDIA.as_slice()),
        "every ordered id is kept, only the descriptions are capped"
    );
    assert_eq!(
        edit.media_descriptions.as_deref().map(<[_]>::len),
        Some(4),
        "Status#ordered_media_attachments caps the descriptions at MEDIA_ATTACHMENTS_LIMIT"
    );

    let preserved = edit.ordered_media_attachments();
    assert_eq!(preserved.len(), 4);
    assert_eq!(
        preserved[0],
        PreservedMediaAttachment {
            media_attachment_id: MEDIA[0],
            description: Some("alt 0".to_owned()),
        }
    );
    assert_eq!(
        preserved[3],
        PreservedMediaAttachment {
            media_attachment_id: MEDIA[3],
            description: Some("alt 3".to_owned()),
        }
    );
    assert!(edit.with_media());
    assert!(edit.with_poll());
    assert!(!edit.with_preview_card());
    assert!(!edit.is_reblog());
    assert_eq!(
        edit.poll(),
        Some(PollSnapshot {
            options: poll_options.to_vec(),
            account_id: Some(ACCOUNT),
            status_id: STATUS,
        })
    );
    assert_eq!(edit.quote(Some(QUOTED)), Some(QUOTED));
    assert_eq!(
        edit.quote(Some(STATUS)),
        None,
        "a re-quoted status is dropped"
    );
    assert_eq!(edit.quote(None), None);
    assert_eq!(edit.emojifiable_text(), "cw :thing: hello :thing: yes no");

    let ordered = StatusEdit::ordered(&pool, STATUS).await.unwrap();
    assert_eq!(ordered.len(), 1);
    assert_eq!(ordered[0], edit);
    assert_eq!(StatusEdit::find(&pool, edit.id).await.unwrap(), edit);

    let empty = StatusEdit {
        media_descriptions: None,
        ordered_media_attachment_ids: None,
        poll_options: Some(Vec::new()),
        ..edit.clone()
    };
    assert!(empty.ordered_media_attachments().is_empty());
    assert!(!empty.with_media());
    assert!(!empty.with_poll());
    assert_eq!(empty.poll(), None);
    assert_eq!(empty.emojifiable_text(), "cw :thing: hello :thing:");

    sqlx::query("DELETE FROM status_edits WHERE status_id = $1")
        .bind(STATUS)
        .execute(&pool)
        .await
        .unwrap();
    let env: Env = [("LOCAL_DOMAIN".to_owned(), "local.test".to_owned())]
        .into_iter()
        .collect();
    let renderer = Renderer::resolve(&env, RailsEnv::Test);
    let config = MastodonConfig::default();
    let loader = NoRemoteContexts;
    let paperclip = mastodon::config::paperclip::resolve(&env, RailsEnv::Test, "/srv/mastodon");
    let store = Backend::Filesystem;
    let storage = Storage {
        options: &paperclip,
        store: &store,
    };
    let environment = Environment {
        user_agent: "Mastodon/test".to_owned(),
        transport: Transport::default(),
        exceptions: Vec::new(),
    };
    let date = httpdate::fmt_http_date(std::time::SystemTime::now());
    let mut context = Context {
        pool: &pool,
        redis: &mut redis,
        tag_manager: &renderer.tag_manager,
        ostatus: &renderer.ctx.ostatus,
        routes: &renderer.ctx.routes,
        uris: &renderer.ctx.uris,
        ap_ctx: &renderer.ctx,
        config: &config,
        environment: &environment,
        loader: &loader,
        s3_permissions: "public-read",
        cache_buster_enabled: false,
        ffprobe_binary: std::path::Path::new("ffprobe"),
        binaries: &BINARIES,
        date: &date,
        now: chrono::Utc::now(),
    };
    let status = mastodon::models::status::StatusRow::find(&pool, STATUS)
        .await
        .unwrap();
    let invalid = mastodon::app::services::update_status_service::call(
        &RefusingVerifier,
        &mut context,
        &storage,
        &status,
        ACCOUNT,
        &mastodon::app::services::update_status_service::Options {
            media_ids: Some(vec!["9693999999".to_owned()]),
            ..Default::default()
        },
        None,
    )
    .await;
    assert!(matches!(
        invalid,
        Err(mastodon::error::AppError::RawValidation(_))
    ));
    assert!(StatusEdit::ordered(&pool, STATUS).await.unwrap().is_empty());
    assert_eq!(
        mastodon::models::status::StatusRow::find(&pool, STATUS)
            .await
            .unwrap()
            .text,
        "hello :thing:"
    );

    let updated = mastodon::app::services::update_status_service::call(
        &RefusingVerifier,
        &mut context,
        &storage,
        &status,
        ACCOUNT,
        &mastodon::app::services::update_status_service::Options {
            text: Some("changed".to_owned()),
            ..Default::default()
        },
        None,
    )
    .await
    .unwrap();
    assert_eq!(updated.text, "changed");
    assert_eq!(
        StatusEdit::ordered(&pool, STATUS)
            .await
            .unwrap()
            .into_iter()
            .map(|edit| edit.text)
            .collect::<Vec<_>>(),
        ["hello :thing:", "changed"]
    );

    let updated = mastodon::app::services::update_status_service::call(
        &RefusingVerifier,
        &mut context,
        &storage,
        &updated,
        ACCOUNT,
        &mastodon::app::services::update_status_service::Options {
            text: Some(" ".to_owned()),
            spoiler_text: Some("promoted warning".to_owned()),
            ..Default::default()
        },
        None,
    )
    .await
    .unwrap();
    assert_eq!(updated.text, "promoted warning");
    assert_eq!(updated.spoiler_text, "cw :thing:");
    assert!(updated.sensitive);

    sqlx::query(
        "UPDATE media_attachments SET description='keep me',file_meta='{\"focus\":{\"x\":0.1,\"y\":0.2}}'::jsonb WHERE id=$1",
    )
    .bind(MEDIA[0])
    .execute(&pool)
    .await
    .unwrap();
    let updated = mastodon::app::services::update_status_service::call(
        &RefusingVerifier,
        &mut context,
        &storage,
        &updated,
        ACCOUNT,
        &mastodon::app::services::update_status_service::Options {
            media_ids: Some(MEDIA[..4].iter().map(i64::to_string).collect()),
            media_attributes: Some(vec![
                mastodon::app::services::update_status_service::MediaAttributes {
                    id: MEDIA[0].to_string(),
                    focus: Some(None),
                    ..Default::default()
                },
            ]),
            ..Default::default()
        },
        None,
    )
    .await
    .unwrap();
    assert_eq!(
        updated.ordered_media_attachment_ids,
        Some(MEDIA[..4].to_vec())
    );
    let media: (Option<String>, serde_json::Value) =
        sqlx::query_as("SELECT description,file_meta FROM media_attachments WHERE id=$1")
            .bind(MEDIA[0])
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(media.0.as_deref(), Some("keep me"));
    assert!(media.1.get("focus").is_none());

    sqlx::query(
        "INSERT INTO users \
         (id,account_id,email,encrypted_password,confirmed_at,current_sign_in_at,approved,created_at,updated_at) \
         VALUES ($1,$2,'status-edit@example.com','hash',now(),now(),TRUE,now(),now())",
    )
    .bind(USER)
    .bind(ACCOUNT)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO oauth_applications \
         (id,name,uid,secret,redirect_uri,scopes,superapp,confidential,created_at,updated_at) \
         VALUES ($1,'status edit client','status-edit-client','secret',\
                 'urn:ietf:wg:oauth:2.0:oob','read write',FALSE,TRUE,now(),now())",
    )
    .bind(APPLICATION)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO oauth_access_tokens \
         (id,application_id,resource_owner_id,token,scopes,created_at) \
         VALUES ($1,$2,$3,'status-edit-token','read:statuses read:search write:statuses',now())",
    )
    .bind(TOKEN)
    .bind(APPLICATION)
    .bind(USER)
    .execute(&pool)
    .await
    .unwrap();

    let mut endpoint_env: Env = [
        ("LOCAL_DOMAIN".to_owned(), "local.test".to_owned()),
        ("RAILS_ENV".to_owned(), "test".to_owned()),
    ]
    .into_iter()
    .collect();
    endpoint_env.insert(
        "RAILS_ROOT".to_owned(),
        std::path::Path::new(env!("MASTODON_WORKSPACE_ROOT"))
            .display()
            .to_string(),
    );
    let endpoint_environment = Environment::resolve(&endpoint_env, RailsEnv::Test).unwrap();
    let endpoint_runtime = mastodon::app::services::activitypub_context::Runtime::resolve(
        &endpoint_env,
        RailsEnv::Test,
        endpoint_environment.clone(),
    );
    let state = AppState::new(AppStateData {
        database: mastodon::app::helpers::database_helper::Database::new(pool.clone(), None),
        redis: redis.clone(),
        worker_redis: redis.clone(),
        env: endpoint_env,
        request: endpoint_environment,
        runtime: std::sync::Arc::new(endpoint_runtime),
        vite: mastodon::ViteRuntime {
            config: mastodon::vendor::vite_ruby::Config::resolve(
                &mastodon::config::Env::new(),
                mastodon::config::RailsEnv::Test,
                env!("CARGO_MANIFEST_DIR"),
            ),
            manifest: Default::default(),
        },
        web: mastodon::app::views::page::WebRuntime::resolve(std::path::Path::new(env!(
            "MASTODON_WORKSPACE_ROOT"
        ))),
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        let _ = axum::serve(
            listener,
            mastodon::router(state).into_make_service_with_connect_info::<std::net::SocketAddr>(),
        )
        .await;
    });
    let response = endpoint_request(
        "PUT",
        format!("{base}/api/v1/statuses/{STATUS}"),
        Some("status-edit-token"),
        Some("application/x-www-form-urlencoded"),
        b"status=updated+through+the+controller&quote_approval_policy=public".to_vec(),
    )
    .await;
    assert_eq!(
        response.status,
        200,
        "{}",
        String::from_utf8_lossy(&response.body)
    );
    let document: serde_json::Value = serde_json::from_slice(&response.body).unwrap();
    assert_eq!(document["id"], STATUS.to_string());
    let persisted = mastodon::models::status::StatusRow::find(&pool, STATUS)
        .await
        .unwrap();
    assert_eq!(persisted.text, "updated through the controller");
    assert_eq!(persisted.quote_approval_policy, 2 << 16);

    let boundary = "status-edit-boundary";
    let mut multipart = format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"status\"\r\n\r\ninvalid thumbnail update\r\n\
         --{boundary}\r\nContent-Disposition: form-data; name=\"media_ids[]\"\r\n\r\n{}\r\n\
         --{boundary}\r\nContent-Disposition: form-data; name=\"media_attributes[0][id]\"\r\n\r\n{}\r\n\
         --{boundary}\r\nContent-Disposition: form-data; name=\"media_attributes[0][thumbnail]\"; filename=\"thumbnail.txt\"\r\nContent-Type: text/plain\r\n\r\n",
        MEDIA[0], MEDIA[0]
    )
    .into_bytes();
    multipart.extend_from_slice(b"not an image");
    multipart.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    let response = endpoint_request(
        "PATCH",
        format!("{base}/api/v1/statuses/{STATUS}"),
        Some("status-edit-token"),
        Some(&format!("multipart/form-data; boundary={boundary}")),
        multipart,
    )
    .await;
    assert_eq!(response.status, 422);
    assert_eq!(response.header("x-ratelimit-limit"), Some("300"));
    assert_eq!(
        mastodon::models::status::StatusRow::find(&pool, STATUS)
            .await
            .unwrap()
            .text,
        "updated through the controller"
    );

    let response = endpoint_request(
        "POST",
        format!("{base}/api/v1/statuses"),
        Some("status-edit-token"),
        Some("application/json"),
        serde_json::to_vec(&serde_json::json!({
            "status": "created through the controller",
            "visibility": "unlisted"
        }))
        .unwrap(),
    )
    .await;
    assert_eq!(
        response.status,
        200,
        "{}",
        String::from_utf8_lossy(&response.body)
    );
    assert_eq!(response.header("x-ratelimit-limit"), Some("300"));
    let created: serde_json::Value = serde_json::from_slice(&response.body).unwrap();
    let created_id = created["id"].as_str().unwrap().parse::<i64>().unwrap();
    let created_row = mastodon::models::status::StatusRow::find(&pool, created_id)
        .await
        .unwrap();
    assert_eq!(created_row.application_id, Some(APPLICATION));

    for (field, error) in [
        (
            "in_reply_to_id",
            "The post you are trying to reply to does not appear to exist.",
        ),
        (
            "quoted_status_id",
            "The post you are trying to quote does not appear to exist.",
        ),
    ] {
        let mut payload = serde_json::json!({ "status": "missing reference" });
        payload.as_object_mut().unwrap().insert(
            field.to_owned(),
            serde_json::Value::String("9693999999".to_owned()),
        );
        let response = endpoint_request(
            "POST",
            format!("{base}/api/v1/statuses"),
            Some("status-edit-token"),
            Some("application/json"),
            serde_json::to_vec(&payload).unwrap(),
        )
        .await;
        assert_eq!(response.status, 404);
        assert_eq!(response.header("x-ratelimit-limit"), Some("300"));
        let document: serde_json::Value = serde_json::from_slice(&response.body).unwrap();
        assert_eq!(document["error"], error);
    }

    let _: usize = redis
        .sadd(
            mastodon::app::lib::antispam::ALL_TIME_SPAMMY_TEXTS_KEY,
            SPAM_TEXT,
        )
        .await
        .unwrap();
    let persisted_before: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM statuses WHERE account_id = $1")
            .bind(ACCOUNT)
            .fetch_one(&pool)
            .await
            .unwrap();
    let response = endpoint_request(
        "POST",
        format!("{base}/api/v1/statuses"),
        Some("status-edit-token"),
        Some("application/json"),
        serde_json::to_vec(&serde_json::json!({
            "status": SPAM_TEXT,
            "in_reply_to_id": QUOTED.to_string()
        }))
        .unwrap(),
    )
    .await;
    assert_eq!(
        response.status,
        200,
        "{}",
        String::from_utf8_lossy(&response.body)
    );
    let dropped: serde_json::Value = serde_json::from_slice(&response.body).unwrap();
    let dropped_id = dropped["id"].as_str().unwrap().parse::<i64>().unwrap();
    assert!(dropped_id > 0);
    assert_eq!(dropped["content"], format!("<p>{SPAM_TEXT}</p>"));
    assert!(
        mastodon::models::status::StatusRow::find_by_id(&pool, dropped_id)
            .await
            .unwrap()
            .is_none()
    );
    let persisted_after: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM statuses WHERE account_id = $1")
            .bind(ACCOUNT)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(persisted_after, persisted_before);

    let scheduled_before: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM scheduled_statuses WHERE account_id = $1")
            .bind(ACCOUNT)
            .fetch_one(&pool)
            .await
            .unwrap();
    let response = endpoint_request(
        "POST",
        format!("{base}/api/v1/statuses"),
        Some("status-edit-token"),
        Some("application/json"),
        serde_json::to_vec(&serde_json::json!({
            "status": SPAM_TEXT,
            "in_reply_to_id": QUOTED.to_string(),
            "scheduled_at": (chrono::Utc::now() + chrono::Duration::hours(1)).to_rfc3339()
        }))
        .unwrap(),
    )
    .await;
    assert_eq!(
        response.status,
        200,
        "{}",
        String::from_utf8_lossy(&response.body)
    );
    let dropped_scheduled: serde_json::Value = serde_json::from_slice(&response.body).unwrap();
    assert_eq!(dropped_scheduled["id"], "");
    assert_eq!(dropped_scheduled["params"]["text"], SPAM_TEXT);
    let scheduled_after: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM scheduled_statuses WHERE account_id = $1")
            .bind(ACCOUNT)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(scheduled_after, scheduled_before);
    let _: usize = redis
        .srem(
            mastodon::app::lib::antispam::ALL_TIME_SPAMMY_TEXTS_KEY,
            SPAM_TEXT,
        )
        .await
        .unwrap();

    let response = endpoint_request(
        "GET",
        format!("{base}/api/v1/statuses?id%5B%5D={STATUS}&id%5B%5D={created_id}"),
        Some("status-edit-token"),
        None,
        Vec::new(),
    )
    .await;
    assert_eq!(response.status, 200);
    let indexed: serde_json::Value = serde_json::from_slice(&response.body).unwrap();
    let indexed_ids: Vec<String> = indexed
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|status| status["id"].as_str().map(str::to_owned))
        .collect();
    assert!(indexed_ids.contains(&STATUS.to_string()));
    assert!(indexed_ids.contains(&created_id.to_string()));

    let response = endpoint_request(
        "GET",
        format!("{base}/api/v1/statuses/{created_id}"),
        None,
        None,
        Vec::new(),
    )
    .await;
    assert_eq!(response.status, 200);
    assert_eq!(
        response.header("cache-control"),
        Some("max-age=15, public, stale-while-revalidate=30, stale-if-error=86400")
    );

    sqlx::query(
        "INSERT INTO quotes \
         (id,account_id,status_id,quoted_status_id,quoted_account_id,legacy,state,created_at,updated_at) \
         VALUES ($1,$2,$3,$4,$2,FALSE,0,now(),now())",
    )
    .bind(QUOTE)
    .bind(ACCOUNT)
    .bind(created_id)
    .bind(QUOTED)
    .execute(&pool)
    .await
    .unwrap();

    // The composer looks a pasted link up through search; its statuses are rendered for the
    // signed-in user, who may always quote their own post.
    let response = endpoint_request(
        "GET",
        format!(
            "{base}/api/v2/search?q={}&type=statuses&resolve=true&limit=2",
            mastodon::vendor::action_view::url_encode(&format!(
                "https://local.test/@status-edit/{QUOTED}"
            ))
        ),
        Some("status-edit-token"),
        None,
        Vec::new(),
    )
    .await;
    assert_eq!(
        response.status,
        200,
        "{}",
        String::from_utf8_lossy(&response.body)
    );
    let found: serde_json::Value = serde_json::from_slice(&response.body).unwrap();
    assert_eq!(found["statuses"][0]["id"], QUOTED.to_string(), "{found}");
    assert_eq!(
        found["statuses"][0]["quote_approval"]["current_user"],
        "automatic"
    );
    assert_eq!(found["statuses"][0]["favourited"], false);

    let response = endpoint_request(
        "DELETE",
        format!("{base}/api/v1/statuses/{created_id}?delete_media=true"),
        Some("status-edit-token"),
        None,
        Vec::new(),
    )
    .await;
    server.abort();
    assert_eq!(response.status, 200);
    let deleted: serde_json::Value = serde_json::from_slice(&response.body).unwrap();
    assert_eq!(deleted["text"], "created through the controller");
    assert!(deleted.get("content").is_none());
    assert_eq!(deleted["quote"]["state"], "pending");
    assert_eq!(deleted["quote"]["quoted_status"]["id"], QUOTED.to_string());
    assert_eq!(deleted["quote"]["quoted_status"]["text"], "hello :thing:");
    assert!(mastodon::models::status::StatusRow::find(&pool, created_id)
        .await
        .unwrap()
        .deleted_at
        .is_some());

    cleanup(&pool).await;
}
