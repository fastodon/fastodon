use std::time::Duration;

use chrono::{NaiveDate, Utc};
use mastodon::app::chewy::{
    accounts_index, importer, instances_index, public_statuses_index, statuses_index, tags_index,
    Index,
};
use mastodon::app::workers::scheduler::instance_refresh_scheduler;
use mastodon::config::chewy::Elasticsearch;
use mastodon::models::trends_history::History;
use mastodon::support::mastodon::cli::search as search_cli;
use redis::AsyncCommands;
use serde_json::Value;
use sqlx::postgres::PgPoolOptions;
use sqlx::PgPool;

fn document() -> Value {
    serde_json::from_str(include_str!("fixtures/chewy_indexes.json")).expect("fixture")
}

fn ids(value: &Value) -> Vec<i64> {
    value
        .as_array()
        .unwrap()
        .iter()
        .map(|id| id.as_i64().unwrap())
        .collect()
}

async fn persistence() -> Option<(PgPool, redis::aio::ConnectionManager)> {
    let database_url = std::env::var("TEST_DATABASE_URL")
        .unwrap_or_else(|_| "postgresql://localhost/mastodon_test".to_owned());
    let pool = PgPoolOptions::new()
        .acquire_timeout(Duration::from_secs(2))
        .connect(&database_url)
        .await
        .ok()?;
    let redis_url =
        std::env::var("TEST_REDIS_URL").unwrap_or_else(|_| "redis://127.0.0.1:6379".to_owned());
    let client = redis::Client::open(redis_url).ok()?;
    let redis = redis::aio::ConnectionManager::new(client).await.ok()?;
    Some((pool, redis))
}

async fn cleanup(pool: &PgPool, redis: &mut redis::aio::ConnectionManager, fixture: &Value) {
    let seed = &fixture["seed"];
    let account_ids = ids(&seed["account_ids"]);
    let user_ids = ids(&seed["user_ids"]);
    let tag_ids = ids(&seed["tag_ids"]);
    let status_ids = ids(&seed["status_ids"]);
    let media_ids = ids(&seed["media_ids"]);
    let _ = sqlx::query("DELETE FROM quotes WHERE id=$1")
        .bind(seed["quote_id"].as_i64().unwrap())
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM preview_cards_statuses WHERE status_id=ANY($1)")
        .bind(&status_ids)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM preview_cards WHERE id=$1")
        .bind(seed["preview_card_id"].as_i64().unwrap())
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM poll_votes WHERE id=$1")
        .bind(seed["poll_vote_id"].as_i64().unwrap())
        .execute(pool)
        .await;
    for table in ["mentions", "favourites", "bookmarks", "statuses_tags"] {
        let _ = sqlx::query(sqlx::AssertSqlSafe(format!(
            "DELETE FROM {table} WHERE status_id=ANY($1)"
        )))
        .bind(&status_ids)
        .execute(pool)
        .await;
    }
    let _ = sqlx::query("DELETE FROM media_attachments WHERE id=ANY($1)")
        .bind(&media_ids)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM polls WHERE id=$1")
        .bind(seed["poll_id"].as_i64().unwrap())
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM statuses WHERE id=ANY($1)")
        .bind(&status_ids)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM domain_blocks WHERE id=$1")
        .bind(seed["domain_block_id"].as_i64().unwrap())
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id=ANY($1)")
        .bind(&user_ids)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM account_stats WHERE account_id=ANY($1)")
        .bind(&account_ids)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id=ANY($1)")
        .bind(&account_ids)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM tags WHERE id=ANY($1)")
        .bind(&tag_ids)
        .execute(pool)
        .await;
    for id in tag_ids {
        for day in History::new("tags", id).days(Utc::now()) {
            let keys = vec![day.uses_key(), day.accounts_key()];
            let _: Result<usize, _> = redis.del(&keys).await;
        }
    }
}

async fn seed(pool: &PgPool, redis: &mut redis::aio::ConnectionManager, fixture: &Value) {
    let seed = &fixture["seed"];
    let account_ids = ids(&seed["account_ids"]);
    let user_ids = ids(&seed["user_ids"]);
    let tag_ids = ids(&seed["tag_ids"]);
    let domains = seed["domains"]
        .as_array()
        .unwrap()
        .iter()
        .map(|domain| domain.as_str().unwrap())
        .collect::<Vec<_>>();
    let created = NaiveDate::from_ymd_opt(2025, 1, 2)
        .unwrap()
        .and_hms_opt(3, 4, 5)
        .unwrap();
    for (id, username, domain, actor_type, suspended, moved_to, fields) in [
        (
            account_ids[0],
            "chewy-doc",
            Some(domains[0]),
            Some("Service"),
            false,
            None,
            serde_json::json!([{
                "name": "site",
                "value": "https://verified.example",
                "verified_at": "2025-01-02T03:04:05Z",
            }]),
        ),
        (
            account_ids[1],
            "chewy-suspended",
            Some(domains[1]),
            None,
            true,
            None,
            Value::Array(Vec::new()),
        ),
        (
            account_ids[2],
            "chewy-moved",
            Some(domains[2]),
            None,
            false,
            Some(account_ids[0]),
            Value::Array(Vec::new()),
        ),
        (
            account_ids[3],
            "chewy-local",
            None,
            None,
            false,
            None,
            Value::Array(Vec::new()),
        ),
        (
            account_ids[4],
            "chewy-unapproved",
            None,
            None,
            false,
            None,
            Value::Array(Vec::new()),
        ),
    ] {
        sqlx::query(
            "INSERT INTO accounts \
             (id,username,domain,uri,actor_type,display_name,note,fields,discoverable,indexable,\
              suspended_at,moved_to_account_id,created_at,updated_at) \
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,TRUE,TRUE,$9,$10,$11,$11)",
        )
        .bind(id)
        .bind(username)
        .bind(domain)
        .bind(domain.map(|domain| format!("https://{domain}/users/{username}")))
        .bind(actor_type)
        .bind(if id == account_ids[0] {
            "Chewy Doc"
        } else {
            ""
        })
        .bind(if id == account_ids[0] {
            "<p>Hello <strong>search</strong></p>"
        } else {
            ""
        })
        .bind(fields)
        .bind(suspended.then_some(Utc::now().naive_utc()))
        .bind(moved_to)
        .bind(created)
        .execute(pool)
        .await
        .unwrap();
    }
    sqlx::query(
        "INSERT INTO account_stats \
         (account_id,followers_count,following_count,statuses_count,last_status_at,created_at,updated_at) \
         VALUES ($1,12,3,4,'2025-02-03 04:05:06',now(),now())",
    )
    .bind(account_ids[0])
    .execute(pool)
    .await
    .unwrap();
    for (index, user_id) in user_ids.iter().enumerate() {
        sqlx::query(
            "INSERT INTO users \
             (id,account_id,email,approved,confirmed_at,created_at,updated_at) \
             VALUES ($1,$2,$3,$4,$5,now(),now())",
        )
        .bind(user_id)
        .bind(account_ids[index + 3])
        .bind(format!("chewy{user_id}@example.com"))
        .bind(index == 0)
        .bind((index == 0).then_some(Utc::now().naive_utc()))
        .execute(pool)
        .await
        .unwrap();
    }
    sqlx::query(
        "INSERT INTO tags \
         (id,name,display_name,reviewed_at,last_status_at,created_at,updated_at) \
         VALUES ($1,'chewydoc','ChewyDoc','2025-01-01','2025-02-03 04:05:06',$3,$3), \
                ($2,'chewyhidden',NULL,NULL,NULL,now(),now())",
    )
    .bind(tag_ids[0])
    .bind(tag_ids[1])
    .bind(created)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query("UPDATE tags SET listable=FALSE WHERE id=$1")
        .bind(tag_ids[1])
        .execute(pool)
        .await
        .unwrap();
    History::new("tags", tag_ids[0])
        .add(redis, account_ids[0], Utc::now())
        .await
        .unwrap();
    History::new("tags", tag_ids[0])
        .add(redis, account_ids[3], Utc::now())
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO domain_blocks (id,domain,severity,created_at,updated_at) \
         VALUES ($1,$2,0,now(),now())",
    )
    .bind(seed["domain_block_id"].as_i64().unwrap())
    .bind(domains[1])
    .execute(pool)
    .await
    .unwrap();
}

async fn seed_statuses(pool: &PgPool, fixture: &Value) {
    let seed = &fixture["seed"];
    let account_ids = ids(&seed["account_ids"]);
    let status_ids = ids(&seed["status_ids"]);
    let media_ids = ids(&seed["media_ids"]);
    let tag_ids = ids(&seed["tag_ids"]);
    let created = NaiveDate::from_ymd_opt(2025, 3, 4)
        .unwrap()
        .and_hms_opt(5, 6, 7)
        .unwrap();
    let statuses = [
        (
            status_ids[0],
            account_ids[0],
            0,
            false,
            Some("https://chewy-doc.example/statuses/1"),
            None,
            None,
            Some(seed["poll_id"].as_i64().unwrap()),
            Some(media_ids.iter().rev().copied().collect::<Vec<_>>()),
            true,
            true,
            "<p>Hello <strong>status</strong></p>",
            "Chewy warning",
        ),
        (
            status_ids[1],
            account_ids[0],
            0,
            false,
            Some("https://chewy-doc.example/statuses/2"),
            None,
            None,
            None,
            None,
            false,
            false,
            "Quoted status",
            "",
        ),
        (
            status_ids[2],
            account_ids[0],
            2,
            false,
            Some("https://chewy-doc.example/statuses/3"),
            None,
            None,
            None,
            None,
            false,
            false,
            "Private status",
            "",
        ),
        (
            status_ids[3],
            account_ids[3],
            0,
            true,
            None,
            Some(status_ids[0]),
            None,
            None,
            None,
            false,
            false,
            "",
            "",
        ),
        (
            status_ids[4],
            account_ids[0],
            0,
            false,
            Some("https://chewy-doc.example/statuses/5"),
            None,
            Some(created),
            None,
            None,
            false,
            false,
            "Deleted status",
            "",
        ),
        (
            status_ids[5],
            account_ids[2],
            0,
            false,
            Some("https://chewy-moved.example/statuses/6"),
            None,
            None,
            None,
            None,
            false,
            false,
            "Hidden account status",
            "",
        ),
    ];
    for (
        id,
        account_id,
        visibility,
        local,
        uri,
        reblog_of_id,
        deleted_at,
        poll_id,
        ordered_media_attachment_ids,
        sensitive,
        reply,
        text,
        spoiler_text,
    ) in statuses
    {
        sqlx::query(
            "INSERT INTO statuses \
             (id,account_id,text,spoiler_text,language,local,uri,visibility,sensitive,reply,\
              reblog_of_id,deleted_at,poll_id,ordered_media_attachment_ids,created_at,updated_at) \
             VALUES ($1,$2,$3,$4,'en',$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$14)",
        )
        .bind(id)
        .bind(account_id)
        .bind(text)
        .bind(spoiler_text)
        .bind(local)
        .bind(uri)
        .bind(visibility)
        .bind(sensitive)
        .bind(reply)
        .bind(reblog_of_id)
        .bind(deleted_at)
        .bind(poll_id)
        .bind(ordered_media_attachment_ids)
        .bind(created)
        .execute(pool)
        .await
        .unwrap();
    }
    sqlx::query("UPDATE accounts SET indexable=FALSE WHERE id=$1")
        .bind(account_ids[2])
        .execute(pool)
        .await
        .unwrap();
    for (index, media_id) in media_ids.iter().enumerate() {
        let descriptions = [
            None,
            Some("Animated description"),
            Some("Video description"),
            Some("Audio description"),
        ];
        sqlx::query(
            "INSERT INTO media_attachments \
             (id,account_id,status_id,type,description,remote_url,created_at,updated_at) \
             VALUES ($1,$2,$3,$4,$5,$6,$7,$7)",
        )
        .bind(media_id)
        .bind(account_ids[0])
        .bind(status_ids[0])
        .bind([0_i32, 1, 2, 4][index])
        .bind(descriptions[index])
        .bind(format!("https://chewy-doc.example/media/{media_id}"))
        .bind(created)
        .execute(pool)
        .await
        .unwrap();
    }
    sqlx::query(
        "INSERT INTO polls \
         (id,account_id,status_id,options,expires_at,created_at,updated_at) \
         VALUES ($1,$2,$3,$4,$5,$6,$6)",
    )
    .bind(seed["poll_id"].as_i64().unwrap())
    .bind(account_ids[0])
    .bind(status_ids[0])
    .bind(vec!["First choice", "Second choice"])
    .bind(created + chrono::Duration::days(1))
    .bind(created)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO preview_cards (id,url,type,created_at,updated_at) \
         VALUES ($1,'https://chewy-doc.example/video',2,$2,$2)",
    )
    .bind(seed["preview_card_id"].as_i64().unwrap())
    .bind(created)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO preview_cards_statuses (status_id,preview_card_id) VALUES ($1,$2)")
        .bind(status_ids[0])
        .bind(seed["preview_card_id"].as_i64().unwrap())
        .execute(pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO quotes \
         (id,account_id,status_id,quoted_account_id,quoted_status_id,created_at,updated_at) \
         VALUES ($1,$2,$3,$2,$4,$5,$5)",
    )
    .bind(seed["quote_id"].as_i64().unwrap())
    .bind(account_ids[0])
    .bind(status_ids[0])
    .bind(status_ids[1])
    .bind(created)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO mentions (account_id,status_id,created_at,updated_at) VALUES ($1,$2,$3,$3)",
    )
    .bind(account_ids[3])
    .bind(status_ids[0])
    .bind(created)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO favourites (account_id,status_id,created_at,updated_at) VALUES ($1,$2,$3,$3)",
    )
    .bind(account_ids[4])
    .bind(status_ids[0])
    .bind(created)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO bookmarks (account_id,status_id,created_at,updated_at) VALUES ($1,$2,$3,$3)",
    )
    .bind(account_ids[3])
    .bind(status_ids[0])
    .bind(created)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO poll_votes (id,account_id,poll_id,choice,created_at,updated_at) \
         VALUES ($1,$2,$3,0,$4,$4)",
    )
    .bind(seed["poll_vote_id"].as_i64().unwrap())
    .bind(account_ids[4])
    .bind(seed["poll_id"].as_i64().unwrap())
    .bind(created)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO statuses_tags (status_id,tag_id) VALUES ($1,$2)")
        .bind(status_ids[0])
        .bind(tag_ids[0])
        .execute(pool)
        .await
        .unwrap();
}

#[tokio::test]
async fn account_instance_and_tag_documents_match_rails() {
    let Some((pool, mut redis)) = persistence().await else {
        eprintln!("skipping: persistence unavailable");
        return;
    };
    let fixture = document();
    cleanup(&pool, &mut redis, &fixture).await;
    seed(&pool, &mut redis, &fixture).await;
    sqlx::query("REFRESH MATERIALIZED VIEW instances")
        .execute(&pool)
        .await
        .unwrap();
    let seed = &fixture["seed"];
    let account_ids = ids(&seed["account_ids"]);
    let tag_ids = ids(&seed["tag_ids"]);
    assert_eq!(
        accounts_index::scope(&pool, Some(&account_ids))
            .await
            .unwrap()
            .iter()
            .map(|account| account.id)
            .collect::<Vec<_>>(),
        ids(&fixture["scopes"]["accounts"])
    );
    let domains = seed["domains"]
        .as_array()
        .unwrap()
        .iter()
        .map(|domain| domain.as_str().unwrap())
        .collect::<Vec<_>>();
    let mut instance_domains = instances_index::scope(&pool)
        .await
        .unwrap()
        .into_iter()
        .filter(|instance| domains.contains(&instance.domain.as_str()))
        .map(|instance| instance.domain)
        .collect::<Vec<_>>();
    instance_domains.sort();
    assert_eq!(
        instance_domains,
        fixture["scopes"]["instances"]
            .as_array()
            .unwrap()
            .iter()
            .map(|domain| domain.as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    );
    assert_eq!(
        tags_index::scope(&pool, Some(&tag_ids))
            .await
            .unwrap()
            .iter()
            .map(|tag| tag.id)
            .collect::<Vec<_>>(),
        ids(&fixture["scopes"]["tags"])
    );
    let account = mastodon::models::account::find(&pool, account_ids[0])
        .await
        .unwrap();
    assert_eq!(
        accounts_index::document(&pool, &account).await.unwrap(),
        fixture["documents"]["accounts"]
    );
    let instance = mastodon::models::instance::Instance::find(&pool, domains[0])
        .await
        .unwrap();
    assert_eq!(
        instances_index::document(&instance),
        fixture["documents"]["instances"]
    );
    let tag = mastodon::models::tag::TagRow::find(&pool, tag_ids[0])
        .await
        .unwrap();
    assert_eq!(
        tags_index::document(&mut redis, &tag, Utc::now())
            .await
            .unwrap(),
        fixture["documents"]["tags"]
    );
    cleanup(&pool, &mut redis, &fixture).await;
}

#[tokio::test]
async fn status_documents_and_scopes_match_rails() {
    let Some((pool, mut redis)) = persistence().await else {
        eprintln!("skipping: persistence unavailable");
        return;
    };
    let fixture = document();
    cleanup(&pool, &mut redis, &fixture).await;
    seed(&pool, &mut redis, &fixture).await;
    seed_statuses(&pool, &fixture).await;
    let status_ids = ids(&fixture["seed"]["status_ids"]);
    assert_eq!(
        public_statuses_index::scope(&pool, Some(&status_ids))
            .await
            .unwrap()
            .iter()
            .map(|status| status.id)
            .collect::<Vec<_>>(),
        ids(&fixture["scopes"]["public_statuses"])
    );
    assert_eq!(
        statuses_index::scope(&pool, Some(&status_ids))
            .await
            .unwrap()
            .iter()
            .map(|status| status.id)
            .collect::<Vec<_>>(),
        ids(&fixture["scopes"]["statuses"])
    );
    let status = mastodon::models::status::StatusRow::find(&pool, status_ids[0])
        .await
        .unwrap();
    assert_eq!(
        public_statuses_index::document(&pool, &status)
            .await
            .unwrap(),
        fixture["documents"]["public_status"]
    );
    assert_eq!(
        statuses_index::document(&pool, &status).await.unwrap(),
        Some(fixture["documents"]["private_status"].clone())
    );
    let elasticsearch = Elasticsearch {
        prefix: Some("tenant".to_owned()),
        ..Elasticsearch::default()
    };
    let requested = [status_ids[0], status_ids[2], 9_699_599_999];
    let (operations, outcome) = importer::id_operations(
        &pool,
        &mut redis,
        &elasticsearch,
        Index::PublicStatuses,
        &requested,
        Utc::now(),
    )
    .await
    .unwrap();
    assert_eq!(
        outcome,
        importer::Outcome {
            indexed: 1,
            deleted: 2
        }
    );
    assert_eq!(operations.len(), 4);
    assert_eq!(operations[0]["index"]["_index"], "tenant_public_statuses");
    assert_eq!(operations[0]["index"]["_id"], status_ids[0]);
    assert_eq!(operations[1], fixture["documents"]["public_status"]);
    assert_eq!(operations[2]["delete"]["_id"], status_ids[2]);
    assert_eq!(operations[3]["delete"]["_id"], requested[2]);
    let (operations, outcome) = importer::id_operations(
        &pool,
        &mut redis,
        &elasticsearch,
        Index::Statuses,
        &[status_ids[0], status_ids[1]],
        Utc::now(),
    )
    .await
    .unwrap();
    assert_eq!(
        outcome,
        importer::Outcome {
            indexed: 1,
            deleted: 1
        }
    );
    assert_eq!(operations[2]["delete"]["_id"], status_ids[1]);
    cleanup(&pool, &mut redis, &fixture).await;
}

#[tokio::test]
async fn private_status_import_uses_all_five_rails_sources() {
    let Some((pool, mut redis)) = persistence().await else {
        eprintln!("skipping: persistence unavailable");
        return;
    };
    let fixture = document();
    cleanup(&pool, &mut redis, &fixture).await;
    seed(&pool, &mut redis, &fixture).await;
    seed_statuses(&pool, &fixture).await;
    let (port, requests) =
        crate::support::elasticsearch::request_server(vec![br#"{"errors":false}"#; 5]);
    let elasticsearch = Elasticsearch {
        enabled: true,
        host: "http://127.0.0.1".to_owned(),
        port,
        prefix: Some("tenant".to_owned()),
        ..Elasticsearch::default()
    };

    let outcome = importer::import_all(
        &pool,
        &mut redis,
        &elasticsearch,
        Index::Statuses,
        100,
        Utc::now(),
    )
    .await
    .unwrap();
    assert_eq!(
        outcome,
        importer::Outcome {
            indexed: 5,
            deleted: 0
        }
    );
    let status_id = ids(&fixture["seed"]["status_ids"])[0];
    for request in (0..5).map(|_| requests.recv().unwrap()) {
        assert!(request.starts_with("POST /_bulk HTTP/1.1\r\n"));
        let body = request.split("\r\n\r\n").nth(1).unwrap();
        let mut lines = body.lines();
        let operation: Value = serde_json::from_str(lines.next().unwrap()).unwrap();
        assert_eq!(operation["index"]["_index"], "tenant_statuses");
        assert_eq!(operation["index"]["_id"], status_id);
        assert!(lines.next().is_some());
        assert!(lines.next().is_none());
    }
    cleanup(&pool, &mut redis, &fixture).await;
}

#[tokio::test]
async fn importer_cleanup_deletes_only_stale_documents() {
    let Some((pool, mut redis)) = persistence().await else {
        eprintln!("skipping: persistence unavailable");
        return;
    };
    let fixture = document();
    cleanup(&pool, &mut redis, &fixture).await;
    seed(&pool, &mut redis, &fixture).await;
    let existing = ids(&fixture["seed"]["account_ids"])[0];
    let stale = 9_699_599_992_i64;
    let initial = format!(
        "{{\"_scroll_id\":\"first\",\"hits\":{{\"hits\":[{{\"_id\":\"{existing}\"}},{{\"_id\":\"{stale}\"}}]}}}}"
    );
    let initial: &'static [u8] = Box::leak(initial.into_bytes().into_boxed_slice());
    let (port, requests) = crate::support::elasticsearch::request_server(vec![
        initial,
        br#"{"_scroll_id":"second","hits":{"hits":[]}}"#,
        br#"{"succeeded":true}"#,
        br#"{"errors":false,"items":[]}"#,
    ]);
    let elasticsearch = Elasticsearch {
        enabled: true,
        host: "http://127.0.0.1".to_owned(),
        port,
        prefix: Some("tenant".to_owned()),
        ..Elasticsearch::default()
    };

    assert_eq!(
        importer::clean_up(&pool, &elasticsearch, Index::Accounts, 100)
            .await
            .unwrap(),
        importer::Outcome {
            indexed: 0,
            deleted: 1
        }
    );
    let requests = (0..4).map(|_| requests.recv().unwrap()).collect::<Vec<_>>();
    assert!(requests[2].starts_with("DELETE /_search/scroll HTTP/1.1\r\n"));
    assert!(requests[3].starts_with("POST /_bulk HTTP/1.1\r\n"));
    assert!(requests[3].ends_with(&format!(
        "{{\"delete\":{{\"_index\":\"tenant_accounts\",\"_id\":{stale}}}}}\n"
    )));
    cleanup(&pool, &mut redis, &fixture).await;
}

#[tokio::test]
async fn instance_refresh_scheduler_refreshes_and_synchronizes_domains() {
    let Some((pool, mut redis)) = persistence().await else {
        eprintln!("skipping: persistence unavailable");
        return;
    };
    let fixture = document();
    cleanup(&pool, &mut redis, &fixture).await;
    mastodon::models::instance::Instance::refresh(&pool)
        .await
        .unwrap();
    seed(&pool, &mut redis, &fixture).await;
    let expected = fixture["seed"]["domains"][0].as_str().unwrap();
    assert!(mastodon::models::instance::Instance::find(&pool, expected)
        .await
        .is_err());
    let (port, requests) = crate::support::elasticsearch::request_server(vec![
        br#"{"_scroll_id":"first","hits":{"hits":[]}}"#,
        br#"{"succeeded":true}"#,
        br#"{"errors":false,"items":[]}"#,
    ]);
    let elasticsearch = Elasticsearch {
        enabled: true,
        host: "http://127.0.0.1".to_owned(),
        port,
        prefix: Some("tenant".to_owned()),
        ..Elasticsearch::default()
    };

    let outcome = instance_refresh_scheduler::perform(&pool, &elasticsearch)
        .await
        .unwrap();
    assert!(outcome.indexed > 0);
    assert_eq!(outcome.deleted, 0);
    let requests = (0..3).map(|_| requests.recv().unwrap()).collect::<Vec<_>>();
    assert!(requests[0].starts_with("POST /tenant_instances/_search?scroll=1m HTTP/1.1\r\n"));
    assert!(requests[1].starts_with("DELETE /_search/scroll HTTP/1.1\r\n"));
    let body = requests[2].split("\r\n\r\n").nth(1).unwrap();
    let lines = body.lines().collect::<Vec<_>>();
    assert!(lines.as_chunks::<2>().0.iter().any(|pair| {
        let operation: Value = serde_json::from_str(pair[0]).unwrap();
        let document: Value = serde_json::from_str(pair[1]).unwrap();
        operation["index"]["_index"] == "tenant_instances"
            && operation["index"]["_id"] == expected
            && document["domain"] == expected
    }));
    cleanup(&pool, &mut redis, &fixture).await;
    mastodon::models::instance::Instance::refresh(&pool)
        .await
        .unwrap();
}

#[tokio::test]
async fn search_deploy_rebuilds_and_locks_changed_index_specification() {
    let Some((pool, mut redis)) = persistence().await else {
        eprintln!("skipping: persistence unavailable");
        return;
    };
    assert!(matches!(
        search_cli::validate(&search_cli::Options {
            concurrency: -100,
            ..Default::default()
        }),
        Err(search_cli::Error::InvalidConcurrency)
    ));
    assert!(matches!(
        search_cli::validate(&search_cli::Options {
            batch_size: -100_000,
            ..Default::default()
        }),
        Err(search_cli::Error::InvalidBatchSize)
    ));
    assert!(
        search_cli::Error::Elasticsearch(mastodon::config::chewy::Error::Status {
            status: 500,
            body: "failure".to_owned()
        })
        .user_message()
        .contains("issue connecting to the search server")
    );
    let (port, requests) = crate::support::elasticsearch::request_server(vec![
        br#"{"hits":{"hits":[]}}"#,
        br#"{"acknowledged":true}"#,
        br#"{"acknowledged":true}"#,
        br#"{"acknowledged":true}"#,
        br#"{"result":"created"}"#,
        br#"{"acknowledged":true}"#,
        br#"{"acknowledged":true}"#,
    ]);
    let elasticsearch = Elasticsearch {
        enabled: true,
        host: "http://127.0.0.1".to_owned(),
        port,
        prefix: Some("tenant".to_owned()),
        ..Elasticsearch::default()
    };
    let options = search_cli::Options {
        only: Some(vec![Index::Accounts]),
        import: false,
        clean: false,
        ..Default::default()
    };

    let summary = search_cli::deploy(&pool, &mut redis, &elasticsearch, &options, Utc::now())
        .await
        .unwrap();
    assert_eq!(summary.indexes_rebuilt, 1);
    assert_eq!(summary.mappings_updated, 0);
    let requests = (0..7).map(|_| requests.recv().unwrap()).collect::<Vec<_>>();
    for (request, method, path) in [
        (&requests[0], "POST", "/tenant_chewy_specifications/_search"),
        (&requests[1], "DELETE", "/tenant_accounts"),
        (&requests[2], "PUT", "/tenant_accounts"),
        (&requests[3], "PUT", "/tenant_chewy_specifications"),
        (
            &requests[4],
            "PUT",
            "/tenant_chewy_specifications/_doc/accounts?refresh=true",
        ),
        (&requests[5], "PUT", "/tenant_accounts/_settings"),
        (&requests[6], "PUT", "/tenant_accounts/_settings"),
    ] {
        assert!(request.starts_with(&format!("{method} {path} HTTP/1.1\r\n")));
    }
    let locked: Value =
        serde_json::from_str(requests[4].split("\r\n\r\n").nth(1).unwrap()).unwrap();
    let specification: Value = serde_json::from_slice(&mastodon::vendor::base64::decode64(
        locked["specification"].as_str().unwrap(),
    ))
    .unwrap();
    assert_eq!(
        specification,
        Index::Accounts.specification(Default::default())
    );
    assert!(requests[5].ends_with("{\"index\":{\"refresh_interval\":-1}}"));
    assert!(requests[6].ends_with("{\"index\":{\"refresh_interval\":\"30s\"}}"));

    let current = Index::Accounts.specification(Default::default());
    let encoded = mastodon::vendor::base64::strict_encode64(
        serde_json::to_string(&current).unwrap().as_bytes(),
    );
    let response = format!(
        "{{\"hits\":{{\"hits\":[{{\"_source\":{{\"specification\":{}}}}}]}}}}",
        serde_json::to_string(&encoded).unwrap()
    );
    let response: &'static [u8] = Box::leak(response.into_bytes().into_boxed_slice());
    let (port, requests) = crate::support::elasticsearch::request_server(vec![
        response,
        br#"{"acknowledged":true}"#,
        br#"{"acknowledged":true}"#,
    ]);
    let unchanged = Elasticsearch {
        port,
        ..elasticsearch
    };
    let summary = search_cli::deploy(&pool, &mut redis, &unchanged, &options, Utc::now())
        .await
        .unwrap();
    assert_eq!(summary.indexes_rebuilt, 0);
    let requests = (0..3).map(|_| requests.recv().unwrap()).collect::<Vec<_>>();
    assert!(requests[0].starts_with("POST /tenant_chewy_specifications/_search HTTP/1.1\r\n"));
    assert!(requests[1].starts_with("PUT /tenant_accounts/_settings HTTP/1.1\r\n"));
    assert!(requests[2].starts_with("PUT /tenant_accounts/_settings HTTP/1.1\r\n"));
}

#[tokio::test]
async fn search_deploy_resets_stash_and_updates_only_changed_mapping() {
    let Some((pool, mut redis)) = persistence().await else {
        eprintln!("skipping: persistence unavailable");
        return;
    };
    let (port, requests) = crate::support::elasticsearch::request_server(vec![
        br#"{"acknowledged":true}"#,
        br#"{"hits":{"hits":[]}}"#,
        br#"{"acknowledged":true}"#,
        br#"{"acknowledged":true}"#,
        br#"{"acknowledged":true}"#,
        br#"{"acknowledged":true}"#,
        br#"{"acknowledged":true}"#,
        br#"{"result":"created"}"#,
    ]);
    let elasticsearch = Elasticsearch {
        enabled: true,
        host: "http://127.0.0.1".to_owned(),
        port,
        prefix: Some("tenant".to_owned()),
        ..Elasticsearch::default()
    };
    let options = search_cli::Options {
        only: Some(vec![Index::Accounts]),
        reset_chewy: true,
        only_mapping: true,
        ..Default::default()
    };

    let summary = search_cli::deploy(&pool, &mut redis, &elasticsearch, &options, Utc::now())
        .await
        .unwrap();
    assert_eq!(summary.mappings_updated, 1);
    assert_eq!(summary.indexes_rebuilt, 0);
    let requests = (0..8).map(|_| requests.recv().unwrap()).collect::<Vec<_>>();
    for (request, method, path) in [
        (&requests[0], "DELETE", "/tenant_chewy_specifications"),
        (&requests[1], "POST", "/tenant_chewy_specifications/_search"),
        (&requests[2], "POST", "/tenant_accounts/_close"),
        (&requests[3], "PUT", "/tenant_accounts/_settings"),
        (&requests[4], "PUT", "/tenant_accounts/_mapping"),
        (&requests[5], "POST", "/tenant_accounts/_open"),
        (&requests[6], "PUT", "/tenant_chewy_specifications"),
        (
            &requests[7],
            "PUT",
            "/tenant_chewy_specifications/_doc/accounts?refresh=true",
        ),
    ] {
        assert!(request.starts_with(&format!("{method} {path} HTTP/1.1\r\n")));
    }
}
