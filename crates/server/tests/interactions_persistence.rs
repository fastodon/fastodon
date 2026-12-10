use std::collections::BTreeSet;

use mastodon::config::cache;
use mastodon::models::account::{self, CounterKey};
use mastodon::models::account_domain_block::AccountDomainBlock;
use mastodon::models::block::Block;
use mastodon::models::follow::{self, Follow, FollowAttributes};
use mastodon::models::follow_request::{self, FollowRequest};
use mastodon::models::mute::{conversation as conversation_mute, Mute};
use serde_json::Value;
use sqlx::PgPool;

const ALICE: i64 = 9_701_000_001;
const BOB: i64 = 9_701_000_002;
const REMOTE: i64 = 9_701_000_003;
const IDS: [i64; 3] = [ALICE, BOB, REMOTE];

const ALICE2: i64 = 9_701_000_011;
const BOB2: i64 = 9_701_000_012;
const REMOTE2: i64 = 9_701_000_013;
const IDS2: [i64; 3] = [ALICE2, BOB2, REMOTE2];

type Redis = redis::aio::ConnectionManager;

async fn connect() -> Option<(PgPool, Redis)> {
    crate::support::db::pg_and_redis("redis://127.0.0.1:6379").await
}

fn fixture() -> Value {
    let raw = include_str!("fixtures/interactions.json");
    serde_json::from_str(raw).expect("interactions.json parses")
}

fn step<'a>(fixture: &'a Value, name: &str) -> &'a Value {
    fixture["steps"]
        .as_array()
        .expect("steps array")
        .iter()
        .find(|step| step["step"] == name)
        .unwrap_or_else(|| panic!("no fixture step named {name}"))
}

fn all_keys(fixture: &Value) -> Vec<String> {
    let mut keys = BTreeSet::new();
    for step in fixture["steps"].as_array().unwrap() {
        for key in step["cache_deletes"].as_array().unwrap() {
            keys.insert(key.as_str().unwrap().to_owned());
        }
    }
    keys.into_iter().collect()
}

fn expected_deletes(step: &Value) -> BTreeSet<String> {
    step["cache_deletes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|key| key.as_str().unwrap().to_owned())
        .collect()
}

async fn seed(redis: &mut Redis, keys: &[String]) {
    for key in keys {
        cache::write(redis, key, &Value::from(1)).await.unwrap();
    }
}

async fn observed_deletes(redis: &mut Redis, keys: &[String]) -> BTreeSet<String> {
    let mut deleted = BTreeSet::new();
    for key in keys {
        if cache::read(redis, key).await.unwrap().is_none() {
            deleted.insert(key.clone());
        }
    }
    deleted
}

async fn cleanup(pool: &PgPool, ids: &[i64]) {
    let ids = ids.to_vec();
    for table in [
        "follows",
        "follow_requests",
        "blocks",
        "mutes",
        "account_pins",
    ] {
        let _ = sqlx::query(sqlx::AssertSqlSafe(format!(
            "DELETE FROM {table} WHERE account_id = ANY($1) OR target_account_id = ANY($1)"
        )))
        .bind(&ids)
        .execute(pool)
        .await;
    }
    for table in [
        "list_accounts",
        "lists",
        "account_domain_blocks",
        "conversation_mutes",
        "account_stats",
    ] {
        let _ = sqlx::query(sqlx::AssertSqlSafe(format!(
            "DELETE FROM {table} WHERE account_id = ANY($1)"
        )))
        .bind(&ids)
        .execute(pool)
        .await;
    }
    let _ = sqlx::query("DELETE FROM lists WHERE account_id = ANY($1)")
        .bind(&ids)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id = ANY($1)")
        .bind(&ids)
        .execute(pool)
        .await;
}

async fn seed_accounts(pool: &PgPool, ids: &[i64]) {
    for (id, username, domain, uri) in [
        (ids[0], "fixture_alice", None, ""),
        (ids[1], "fixture_bob", None, ""),
        (
            ids[2],
            "fixture_remote",
            Some("remote.example"),
            "https://remote.example/users/fixture_remote",
        ),
    ] {
        sqlx::query(
            "INSERT INTO accounts (id, username, domain, uri, created_at, updated_at) \
             VALUES ($1, $2, $3, NULLIF($4, ''), (now() AT TIME ZONE 'UTC'), (now() AT TIME ZONE 'UTC'))",
        )
        .bind(id)
        .bind(format!("{username}_{id}"))
        .bind(domain)
        .bind(uri)
        .execute(pool)
        .await
        .unwrap();
    }
}

async fn counters(pool: &PgPool, account_id: i64) -> (i64, i64) {
    let stat = account::account_stat(pool, account_id).await.unwrap();
    (stat.following_count, stat.followers_count)
}

fn fixture_counters(step: &Value, key: &str) -> (i64, i64) {
    (
        step[key]["following_count"].as_i64().unwrap_or(0),
        step[key]["followers_count"].as_i64().unwrap_or(0),
    )
}

#[tokio::test]
async fn the_mutation_half_matches_the_real_models() {
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    let fixture = fixture();
    let root_url = fixture["root_url"].as_str().unwrap().to_owned();
    let keys = all_keys(&fixture);

    cleanup(&pool, &IDS).await;
    seed_accounts(&pool, &IDS).await;

    seed(&mut redis, &keys).await;
    let created = follow::follow(
        &pool,
        &mut redis,
        ALICE,
        BOB,
        &FollowAttributes::default(),
        Some(&root_url),
    )
    .await
    .unwrap();
    let expected = step(&fixture, "follow_fresh_defaults");
    assert!(created.show_reblogs, "show_reblogs defaults ON");
    assert!(!created.notify, "notify defaults OFF");
    assert_eq!(created.languages, None);
    let uri = created.uri.clone().expect("a uri is generated");
    assert!(uri.starts_with(&root_url), "{uri} is rooted at {root_url}");
    assert!(
        !uri.contains("/payloads/"),
        "URI.join discards the payloads segment: {uri}"
    );
    assert_eq!(
        counters(&pool, ALICE).await,
        fixture_counters(expected, "counters_account")
    );
    assert_eq!(
        counters(&pool, BOB).await,
        fixture_counters(expected, "counters_target")
    );
    assert_eq!(
        observed_deletes(&mut redis, &keys).await,
        expected_deletes(expected),
        "follow_fresh_defaults"
    );

    seed(&mut redis, &keys).await;
    let again = follow::follow(
        &pool,
        &mut redis,
        ALICE,
        BOB,
        &FollowAttributes::default(),
        Some(&root_url),
    )
    .await
    .unwrap();
    assert_eq!(again.id, created.id);
    assert_eq!(again.uri, created.uri);
    assert_eq!(
        observed_deletes(&mut redis, &keys).await,
        expected_deletes(step(&fixture, "follow_again_all_nil")),
        "a no-op re-follow must invalidate nothing"
    );

    seed(&mut redis, &keys).await;
    let updated = follow::follow(
        &pool,
        &mut redis,
        ALICE,
        BOB,
        &FollowAttributes {
            show_reblogs: Some(false),
            notify: Some(true),
            languages: Some(vec!["en".into(), "fr".into()]),
            ..FollowAttributes::default()
        },
        Some(&root_url),
    )
    .await
    .unwrap();
    let expected = step(&fixture, "follow_again_updating");
    assert_eq!(updated.id, created.id);
    assert_eq!(updated.show_reblogs, expected["row"]["show_reblogs"]);
    assert_eq!(updated.notify, expected["row"]["notify"]);
    assert_eq!(
        updated.languages.as_deref(),
        Some(["en".to_owned(), "fr".to_owned()].as_slice())
    );
    assert_eq!(
        updated.uri, created.uri,
        "an update never regenerates the uri"
    );
    assert_eq!(
        counters(&pool, ALICE).await,
        fixture_counters(expected, "counters_account"),
        "an update moves no counter"
    );
    assert_eq!(
        observed_deletes(&mut redis, &keys).await,
        expected_deletes(expected),
        "follow_again_updating"
    );

    let rejected = follow::follow(
        &pool,
        &mut redis,
        ALICE,
        BOB,
        &FollowAttributes {
            languages: Some(vec!["en".into(), "zz".into()]),
            ..FollowAttributes::default()
        },
        Some(&root_url),
    )
    .await;
    assert!(rejected.is_err(), "zz is not a supported locale");

    seed(&mut redis, &keys).await;
    let remote_follow = follow::follow(
        &pool,
        &mut redis,
        REMOTE,
        ALICE,
        &FollowAttributes::default(),
        Some(&root_url),
    )
    .await
    .unwrap();
    let expected = step(&fixture, "follow_remote_follower");
    let remote_row = account::find(&pool, REMOTE).await.unwrap();
    assert_eq!(
        remote_row.synchronization_uri_prefix(),
        expected["synchronization_uri_prefix"].as_str().unwrap()
    );
    assert_eq!(
        observed_deletes(&mut redis, &keys).await,
        expected_deletes(expected),
        "a remote follower DOES drop the followers-hash key"
    );

    seed(&mut redis, &keys).await;
    remote_follow.destroy(&pool, &mut redis).await.unwrap();
    let expected = step(&fixture, "unfollow_remote_follower");
    assert_eq!(
        counters(&pool, ALICE).await,
        fixture_counters(expected, "counters_target")
    );
    assert_eq!(
        observed_deletes(&mut redis, &keys).await,
        expected_deletes(expected),
        "unfollow_remote_follower"
    );

    sqlx::query(
        "INSERT INTO account_pins (account_id, target_account_id, created_at, updated_at) \
         VALUES ($1, $2, (now() AT TIME ZONE 'UTC'), (now() AT TIME ZONE 'UTC'))",
    )
    .bind(ALICE)
    .bind(BOB)
    .execute(&pool)
    .await
    .unwrap();

    seed(&mut redis, &keys).await;
    let follow_row = Follow::find_by_pair(&pool, ALICE, BOB)
        .await
        .unwrap()
        .unwrap();
    follow_row.destroy(&pool, &mut redis).await.unwrap();
    let expected = step(&fixture, "unfollow_removes_endorsement");
    let pins: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM account_pins WHERE account_id = $1 AND target_account_id = $2",
    )
    .bind(ALICE)
    .bind(BOB)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(pins, expected["pins_after"].as_i64().unwrap());
    assert_eq!(
        counters(&pool, ALICE).await,
        fixture_counters(expected, "counters_account")
    );
    assert_eq!(
        counters(&pool, BOB).await,
        fixture_counters(expected, "counters_target")
    );
    assert!(Follow::find_by_pair(&pool, ALICE, BOB)
        .await
        .unwrap()
        .is_none());
    assert_eq!(
        observed_deletes(&mut redis, &keys).await,
        expected_deletes(expected),
        "unfollow_removes_endorsement"
    );

    seed(&mut redis, &keys).await;
    let request = follow_request::request_follow(
        &pool,
        &mut redis,
        ALICE,
        BOB,
        &FollowAttributes {
            show_reblogs: Some(false),
            languages: Some(vec!["en".into()]),
            ..FollowAttributes::default()
        },
        Some(&root_url),
    )
    .await
    .unwrap();
    let expected = step(&fixture, "request_follow_fresh");
    assert!(!request.show_reblogs);
    assert!(!request.notify);
    assert_eq!(
        counters(&pool, ALICE).await,
        fixture_counters(expected, "counters_account"),
        "a REQUEST moves no counter"
    );
    assert_eq!(
        observed_deletes(&mut redis, &keys).await,
        expected_deletes(expected),
        "request_follow_fresh"
    );

    let list_id: i64 = sqlx::query_scalar(
        "INSERT INTO lists (account_id, title, created_at, updated_at) \
         VALUES ($1, 'fixture list', (now() AT TIME ZONE 'UTC'), (now() AT TIME ZONE 'UTC')) \
         RETURNING id",
    )
    .bind(ALICE)
    .fetch_one(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO list_accounts (list_id, account_id, follow_request_id) VALUES ($1, $2, $3)",
    )
    .bind(list_id)
    .bind(BOB)
    .bind(request.id)
    .execute(&pool)
    .await
    .unwrap();

    seed(&mut redis, &keys).await;
    let (authorized, deliveries) = request
        .authorize(&pool, &mut redis, true, Some(&root_url))
        .await
        .unwrap();
    let expected = step(&fixture, "authorize_request");
    assert_eq!(
        authorized.uri, request.uri,
        "the uri survives the request → follow swap"
    );
    assert!(FollowRequest::find_by_pair(&pool, ALICE, BOB)
        .await
        .unwrap()
        .is_none());
    let (follow_id, request_id): (Option<i64>, Option<i64>) = sqlx::query_as(
        "SELECT follow_id, follow_request_id FROM list_accounts WHERE list_id = $1 \
         AND account_id = $2",
    )
    .bind(list_id)
    .bind(BOB)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(follow_id, Some(authorized.id));
    assert_eq!(request_id, None);
    assert_eq!(deliveries.merge_home, Some((BOB, ALICE)));
    assert_eq!(deliveries.merge_lists, vec![list_id]);
    assert_eq!(
        counters(&pool, ALICE).await,
        fixture_counters(expected, "counters_account")
    );
    assert_eq!(
        observed_deletes(&mut redis, &keys).await,
        expected_deletes(expected),
        "authorize_request"
    );

    seed(&mut redis, &keys).await;
    let reverted = authorized.revoke_request(&pool, &mut redis).await.unwrap();
    let expected = step(&fixture, "revoke_request");
    assert_eq!(
        reverted.uri, authorized.uri,
        "the uri survives the reverse swap"
    );
    assert!(Follow::find_by_pair(&pool, ALICE, BOB)
        .await
        .unwrap()
        .is_none());
    assert_eq!(
        counters(&pool, ALICE).await,
        fixture_counters(expected, "counters_account")
    );
    assert_eq!(
        observed_deletes(&mut redis, &keys).await,
        expected_deletes(expected),
        "revoke_request"
    );
    reverted.destroy(&pool, &mut redis).await.unwrap();

    seed(&mut redis, &keys).await;
    let block = Block::block(&pool, &mut redis, ALICE, BOB, None, Some(&root_url))
        .await
        .unwrap();
    let expected = step(&fixture, "block_fresh");
    assert!(!block.uri.clone().unwrap().contains("/payloads/"));
    assert_eq!(
        observed_deletes(&mut redis, &keys).await,
        expected_deletes(expected),
        "a block invalidates BOTH accounts' exclusion lists"
    );

    seed(&mut redis, &keys).await;
    let block_again = Block::block(
        &pool,
        &mut redis,
        ALICE,
        BOB,
        Some("https://other.example/activity"),
        Some(&root_url),
    )
    .await
    .unwrap();
    assert_eq!(block_again.id, block.id);
    assert_eq!(
        block_again.uri, block.uri,
        "block! never overwrites an existing uri"
    );
    assert_eq!(
        observed_deletes(&mut redis, &keys).await,
        expected_deletes(step(&fixture, "block_again_keeps_original_uri")),
        "a found block runs no callback"
    );

    seed(&mut redis, &keys).await;
    block.destroy(&pool, &mut redis).await.unwrap();
    assert_eq!(
        observed_deletes(&mut redis, &keys).await,
        expected_deletes(step(&fixture, "unblock")),
        "unblock"
    );

    seed(&mut redis, &keys).await;
    let mute = Mute::mute(&pool, &mut redis, ALICE, BOB, None, 0)
        .await
        .unwrap();
    let expected = step(&fixture, "mute_defaults");
    assert!(mute.hide_notifications, "notifications default to HIDDEN");
    assert!(mute.expires_at.is_none());
    let observed = observed_deletes(&mut redis, &keys).await;
    assert_eq!(observed, expected_deletes(expected), "mute_defaults");
    assert!(
        !observed.contains(&format!("exclude_account_ids_for:{BOB}")),
        "a mute is one-directional: only the muter's exclusion list moves"
    );

    seed(&mut redis, &keys).await;
    let quiet = Mute::mute(&pool, &mut redis, ALICE, BOB, Some(false), 0)
        .await
        .unwrap();
    assert_eq!(quiet.id, mute.id);
    assert!(!quiet.hide_notifications, "the forced update applies");
    assert!(quiet.updated_at > quiet.created_at);
    assert_eq!(
        observed_deletes(&mut redis, &keys).await,
        expected_deletes(step(&fixture, "mute_again_notifications_false")),
        "mute_again_notifications_false"
    );

    seed(&mut redis, &keys).await;
    let timed = Mute::mute(&pool, &mut redis, ALICE, BOB, Some(false), 3600)
        .await
        .unwrap();
    assert_eq!(timed.id, mute.id);
    let expires_in = timed.expires_at.unwrap() - timed.created_at;
    assert!(
        (expires_in.num_seconds() - 3600).abs() <= 5,
        "expires_at is now + duration, got {expires_in}"
    );
    assert_eq!(
        observed_deletes(&mut redis, &keys).await,
        expected_deletes(step(&fixture, "mute_again_with_duration")),
        "mute_again_with_duration"
    );

    seed(&mut redis, &keys).await;
    let cleared = Mute::mute(&pool, &mut redis, ALICE, BOB, None, 0)
        .await
        .unwrap();
    assert_eq!(cleared.id, mute.id);
    assert!(
        cleared.expires_at.is_none(),
        "duration 0 CLEARS an existing expiry"
    );
    assert!(
        cleared.hide_notifications,
        "notifications: nil forces hide_notifications back to true"
    );
    assert_eq!(
        observed_deletes(&mut redis, &keys).await,
        expected_deletes(step(&fixture, "mute_again_duration_zero_clears_expiry")),
        "mute_again_duration_zero_clears_expiry"
    );

    seed(&mut redis, &keys).await;
    cleared.destroy(&pool, &mut redis).await.unwrap();
    assert_eq!(
        observed_deletes(&mut redis, &keys).await,
        expected_deletes(step(&fixture, "unmute")),
        "unmute"
    );

    seed(&mut redis, &keys).await;
    let domain_block = AccountDomainBlock::block_domain(&pool, &mut redis, ALICE, "EXAMPLE.com")
        .await
        .unwrap();
    let expected = step(&fixture, "block_domain_normalizes");
    assert_eq!(domain_block.domain, expected["domain"].as_str().unwrap());
    let observed = observed_deletes(&mut redis, &keys).await;
    assert_eq!(
        observed,
        expected_deletes(expected),
        "block_domain_normalizes"
    );
    assert!(
        observed.contains("exclude_domains_for:9701000001")
            && observed.contains("exclude_domains/9701000001/example.com"),
        "the two keys use DIFFERENT separators: {observed:?}"
    );

    seed(&mut redis, &keys).await;
    let domain_again = AccountDomainBlock::block_domain(&pool, &mut redis, ALICE, "example.com")
        .await
        .unwrap();
    assert_eq!(domain_again.id, domain_block.id);
    assert_eq!(
        observed_deletes(&mut redis, &keys).await,
        expected_deletes(step(&fixture, "block_domain_again")),
        "a found domain block runs no callback"
    );

    seed(&mut redis, &keys).await;
    let normalized =
        mastodon::vendor::addressable_host::normalize_domain(Some("Example.COM")).unwrap();
    let found = AccountDomainBlock::find_by_pair(&pool, ALICE, normalized.as_deref().unwrap())
        .await
        .unwrap()
        .expect("a differently-cased spelling still finds the row");
    found.destroy(&pool, &mut redis).await.unwrap();
    assert_eq!(
        observed_deletes(&mut redis, &keys).await,
        expected_deletes(step(&fixture, "unblock_domain_normalizes_lookup")),
        "unblock_domain_normalizes_lookup"
    );

    let conversation_id: i64 = sqlx::query_scalar(
        "INSERT INTO conversations (created_at, updated_at) \
         VALUES ((now() AT TIME ZONE 'UTC'), (now() AT TIME ZONE 'UTC')) RETURNING id",
    )
    .fetch_one(&pool)
    .await
    .unwrap();

    let muted = conversation_mute::mute_conversation(&pool, ALICE, conversation_id)
        .await
        .unwrap();
    assert!(
        conversation_mute::muting_conversation(&pool, ALICE, conversation_id)
            .await
            .unwrap()
    );
    let muted_again = conversation_mute::mute_conversation(&pool, ALICE, conversation_id)
        .await
        .unwrap();
    assert_eq!(muted_again.id, muted.id);
    assert!(
        conversation_mute::unmute_conversation(&pool, ALICE, conversation_id)
            .await
            .unwrap()
    );
    assert!(
        !conversation_mute::muting_conversation(&pool, ALICE, conversation_id)
            .await
            .unwrap()
    );

    let _ = sqlx::query("DELETE FROM conversations WHERE id = $1")
        .bind(conversation_id)
        .execute(&pool)
        .await;
    cleanup(&pool, &IDS).await;
}

#[tokio::test]
async fn counters_move_only_on_create_and_destroy() {
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    cleanup(&pool, &IDS2).await;
    seed_accounts(&pool, &IDS2).await;

    assert_eq!(counters(&pool, ALICE2).await, (0, 0));

    let root = "https://example.com/";
    let follow = follow::follow(
        &pool,
        &mut redis,
        ALICE2,
        BOB2,
        &FollowAttributes::default(),
        Some(root),
    )
    .await
    .unwrap();
    assert_eq!(counters(&pool, ALICE2).await, (1, 0));
    assert_eq!(counters(&pool, BOB2).await, (0, 1));

    for _ in 0..3 {
        follow::follow(
            &pool,
            &mut redis,
            ALICE2,
            BOB2,
            &FollowAttributes {
                notify: Some(true),
                ..FollowAttributes::default()
            },
            Some(root),
        )
        .await
        .unwrap();
    }
    assert_eq!(
        counters(&pool, ALICE2).await,
        (1, 0),
        "repeated follow! must not inflate the counter"
    );

    follow.destroy(&pool, &mut redis).await.unwrap();
    assert_eq!(counters(&pool, ALICE2).await, (0, 0));
    assert_eq!(counters(&pool, BOB2).await, (0, 0));

    account::decrement_count(&pool, &mut redis, REMOTE2, CounterKey::FollowersCount)
        .await
        .unwrap();
    assert_eq!(counters(&pool, REMOTE2).await, (0, 0));

    cleanup(&pool, &IDS2).await;
}
