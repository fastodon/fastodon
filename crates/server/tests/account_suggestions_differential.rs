use std::{io::BufRead, io::Read, io::Write, net::TcpListener, sync::mpsc};

use mastodon::config::chewy::{self, Elasticsearch};
use mastodon::config::env::{Env, RailsEnv};
use mastodon::models::account_suggestions::{
    self, friends_of_friends_source, global_source, setting_source, similar_profiles_source, source,
};
use serde_json::Value;
use sqlx::PgPool;

const VIEWER: i64 = 9_698_000_001;
const ACCOUNT_BASE: i64 = 9_698_100_000;
const USER_BASE: i64 = 9_698_300_000;
const SEEDED: i64 = 9_698_000_000;

fn document() -> Value {
    serde_json::from_str(include_str!("fixtures/account_suggestions.json")).expect("valid JSON")
}

async fn cleanup(pool: &PgPool) {
    for statement in [
        "DELETE FROM follow_recommendation_mutes WHERE account_id = 9698000001",
        "DELETE FROM account_domain_blocks WHERE account_id = 9698000001",
        "DELETE FROM follow_requests WHERE account_id = 9698000001",
        "DELETE FROM follows WHERE account_id = 9698000001",
        "DELETE FROM users WHERE id > 9698300000 AND id < 9698400000",
        "DELETE FROM account_stats WHERE account_id > 9698000000 AND account_id < 9698200000",
        "DELETE FROM accounts WHERE id > 9698000000 AND id < 9698200000",
    ] {
        let _ = sqlx::query(statement).execute(pool).await;
    }
}

async fn account(
    pool: &PgPool,
    id: i64,
    username: &str,
    domain: Option<&str>,
    discoverable: bool,
    silenced: bool,
    memorial: bool,
) {
    sqlx::query(
        "INSERT INTO accounts (id,username,domain,discoverable,silenced_at,memorial,indexable,\
         created_at,updated_at) VALUES ($1,$2,$3,$4,$5,$6,TRUE,now(),now())",
    )
    .bind(id)
    .bind(username)
    .bind(domain)
    .bind(discoverable)
    .bind(silenced.then(|| chrono::Utc::now().naive_utc()))
    .bind(memorial)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO account_stats (account_id,statuses_count,following_count,followers_count,\
         created_at,updated_at) VALUES ($1,0,0,0,now(),now())",
    )
    .bind(id)
    .execute(pool)
    .await
    .unwrap();
}

async fn user(pool: &PgPool, id: i64, account_id: i64, approved: bool) {
    sqlx::query(
        "INSERT INTO users (id,account_id,email,approved,confirmed_at,created_at,updated_at) \
         VALUES ($1,$2,$3,$4,now(),now(),now())",
    )
    .bind(id)
    .bind(account_id)
    .bind(format!("suggest{id}@example.com"))
    .bind(approved)
    .execute(pool)
    .await
    .unwrap();
}

async fn seed(pool: &PgPool) {
    account(pool, VIEWER, "suggest-viewer", None, true, false, false).await;
    user(pool, USER_BASE + 1, VIEWER, true).await;
    account(
        pool,
        ACCOUNT_BASE + 1,
        "suggest-plain",
        None,
        true,
        false,
        false,
    )
    .await;
    user(pool, USER_BASE + 2, ACCOUNT_BASE + 1, true).await;
    account(
        pool,
        ACCOUNT_BASE + 2,
        "suggest-followed",
        None,
        true,
        false,
        false,
    )
    .await;
    user(pool, USER_BASE + 3, ACCOUNT_BASE + 2, true).await;
    account(
        pool,
        ACCOUNT_BASE + 3,
        "suggest-requested",
        None,
        true,
        false,
        false,
    )
    .await;
    user(pool, USER_BASE + 4, ACCOUNT_BASE + 3, true).await;
    account(
        pool,
        ACCOUNT_BASE + 4,
        "suggest-silenced",
        None,
        true,
        true,
        false,
    )
    .await;
    user(pool, USER_BASE + 5, ACCOUNT_BASE + 4, true).await;
    account(
        pool,
        ACCOUNT_BASE + 5,
        "suggest-memorial",
        None,
        true,
        false,
        true,
    )
    .await;
    user(pool, USER_BASE + 6, ACCOUNT_BASE + 5, true).await;
    account(
        pool,
        ACCOUNT_BASE + 6,
        "suggest-hidden",
        None,
        false,
        false,
        false,
    )
    .await;
    user(pool, USER_BASE + 7, ACCOUNT_BASE + 6, true).await;
    account(
        pool,
        ACCOUNT_BASE + 7,
        "suggest-remote",
        Some("remote.example"),
        true,
        false,
        false,
    )
    .await;
    account(
        pool,
        ACCOUNT_BASE + 8,
        "suggest-blocked-domain",
        Some("blocked.example"),
        true,
        false,
        false,
    )
    .await;
    account(
        pool,
        ACCOUNT_BASE + 9,
        "suggest-muted-rec",
        None,
        true,
        false,
        false,
    )
    .await;
    user(pool, USER_BASE + 8, ACCOUNT_BASE + 9, true).await;
    account(
        pool,
        ACCOUNT_BASE + 10,
        "suggest-unapproved",
        None,
        true,
        false,
        false,
    )
    .await;
    user(pool, USER_BASE + 9, ACCOUNT_BASE + 10, false).await;

    sqlx::query("INSERT INTO follows (account_id,target_account_id,created_at,updated_at) VALUES ($1,$2,now(),now())")
        .bind(VIEWER).bind(ACCOUNT_BASE + 2).execute(pool).await.unwrap();
    sqlx::query("INSERT INTO follow_requests (account_id,target_account_id,created_at,updated_at) VALUES ($1,$2,now(),now())")
        .bind(VIEWER).bind(ACCOUNT_BASE + 3).execute(pool).await.unwrap();
    sqlx::query("INSERT INTO account_domain_blocks (account_id,domain,created_at,updated_at) VALUES ($1,'blocked.example',now(),now())")
        .bind(VIEWER).execute(pool).await.unwrap();
    sqlx::query("INSERT INTO follow_recommendation_mutes (account_id,target_account_id,created_at,updated_at) VALUES ($1,$2,now(),now())")
        .bind(VIEWER).bind(ACCOUNT_BASE + 9).execute(pool).await.unwrap();
}

fn ids(value: &Value) -> Vec<i64> {
    value
        .as_array()
        .expect("ids")
        .iter()
        .map(|id| id.as_i64().expect("id"))
        .collect()
}

fn search_server(hit_ids: Vec<i64>) -> (Elasticsearch, mpsc::Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("search listener");
    let port = listener.local_addr().expect("search address").port();
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("search request");
        let mut reader = std::io::BufReader::new(stream.try_clone().expect("search stream"));
        let mut request = String::new();
        let mut content_length = 0usize;
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).expect("request header");
            if line == "\r\n" || line.is_empty() {
                break;
            }
            if let Some(value) = line
                .strip_prefix("Content-Length:")
                .or_else(|| line.strip_prefix("content-length:"))
            {
                content_length = value.trim().parse().expect("content length");
            }
            request.push_str(&line);
        }
        let mut body = vec![0u8; content_length];
        reader.read_exact(&mut body).expect("request body");
        request.push_str("\r\n");
        request.push_str(&String::from_utf8(body).expect("JSON body"));
        sender.send(request).expect("record request");

        let body = serde_json::to_vec(&serde_json::json!({
            "hits": {
                "hits": hit_ids.into_iter().map(|id| serde_json::json!({ "_id": id.to_string() })).collect::<Vec<_>>()
            }
        }))
        .expect("response JSON");
        write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        )
        .expect("response head");
        stream.write_all(&body).expect("response body");
    });

    (
        Elasticsearch {
            enabled: true,
            host: "127.0.0.1".to_owned(),
            port,
            user: Some("elastic".to_owned()),
            password: Some("secret".to_owned()),
            ..Elasticsearch::default()
        },
        receiver,
    )
}

#[tokio::test]
async fn the_sources_select_what_rails_selects() {
    let Some(pool) = crate::support::db::pg().await else {
        eprintln!("skipping: PostgreSQL unavailable");
        return;
    };
    cleanup(&pool).await;
    seed(&pool).await;

    let document = document();
    let local_domain = document["local_domain"].as_str().expect("local domain");
    let excluded_ids: Vec<i64> = Vec::new();
    let excluded_domains = vec!["blocked.example".to_owned()];

    let base: Vec<i64> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "{} ORDER BY accounts.id",
        source::BASE_ACCOUNT_SCOPE
    )))
    .bind(VIEWER)
    .bind(&excluded_ids)
    .bind(&excluded_domains)
    .fetch_all(&pool)
    .await
    .expect("base scope runs");
    let base: Vec<i64> = base
        .into_iter()
        .filter(|id| *id > SEEDED && *id < SEEDED + 1_000_000)
        .collect();
    assert_eq!(base, ids(&document["base_scope"]), "base account scope");

    for row in document["setting"].as_array().expect("setting") {
        let setting = row["setting"].as_str().expect("setting");

        let parsed: Vec<Value> = setting_source::usernames_and_domains(setting, &[local_domain])
            .into_iter()
            .map(|(username, domain)| {
                Value::Array(vec![
                    Value::String(username),
                    domain.map_or(Value::Null, Value::String),
                ])
            })
            .collect();
        assert_eq!(
            Value::Array(parsed),
            row["parsed"],
            "parsed entries for {setting:?}"
        );

        let mut got: Vec<i64> = setting_source::get(
            &pool,
            VIEWER,
            &excluded_ids,
            &excluded_domains,
            Some(setting),
            &[local_domain],
            document["batch_size"].as_i64().expect("batch size"),
        )
        .await
        .expect("setting source runs")
        .into_iter()
        .map(|(id, _)| id)
        .filter(|id| *id > SEEDED && *id < SEEDED + 1_000_000)
        .collect();
        got.sort_unstable();
        assert_eq!(got, ids(&row["ids"]), "setting source for {setting:?}");
    }

    let friends: Vec<i64> = friends_of_friends_source::get(
        &pool,
        VIEWER,
        document["batch_size"].as_i64().expect("batch size"),
    )
    .await
    .expect("friends source runs")
    .into_iter()
    .map(|(id, _)| id)
    .filter(|id| *id > SEEDED && *id < SEEDED + 1_000_000)
    .collect();
    assert_eq!(friends, ids(&document["friends_of_friends"]));

    let global: Vec<i64> = global_source::get(
        &pool,
        VIEWER,
        &excluded_ids,
        &excluded_domains,
        "en",
        document["batch_size"].as_i64().expect("batch size"),
    )
    .await
    .expect("global source runs")
    .into_iter()
    .map(|(id, _)| id)
    .filter(|id| *id > SEEDED && *id < SEEDED + 1_000_000)
    .collect();
    assert_eq!(global, ids(&document["global"]));

    let search_ids = (1..=10).map(|offset| ACCOUNT_BASE + offset).collect();
    let (elasticsearch, request) = search_server(search_ids);
    let mut similar: Vec<i64> = similar_profiles_source::get(
        &pool,
        VIEWER,
        &excluded_ids,
        &excluded_domains,
        &elasticsearch,
        document["batch_size"].as_i64().expect("batch size"),
    )
    .await
    .expect("similar source runs")
    .into_iter()
    .map(|(id, _)| id)
    .collect();
    similar.sort_unstable();
    assert_eq!(similar, [ACCOUNT_BASE + 1, ACCOUNT_BASE + 7]);
    let request = request.recv().expect("search request recorded");
    assert!(request.starts_with("POST /accounts/_search HTTP/1.1\r\n"));
    assert!(request.contains("\r\nAuthorization: Basic ZWxhc3RpYzpzZWNyZXQ=\r\n"));
    let body: Value = serde_json::from_str(request.split("\r\n\r\n").nth(1).expect("request body"))
        .expect("request JSON");
    assert_eq!(body["size"], document["batch_size"]);
    assert_eq!(
        body["query"]["bool"]["must"]["function_score"]["query"]["bool"]["must_not"][0]["terms"]
            ["id"],
        serde_json::json!([ACCOUNT_BASE + 2, VIEWER])
    );

    cleanup(&pool).await;
}

#[test]
fn the_similar_query_and_chewy_initializer_match_ruby() {
    let document = document();
    let expected = &document["similar_query"];
    let index = expected["index"].as_str().expect("index");
    let recent = ids(&expected["recently_followed"]);
    let following = ids(&expected["following"]);
    assert_eq!(
        similar_profiles_source::query(index, &recent, &following, 40),
        expected["render"]["body"]
    );

    let prefixed = similar_profiles_source::query("tenant_accounts", &recent, &following, 40);
    assert!(
        prefixed["query"]["bool"]["must"]["function_score"]["query"]["bool"]["must"][0]
            ["more_like_this"]["like"]
            .as_array()
            .unwrap()
            .iter()
            .all(|entry| entry["_index"] == "tenant_accounts")
    );

    for case in document["chewy"].as_array().expect("chewy cases") {
        let env: Env = case["env"]
            .as_object()
            .expect("case env")
            .iter()
            .map(|(key, value)| {
                (
                    key.clone(),
                    value.as_str().expect("environment value").to_owned(),
                )
            })
            .collect();
        let config = Elasticsearch::resolve(&env, RailsEnv::Test);
        let settings = &case["settings"];
        assert_eq!(config.enabled, settings["enabled"].as_bool().unwrap());
        assert_eq!(
            format!("{}:{}", config.host, config.port),
            settings["host"].as_str().unwrap()
        );
        assert_eq!(config.prefix.as_deref(), settings["prefix"].as_str());
        assert_eq!(config.user.as_deref(), settings["user"].as_str());
        assert_eq!(config.password.as_deref(), settings["password"].as_str());
        assert_eq!(
            config.number_of_replicas,
            settings["index"]["number_of_replicas"].as_i64().unwrap()
        );
        assert_eq!(
            config.root_strategy,
            case["root_strategy"].as_str().unwrap()
        );
        let expected_ca = settings["transport_options"]["ssl"]["ca_file"].as_str();
        assert_eq!(
            config.ca_file.as_deref().and_then(std::path::Path::to_str),
            expected_ca
        );
        assert_eq!(
            case["request_strategy"].as_str().unwrap(),
            chewy::REQUEST_STRATEGY
        );
        assert_eq!(case["settings"]["journal"], chewy::JOURNAL);
        assert_eq!(
            case["use_after_commit_callbacks"].as_bool().unwrap(),
            chewy::USE_AFTER_COMMIT_CALLBACKS
        );
    }

    let production = Elasticsearch::resolve(&Env::new(), RailsEnv::Production);
    assert_eq!(production.root_strategy, chewy::PRODUCTION_ROOT_STRATEGY);
}

#[test]
fn the_constants_and_pure_helpers_match_ruby() {
    let document = document();

    assert_eq!(
        account_suggestions::BATCH_SIZE,
        document["batch_size"].as_i64().expect("batch size")
    );
    assert_eq!(
        source::DEFAULT_LIMIT,
        document["default_limit"].as_i64().expect("default limit")
    );
    assert_eq!(
        account_suggestions::cache_key(9_698_000_001),
        document["cache_key"].as_str().expect("cache key")
    );

    let keys = document["keys"].as_object().expect("keys");
    assert_eq!(setting_source::KEY, keys["setting"].as_str().unwrap());
    assert_eq!(
        friends_of_friends_source::KEY,
        keys["friends_of_friends"].as_str().unwrap()
    );
    assert_eq!(
        similar_profiles_source::KEY,
        keys["similar"].as_str().unwrap()
    );

    for (locale, expected) in document["content_locale"].as_object().expect("locales") {
        assert_eq!(
            global_source::content_locale(locale),
            expected.as_str().expect("locale"),
            "content locale for {locale}"
        );
    }

    assert!(!setting_source::is_enabled(None));
    assert!(!setting_source::is_enabled(Some("")));
    assert!(!setting_source::is_enabled(Some("   ")));
    assert!(setting_source::is_enabled(Some("a")));

    let entries = vec![
        (1, vec!["featured".to_owned()]),
        (2, vec!["global".to_owned()]),
        (1, vec!["friends_of_friends".to_owned()]),
    ];
    assert_eq!(
        account_suggestions::merge_sources(&entries),
        vec![
            (
                1,
                vec!["featured".to_owned(), "friends_of_friends".to_owned()]
            ),
            (2, vec!["global".to_owned()]),
        ],
        "one account collects every source that produced it"
    );

    let merged = account_suggestions::merge_sources(&entries);
    assert_eq!(account_suggestions::page(&merged, 1, 0).len(), 1);
    assert_eq!(account_suggestions::page(&merged, 10, 1).len(), 1);
    assert!(account_suggestions::page(&merged, 10, 9).is_empty());
}
