use std::collections::{HashMap, HashSet};

use chrono::{DateTime, TimeZone, Utc};
use mastodon::app::lib::antispam::{
    account_recent, reply_to_account_id, Antispam, Error, Mention, PreflightStatus, ThreadRef,
    ACCOUNT_AGE_EXEMPTION_SECS, ALL_TIME_SPAMMY_TEXTS_KEY, REPORT_COMMENT, SPAMMY_TEXTS_KEY,
};
use mastodon::config::Routes;
use mastodon::models::account;
use mastodon::models::report::Category;
use redis::AsyncCommands;
use serde_json::Value;
use sqlx::PgPool;

const AUTHOR: i64 = 9_620_401;
const FOLLOWER: i64 = 9_620_402;
const STRANGER: i64 = 9_620_403;
const BYSTANDER: i64 = 9_620_404;

const REDIS_URL_DEFAULT: &str = "redis://127.0.0.1:6379/14";

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/antispam_preflight.json")).expect("valid JSON")
}

fn role_id(role: &str) -> i64 {
    match role {
        "author" => AUTHOR,
        "follower" => FOLLOWER,
        "stranger" => STRANGER,
        "bystander" => BYSTANDER,
        other => panic!("unknown role {other}"),
    }
}

async fn connect() -> Option<(PgPool, redis::aio::ConnectionManager)> {
    Some((
        crate::support::db::pg().await?,
        crate::support::db::redis_from("TEST_ANTISPAM_REDIS_URL", REDIS_URL_DEFAULT).await?,
    ))
}

async fn seed(pool: &PgPool) {
    cleanup(pool).await;
    for (id, role) in [
        (AUTHOR, "author"),
        (FOLLOWER, "follower"),
        (STRANGER, "stranger"),
        (BYSTANDER, "bystander"),
    ] {
        sqlx::query(
            "INSERT INTO accounts (id, username, created_at, updated_at) \
             VALUES ($1, $2, now(), now())",
        )
        .bind(id)
        .bind(format!("antispam-preflight-{role}"))
        .execute(pool)
        .await
        .unwrap();
    }
    sqlx::query(
        "INSERT INTO follows (account_id, target_account_id, created_at, updated_at) \
         VALUES ($1, $2, now(), now())",
    )
    .bind(FOLLOWER)
    .bind(AUTHOR)
    .execute(pool)
    .await
    .unwrap();
}

async fn cleanup(pool: &PgPool) {
    let ids = vec![AUTHOR, FOLLOWER, STRANGER, BYSTANDER];
    let _ = sqlx::query(
        "DELETE FROM follows WHERE account_id = ANY($1) OR target_account_id = ANY($1)",
    )
    .bind(&ids)
    .execute(pool)
    .await;
    let _ = sqlx::query("DELETE FROM reports WHERE target_account_id = ANY($1)")
        .bind(&ids)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id = ANY($1)")
        .bind(&ids)
        .execute(pool)
        .await;
}

fn thread_ref(spec: &Value) -> Option<ThreadRef> {
    let spec = spec.as_object()?;
    Some(ThreadRef {
        account_id: role_id(spec["account"].as_str().unwrap()),
        is_reply: spec["reply"].as_bool().unwrap(),
        in_reply_to_account_id: spec
            .get("in_reply_to_account")
            .and_then(Value::as_str)
            .map(role_id),
        reblog: None,
    })
}

fn mention_set(spec: &Value) -> Vec<Mention> {
    spec.as_array()
        .unwrap()
        .iter()
        .map(|mention| Mention {
            account_id: role_id(mention["account"].as_str().unwrap()),
            silent: mention["silent"].as_bool().unwrap(),
        })
        .collect()
}

fn now() -> DateTime<Utc> {
    Utc.timestamp_opt(1_700_000_000, 0).unwrap()
}

fn account_created_at(recent: bool) -> DateTime<Utc> {
    let offset = if recent { 86_400 } else { 14 * 86_400 };
    Utc.timestamp_opt(now().timestamp() - offset, 0).unwrap()
}

#[tokio::test]
async fn antispam_matches_ruby() {
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    seed(&pool).await;
    let fixture = fixture();

    preflight_decisions_match_ruby(&pool, &mut redis, &fixture).await;
    silently_drop_and_report_match_ruby(&pool, &mut redis, &fixture).await;

    cleanup(&pool).await;
}

async fn preflight_decisions_match_ruby(
    pool: &PgPool,
    redis: &mut redis::aio::ConnectionManager,
    fixture: &Value,
) {
    assert_eq!(
        fixture["account_age_exemption_seconds"].as_i64().unwrap(),
        ACCOUNT_AGE_EXEMPTION_SECS
    );
    assert!(account_recent(
        account_created_at(true).timestamp(),
        now().timestamp()
    ));
    assert!(!account_recent(
        account_created_at(false).timestamp(),
        now().timestamp()
    ));

    let _: () = redis
        .del(&[ALL_TIME_SPAMMY_TEXTS_KEY, SPAMMY_TEXTS_KEY])
        .await
        .unwrap();
    for (key, set) in [
        (ALL_TIME_SPAMMY_TEXTS_KEY, "all_time"),
        (SPAMMY_TEXTS_KEY, "recent"),
    ] {
        let members: Vec<String> = fixture["spammy_texts"][set]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value.as_str().unwrap().to_owned())
            .collect();
        let _: () = redis.sadd(key, &members).await.unwrap();
    }

    let texts: HashMap<&str, &str> = fixture["texts"]
        .as_object()
        .unwrap()
        .iter()
        .map(|(key, value)| (key.as_str(), value.as_str().unwrap()))
        .collect();

    let rows = fixture["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 160);

    let mut deviating: Vec<(String, String, String, bool)> = Vec::new();

    for row in rows {
        let text_key = row["text"].as_str().unwrap();
        let thread_key = row["thread"].as_str().unwrap();
        let mentions_key = row["mentions"].as_str().unwrap();
        let recent_account = row["account_recent"].as_bool().unwrap();
        let label = format!("{text_key}/{thread_key}/{mentions_key}/recent={recent_account}");

        assert!(
            row["in_reply_to_account_id"].is_null(),
            "upstream in_reply_to_account_id is no longer nil at {label} — CLAUDE.md D44 may be fixed upstream"
        );
        let upstream_roles: Vec<Option<&str>> = row["follow_probe_roles"]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value.as_str())
            .collect();
        assert_eq!(upstream_roles.first(), Some(&None), "at {label}");

        let mentions = mention_set(&fixture["mention_sets"][mentions_key]);
        let status = PreflightStatus {
            text: texts[text_key].to_owned(),
            account_id: AUTHOR,
            account_created_at: Some(account_created_at(recent_account)),
            thread: thread_ref(&fixture["threads"][thread_key]),
            mentions: mentions.clone(),
            ..Default::default()
        };
        let antispam = Antispam::new(status.clone());

        assert_eq!(
            antispam.all_time_suspicious(redis).await.unwrap(),
            row["all_time_suspicious"].as_bool().unwrap(),
            "all_time_suspicious? at {label}"
        );
        assert_eq!(
            antispam.recent_suspicious(redis, now()).await.unwrap(),
            row["recent_suspicious"].as_bool().unwrap(),
            "recent_suspicious? at {label}"
        );

        let mut port_ids: Vec<i64> = Vec::new();
        port_ids.extend(reply_to_account_id(&status));
        port_ids.extend(mentions.iter().map(|mention| mention.account_id));
        let seen: HashSet<i64> = port_ids.iter().copied().collect();
        let expected_port = !seen.contains(&FOLLOWER);

        let port = antispam.suspicious_reply_or_mention(pool).await.unwrap();
        assert_eq!(
            port, expected_port,
            "suspicious_reply_or_mention? at {label}"
        );

        let upstream = row["suspicious_reply_or_mention"].as_bool().unwrap();
        let upstream_has_follower = upstream_roles.contains(&Some("follower"));
        assert_eq!(
            upstream, !upstream_has_follower,
            "upstream shape at {label}"
        );

        let port_spam = antispam.considered_spam(pool, redis, now()).await.unwrap();
        let upstream_spam = row["considered_spam"].as_bool().unwrap();
        assert_eq!(
            port_spam,
            (row["all_time_suspicious"].as_bool().unwrap()
                || row["recent_suspicious"].as_bool().unwrap())
                && port,
            "considered_spam? composition at {label}"
        );

        if port != upstream {
            assert_eq!(
                reply_to_account_id(&status),
                Some(FOLLOWER),
                "unexpected deviation at {label}"
            );
            assert!(!upstream_has_follower, "unexpected deviation at {label}");
            assert!(!port, "the port is the permissive side at {label}");
            deviating.push((
                text_key.to_owned(),
                thread_key.to_owned(),
                mentions_key.to_owned(),
                port_spam != upstream_spam,
            ));
        }
    }

    assert!(
        !deviating.is_empty(),
        "CLAUDE.md D44 corpus no longer exercises the fix"
    );
    assert!(
        deviating.iter().any(|(.., changes_spam)| *changes_spam),
        "CLAUDE.md D44 never changes considered_spam? — the corpus lost its teeth"
    );

    let _: () = redis
        .del(&[ALL_TIME_SPAMMY_TEXTS_KEY, SPAMMY_TEXTS_KEY])
        .await
        .unwrap();
}

async fn silently_drop_and_report_match_ruby(
    pool: &PgPool,
    redis: &mut redis::aio::ConnectionManager,
    fixture: &Value,
) {
    let expected = &fixture["report"];

    let _: () = redis.del(ALL_TIME_SPAMMY_TEXTS_KEY).await.unwrap();
    let needle = fixture["spammy_texts"]["all_time"][0].as_str().unwrap();
    let _: () = redis.sadd(ALL_TIME_SPAMMY_TEXTS_KEY, needle).await.unwrap();

    let routes = Routes::new("host.example", true);
    let representative = account::representative(pool).await.unwrap();
    let _ = sqlx::query("DELETE FROM reports WHERE account_id = $1 AND target_account_id = $2")
        .bind(representative.id)
        .bind(AUTHOR)
        .execute(pool)
        .await;

    let spam_text = fixture["texts"]["all_time_hit"].as_str().unwrap();
    let status = PreflightStatus {
        text: spam_text.to_owned(),
        account_id: AUTHOR,
        account_created_at: Some(account_created_at(true)),
        thread: Some(ThreadRef {
            account_id: STRANGER,
            is_reply: false,
            in_reply_to_account_id: None,
            reblog: None,
        }),
        mentions: mention_set(&fixture["active_mention_set"]),
        ..Default::default()
    };

    let error = Antispam::new(status)
        .local_preflight_check(pool, redis, &routes, now())
        .await
        .expect_err("a matching post must be dropped");
    let Error::SilentlyDrop(dummy) = error else {
        panic!("expected SilentlyDrop");
    };

    let drop_spec = &fixture["silently_drop"];
    let dropped = dummy.status();
    assert_eq!(dropped.id.is_some(), drop_spec["has_id"].as_bool().unwrap());
    assert_eq!(dropped.destroyed, drop_spec["destroyed"].as_bool().unwrap());
    assert!(!drop_spec["persisted"].as_bool().unwrap());
    assert_eq!(dropped.created_at, Some(now()));
    assert!(drop_spec["id_recovers_created_at"].as_bool().unwrap());
    assert_eq!(
        mastodon::support::snowflake::to_time_seconds(dropped.id.unwrap()),
        now().timestamp()
    );
    let (persisted,): (bool,) =
        sqlx::query_as("SELECT EXISTS(SELECT 1 FROM statuses WHERE id = $1)")
            .bind(dropped.id.unwrap())
            .fetch_one(pool)
            .await
            .unwrap();
    assert!(!persisted);

    let expected_active: Vec<i64> = fixture["active_mentions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|role| role_id(role.as_str().unwrap()))
        .collect();
    assert_eq!(
        dummy
            .active_mentions()
            .iter()
            .map(|m| m.account_id)
            .collect::<Vec<_>>(),
        expected_active
    );

    let row: (i32, String, Vec<i64>, Option<Vec<i64>>, Option<String>) = sqlx::query_as(
        "SELECT category, comment, status_ids, rule_ids, uri FROM reports \
         WHERE account_id = $1 AND target_account_id = $2",
    )
    .bind(representative.id)
    .bind(AUTHOR)
    .fetch_one(pool)
    .await
    .unwrap();
    assert_eq!(
        Category::from_value(row.0 as i64).unwrap().name(),
        expected["category"].as_str().unwrap()
    );
    assert_eq!(row.1, expected["comment"].as_str().unwrap());
    assert_eq!(row.1, REPORT_COMMENT);
    assert!(row.2.is_empty());
    assert!(row.3.is_none());
    let uri = row.4.unwrap();
    assert_eq!(
        uri.rsplit_once('/').unwrap().0,
        routes.root_url().trim_end_matches('/'),
        "the generated uri must be root_url + uuid, as upstream's URI.join yields"
    );
    assert!(expected["uri_prefix"].as_str().unwrap().ends_with('/'));
    assert!(!expected["uri_prefix"]
        .as_str()
        .unwrap()
        .contains("payloads"));
    assert!(expected["uri_tail_is_uuid"].as_bool().unwrap());
    assert!(is_uuid_v4(uri.rsplit('/').next().unwrap()));

    let repost = PreflightStatus {
        text: spam_text.to_owned(),
        account_id: AUTHOR,
        account_created_at: Some(account_created_at(true)),
        ..Default::default()
    };
    let error = Antispam::new(repost)
        .local_preflight_check(pool, redis, &routes, now())
        .await
        .expect_err("still dropped");
    assert!(matches!(error, Error::SilentlyDrop(_)));
    assert_eq!(
        report_count(pool, representative.id).await,
        expected["count_after_second_matching_post"]
            .as_i64()
            .unwrap()
    );

    sqlx::query("UPDATE reports SET action_taken_at = now() WHERE account_id = $1 AND target_account_id = $2")
        .bind(representative.id)
        .bind(AUTHOR)
        .execute(pool)
        .await
        .unwrap();
    let repost = PreflightStatus {
        text: spam_text.to_owned(),
        account_id: AUTHOR,
        account_created_at: Some(account_created_at(true)),
        ..Default::default()
    };
    let error = Antispam::new(repost)
        .local_preflight_check(pool, redis, &routes, now())
        .await
        .expect_err("still dropped");
    assert!(matches!(error, Error::SilentlyDrop(_)));
    assert_eq!(
        report_count(pool, representative.id).await,
        expected["count_after_resolving_and_reposting"]
            .as_i64()
            .unwrap()
    );

    let clean = PreflightStatus {
        text: fixture["texts"]["clean"].as_str().unwrap().to_owned(),
        account_id: AUTHOR,
        account_created_at: Some(account_created_at(true)),
        ..Default::default()
    };
    Antispam::new(clean)
        .local_preflight_check(pool, redis, &routes, now())
        .await
        .expect("a clean post passes");
    assert_eq!(
        report_count(pool, representative.id).await,
        expected["count_after_resolving_and_reposting"]
            .as_i64()
            .unwrap()
    );

    let _: () = redis.del(ALL_TIME_SPAMMY_TEXTS_KEY).await.unwrap();
}

async fn report_count(pool: &PgPool, reporter_id: i64) -> i64 {
    let (count,): (i64,) = sqlx::query_as(
        "SELECT COUNT(*) FROM reports WHERE account_id = $1 AND target_account_id = $2",
    )
    .bind(reporter_id)
    .bind(AUTHOR)
    .fetch_one(pool)
    .await
    .unwrap();
    count
}

fn is_uuid_v4(value: &str) -> bool {
    let parts: Vec<&str> = value.split('-').collect();
    parts.len() == 5
        && parts.iter().map(|part| part.len()).eq([8, 4, 4, 4, 12])
        && parts
            .iter()
            .all(|part| part.chars().all(|c| c.is_ascii_hexdigit()))
        && parts[2].starts_with('4')
        && matches!(parts[3].as_bytes()[0], b'8' | b'9' | b'a' | b'b')
}
