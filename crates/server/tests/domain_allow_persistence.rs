use mastodon::app::helpers::domain_control::domain_not_allowed_db;
use mastodon::config::MastodonConfig;
use mastodon::error::AppError;
use mastodon::models::domain_allow::{self, Error};
use mastodon::models::paginable;
use serde_json::Value;
use sqlx::PgPool;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/domain_allow.json")).expect("valid JSON")
}

async fn connect_redis() -> Option<redis::aio::ConnectionManager> {
    let url =
        std::env::var("TEST_REDIS_URL").unwrap_or_else(|_| "redis://127.0.0.1:6379".to_owned());
    let client = redis::Client::open(url).ok()?;
    match redis::aio::ConnectionManager::new(client).await {
        Ok(redis) => Some(redis),
        Err(_) => {
            eprintln!("skipping: Redis unavailable");
            None
        }
    }
}

fn error_symbol(error: Error) -> &'static str {
    match error {
        Error::DomainBlank => "blank",
        Error::DomainInvalid | Error::DomainUnparseable => "invalid",
        Error::DomainTaken => "taken",
    }
}

async fn reset(pool: &PgPool) {
    sqlx::query("DELETE FROM domain_allows")
        .execute(pool)
        .await
        .expect("clear domain_allows");
}

#[tokio::test]
async fn matches_rails_over_the_real_table() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    let Some(mut redis) = connect_redis().await else {
        return;
    };
    let fixture = fixture();
    reset(&pool).await;

    for case in fixture["stored"].as_array().unwrap() {
        let input = case["input"].as_str().unwrap();
        let outcome = domain_allow::create(&pool, &mut redis, input)
            .await
            .expect("create query");

        if case["saved"].as_bool().unwrap() {
            let record = outcome.unwrap_or_else(|e| panic!("{input:?} should save, got {e:?}"));
            assert_eq!(
                record.domain,
                case["domain"].as_str().unwrap(),
                "stored column for {input:?}"
            );
        } else {
            let error = outcome.expect_err(&format!("{input:?} must not save"));
            let expected: Vec<&str> = case["errors"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_str().unwrap())
                .collect();
            assert!(
                expected.contains(&error_symbol(error)),
                "{input:?}: port reported {error:?}, Rails reported {expected:?}"
            );
        }
    }

    for case in fixture["duplicates"].as_array().unwrap() {
        let input = case["input"].as_str().unwrap();
        assert!(
            !case["saved"].as_bool().unwrap(),
            "the fixture's second pass never saves"
        );
        let error = domain_allow::create(&pool, &mut redis, input)
            .await
            .expect("create query")
            .expect_err(&format!("{input:?} must not save twice"));
        let expected: Vec<&str> = case["errors"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        assert!(
            expected.contains(&error_symbol(error)),
            "{input:?}: port reported {error:?}, Rails reported {expected:?}"
        );
    }

    let mut crashes = 0;
    for case in fixture["lookups"].as_array().unwrap() {
        let input = case["input"].as_str();

        if let Some(class) = case["crash"].as_str() {
            assert_eq!(class, "Addressable::URI::InvalidURIError");
            let error = domain_allow::rule_for_db(&pool, input)
                .await
                .expect_err("must not be a silent miss");
            assert!(
                matches!(error, AppError::InvalidUri),
                "{input:?}: {error:?}"
            );
            crashes += 1;
            continue;
        }

        let rule = domain_allow::rule_for_db(&pool, input)
            .await
            .expect("rule_for query");
        assert_eq!(
            rule.as_ref().map(|r| r.domain.as_str()),
            case["rule_domain"].as_str(),
            "rule_for({input:?})"
        );
        assert_eq!(
            domain_allow::allowed_db(&pool, input)
                .await
                .expect("allowed query"),
            case["allowed"].as_bool().unwrap(),
            "allowed?({input:?})"
        );
    }
    assert_eq!(crashes, 1, "the unrescued path must be exercised");

    let mut domains = domain_allow::allowed_domains_db(&pool)
        .await
        .expect("allowed_domains query");
    domains.sort();
    let expected: Vec<String> = fixture["allowed_domains"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_owned())
        .collect();
    assert_eq!(domains, expected);

    let ids: Vec<i64> = sqlx::query_scalar("SELECT id FROM domain_allows ORDER BY id")
        .fetch_all(&pool)
        .await
        .expect("id list");
    let at = |index: &Value| -> Option<i64> {
        index
            .as_i64()
            .map(|i| ids[i.rem_euclid(ids.len() as i64) as usize])
    };
    for case in fixture["pagination"].as_array().unwrap() {
        let cursor = paginable::Cursor::new(
            at(&case["max_at"]),
            at(&case["since_at"]),
            at(&case["min_at"]),
        );
        let limit = case["limit"].as_i64().unwrap();
        let got: Vec<usize> = domain_allow::paginated_by_id(&pool, limit, cursor)
            .await
            .expect("pagination query")
            .iter()
            .map(|row| ids.iter().position(|&id| id == row.id).expect("known id"))
            .collect();
        let expected: Vec<usize> = case["positions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_u64().unwrap() as usize)
            .collect();
        assert_eq!(got, expected, "pagination for {}", case);
    }

    federation_gate(&pool, &mut redis).await;
    materializable_callback(&pool, &mut redis).await;

    reset(&pool).await;
}

async fn federation_gate(pool: &PgPool, redis: &mut redis::aio::ConnectionManager) {
    reset(pool).await;
    domain_allow::create(pool, redis, "allowed.example")
        .await
        .expect("create query")
        .expect("saves");

    let limited = MastodonConfig {
        limited_federation_mode: true,
        ..MastodonConfig::default()
    };
    let open = MastodonConfig::default();

    for (input, expected) in [
        ("allowed.example", false),
        ("https://allowed.example/path", false),
        ("sub.allowed.example", true),
        ("other.example", true),
        ("", false),
    ] {
        assert_eq!(
            domain_not_allowed_db(pool, &limited, input)
                .await
                .expect("gate query"),
            expected,
            "limited federation, {input:?}"
        );
    }

    for input in [
        "allowed.example",
        "other.example",
        "https://other.example/x",
    ] {
        assert!(
            !domain_not_allowed_db(pool, &open, input)
                .await
                .expect("gate query"),
            "open federation, {input:?}"
        );
    }

    let error = domain_not_allowed_db(pool, &limited, "has space.example")
        .await
        .expect_err("limited mode propagates");
    assert!(matches!(error, AppError::InvalidUri), "{error:?}");
    assert!(!domain_not_allowed_db(pool, &open, "has space.example")
        .await
        .expect("open mode rescues"));

    reset(pool).await;
}

async fn materializable_callback(pool: &PgPool, redis: &mut redis::aio::ConnectionManager) {
    use mastodon::models::concerns::domain_materializable as materializable;
    use redis::AsyncCommands;

    let key = "unique_subdomains_for:materializable.example";
    reset(pool).await;
    if materializable::refresh_instances_view(pool).await.is_err() {
        eprintln!("skipping: the instances view is not populated in this database");
        return;
    }
    let _: usize = redis.del(key).await.expect("del");

    assert!(
        !materializable::instance_exists(pool, "sub.materializable.example")
            .await
            .expect("exists query"),
        "the domain must start out unknown"
    );

    for domain in ["sub.materializable.example", "other.materializable.example"] {
        domain_allow::create(pool, redis, domain)
            .await
            .expect("create query")
            .expect("saves");
        assert!(
            materializable::instance_exists(pool, domain)
                .await
                .expect("exists query"),
            "{domain} should be in the refreshed view"
        );
    }

    let counted: usize = redis.pfcount(key).await.expect("pfcount");
    assert_eq!(counted, 2, "both subdomains counted under one key");
    let ttl: i64 = redis.ttl(key).await.expect("ttl");
    assert!(
        ttl > 0 && ttl <= 60,
        "the key carries the 1.minute TTL, got {ttl}"
    );

    let _: usize = redis.del(key).await.expect("del");
    reset(pool).await;
    let _ = materializable::refresh_instances_view(pool).await;
}
