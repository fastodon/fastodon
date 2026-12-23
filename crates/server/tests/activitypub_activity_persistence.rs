static BINARIES: std::sync::LazyLock<mastodon::models::media_attachment::Binaries> =
    std::sync::LazyLock::new(mastodon::models::media_attachment::Binaries::from_process);

use mastodon::app::lib::activitypub::activity::{
    Activity, ActivityAccount, ActivityOptions, RelayedActor, StatusSource,
};
use mastodon::app::lib::inline_renderer::Renderer;
use mastodon::app::lib::ostatus::tag_manager::OStatusTagManager;
use mastodon::app::lib::tag_manager::TagManager;
use mastodon::app::services::activitypub_process_activity_service::{
    ActorVerifier, Context, ItemOutcome,
};
use mastodon::app::workers::activitypub::processing_worker;
use mastodon::config::{Env, MastodonConfig, RailsEnv};
use mastodon::models::account::AccountRow;
use mastodon::models::block::Block;
use mastodon::models::favourite::Favourite;
use mastodon::vendor::json_ld::context::NoRemoteContexts;
use serde_json::Value;
use sqlx::PgPool;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/ap_activity_persistence.json")).expect("fixture")
}

fn renderer(domain: &str) -> Renderer {
    let mut env = Env::new();
    env.insert("LOCAL_DOMAIN".to_owned(), domain.to_owned());
    env.insert("WEB_DOMAIN".to_owned(), domain.to_owned());
    env.insert("LOCAL_HTTPS".to_owned(), "true".to_owned());
    env.insert("RAILS_ENV".to_owned(), "test".to_owned());
    Renderer::resolve(&env, RailsEnv::Test)
}

async fn redis() -> Option<redis::aio::ConnectionManager> {
    let url =
        std::env::var("TEST_REDIS_URL").unwrap_or_else(|_| "redis://localhost:6379".to_owned());
    let client = redis::Client::open(url).ok()?;
    match client.get_connection_manager().await {
        Ok(manager) => Some(manager),
        Err(_) => {
            eprintln!("skipping: Redis unavailable");
            None
        }
    }
}

fn value_of(cell: &Value) -> Option<&Value> {
    cell.get("value")
}

fn id_of(cell: &Value) -> Option<i64> {
    cell.get("value").and_then(Value::as_i64)
}

fn raised(cell: &Value) -> bool {
    cell.get("raise").is_some()
}

struct Seed {
    sender_id: i64,
    sender_uri: String,
    follower_id: i64,
    older_follower_id: i64,
    other_id: i64,
    other_uri: String,
    known_status_id: i64,
    known_status_uri: String,
}

fn seed_of(fixture: &Value) -> Seed {
    let seed = &fixture["seed"];
    let string = |key: &str| seed[key].as_str().expect(key).to_owned();
    let int = |key: &str| seed[key].as_i64().expect(key);
    Seed {
        sender_id: int("sender_id"),
        sender_uri: string("sender_uri"),
        follower_id: int("follower_id"),
        older_follower_id: int("older_follower_id"),
        other_id: int("other_id"),
        other_uri: string("other_uri"),
        known_status_id: int("known_status_id"),
        known_status_uri: string("known_status_uri"),
    }
}

fn activity(object: &Value, seed: &Seed, options: ActivityOptions) -> Activity {
    Activity::new(
        serde_json::json!({ "type": "Accept", "object": object }),
        ActivityAccount {
            id: seed.sender_id,
            uri: seed.sender_uri.clone(),
        },
        options,
    )
}

struct RefusingVerifier;

impl ActorVerifier for RefusingVerifier {
    fn verify_actor(
        &self,
        _: &Value,
    ) -> impl std::future::Future<Output = mastodon::error::AppResult<Option<AccountRow>>> {
        std::future::ready(Ok(None))
    }
}

#[tokio::test]
async fn the_database_backed_half_matches_rails() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    let fixture = fixture();
    let seed = seed_of(&fixture);

    let tag_manager = TagManager::new(
        fixture["seed"]["local_domain"].as_str().unwrap(),
        fixture["seed"]["web_domain"].as_str().unwrap(),
    );
    let ostatus = OStatusTagManager::new(fixture["seed"]["local_domain"].as_str().unwrap());

    seed_rows(&pool, &fixture).await;

    let mut lookup_hits = 0usize;
    for row in fixture["lookups"].as_array().unwrap() {
        let object = &row["object"];
        let act = activity(object, &seed, ActivityOptions::default());

        assert_eq!(
            act.object_uri(),
            value_of(&row["object_uri"])
                .and_then(Value::as_str)
                .map(str::to_owned),
            "object_uri({object})"
        );

        let follow_request = act.follow_request_from_object(&pool).await.expect("query");
        let follow = act.follow_from_object(&pool).await.expect("query");
        let quote_request = act.quote_request_from_object(&pool).await.expect("query");
        let feature_request = act.feature_request_from_object(&pool).await.expect("query");

        for (actual, expected, name) in [
            (
                follow_request,
                id_of(&row["follow_request"]),
                "follow_request",
            ),
            (follow, id_of(&row["follow"]), "follow"),
            (quote_request, id_of(&row["quote_request"]), "quote_request"),
            (
                feature_request,
                id_of(&row["feature_request"]),
                "feature_request",
            ),
        ] {
            assert_eq!(actual, expected, "{name}_from_object({object})");
            if actual.is_some() {
                lookup_hits += 1;
            }
        }
    }
    assert!(
        lookup_hits >= 5,
        "only {lookup_hits} lookups resolved — the corpus stopped exercising the queries"
    );

    for row in fixture["signed_fetch_actor"].as_array().unwrap() {
        let json = row["json"].clone();
        let mut payload = json.clone();
        payload["type"] = Value::String("Create".into());
        let act = Activity::new(
            payload,
            ActivityAccount {
                id: seed.sender_id,
                uri: seed.sender_uri.clone(),
            },
            ActivityOptions::default(),
        );

        assert_eq!(
            act.first_mentioned_local_account(&pool, &tag_manager)
                .await
                .expect("query"),
            id_of(&row["first_mentioned_local_account"]),
            "first_mentioned_local_account({json})"
        );
        assert_eq!(
            act.first_local_follower(&pool).await.expect("query"),
            id_of(&row["first_local_follower"]),
            "first_local_follower({json})"
        );
        assert_eq!(
            act.signed_fetch_actor(&pool, &tag_manager)
                .await
                .expect("query"),
            id_of(&row["signed_fetch_actor"]),
            "signed_fetch_actor({json})"
        );
    }

    assert_ne!(
        seed.follower_id, seed.older_follower_id,
        "the two local followers must be distinct rows"
    );

    let mut not_found = 0usize;
    for row in fixture["delivered_to"].as_array().unwrap() {
        let options = ActivityOptions {
            delivered_to_account_id: row["delivered_to_account_id"].as_i64(),
            ..ActivityOptions::default()
        };
        let act = Activity::new(
            serde_json::json!({ "type": "Create" }),
            ActivityAccount {
                id: seed.sender_id,
                uri: seed.sender_uri.clone(),
            },
            options,
        );
        let actual = act.signed_fetch_actor(&pool, &tag_manager).await;

        if raised(&row["signed_fetch_actor"]) {
            not_found += 1;
            assert!(
                matches!(actual, Err(mastodon::error::AppError::NotFound)),
                "a missing delivered_to_account_id must not silently downgrade to an unsigned fetch"
            );
            continue;
        }

        assert_eq!(
            actual.expect("query"),
            id_of(&row["signed_fetch_actor"]),
            "signed_fetch_actor(delivered_to: {})",
            row["delivered_to_account_id"]
        );
    }
    assert_eq!(not_found, 1, "the RecordNotFound row vanished");

    let mut enabled = 0usize;
    let relays = fixture["seed"]["relays"].as_array().expect("relay seeds");
    for row in fixture["relay"].as_array().unwrap() {
        let actor = row["actor"].as_str().map(|key| {
            let relay = relays.iter().find(|relay| relay["key"] == key);
            match relay {
                Some(relay) => RelayedActor {
                    id: relay["account_id"].as_i64().expect("relay account id"),
                    uri: relay["uri"].as_str().unwrap_or_default().to_owned(),
                    inbox_url: relay["inbox_url"].as_str().unwrap_or_default().to_owned(),
                },
                None => RelayedActor {
                    id: seed.other_id,
                    uri: seed.other_uri.clone(),
                    inbox_url: String::new(),
                },
            }
        });
        let act = Activity::new(
            serde_json::json!({ "type": "Create" }),
            ActivityAccount {
                id: seed.sender_id,
                uri: seed.sender_uri.clone(),
            },
            ActivityOptions {
                relayed_through_actor: actor,
                ..ActivityOptions::default()
            },
        );
        let expected = value_of(&row["requested_through_relay"])
            .and_then(Value::as_bool)
            .expect("bool");
        let actual = act.requested_through_relay(&pool).await.expect("query");
        assert_eq!(
            actual, expected,
            "requested_through_relay({})",
            row["actor"]
        );
        if actual {
            enabled += 1;
        }
    }
    assert_eq!(
        enabled, 1,
        "only the accepted bidirectional relay may be trusted: an idle, broadcast-only or unknown one is not"
    );

    for row in fixture["followed_by_local_accounts"].as_array().unwrap() {
        let relayed = match row["relay"].as_str() {
            Some("sender") => Some(RelayedActor {
                id: seed.sender_id,
                uri: seed.sender_uri.clone(),
                inbox_url: String::new(),
            }),
            _ => None,
        };
        let account_id = if row["account"] == "sender" {
            seed.sender_id
        } else {
            seed.other_id
        };
        let act = Activity::new(
            serde_json::json!({ "type": "Create" }),
            ActivityAccount {
                id: account_id,
                uri: seed.other_uri.clone(),
            },
            ActivityOptions {
                relayed_through_actor: relayed,
                ..ActivityOptions::default()
            },
        );
        assert_eq!(
            act.followed_by_local_accounts(&pool).await.expect("query"),
            value_of(&row["followed_by_local_accounts"])
                .and_then(Value::as_bool)
                .expect("bool"),
            "followed_by_local_accounts?({row})"
        );
    }

    let mut deviations = 0usize;
    let mut sources: std::collections::BTreeSet<&'static str> = std::collections::BTreeSet::new();
    for row in fixture["status_from_object"].as_array().unwrap() {
        let object = &row["object"];
        let act = Activity::new(
            serde_json::json!({ "type": "Announce", "object": object }),
            ActivityAccount {
                id: seed.sender_id,
                uri: seed.sender_uri.clone(),
            },
            ActivityOptions::default(),
        );
        let actual = act
            .status_from_object(&pool, &tag_manager, &ostatus)
            .await
            .expect("query");

        if raised(&row["source"]) {
            deviations += 1;
            assert!(
                act.object_uri().is_none(),
                "only a missing object id should crash upstream: {object}"
            );
            let expected = match object.get("url").and_then(Value::as_str) {
                Some(url) if !url.trim().is_empty() => StatusSource::FetchByUrl(url.to_owned()),
                _ => StatusSource::None,
            };
            assert_eq!(actual, expected, "the CLAUDE.md D63 fix for {object}");
            continue;
        }

        let expected = value_of(&row["source"]).expect("value");
        let expected = match expected {
            Value::Null => StatusSource::None,
            map => match map["source"].as_str().expect("source") {
                "known" => StatusSource::Known(map["id"].as_i64().expect("id")),
                "self_boost" => StatusSource::SelfBoost(map["virtual_object"].clone()),
                "fetch_activitypub" => StatusSource::FetchActivityPub {
                    uri: map["uri"].as_str().expect("uri").to_owned(),
                    on_behalf_of: map["on_behalf_of"].as_i64(),
                },
                "fetch_by_url" => {
                    StatusSource::FetchByUrl(map["url"].as_str().expect("url").to_owned())
                }
                other => panic!("unexpected source {other}"),
            },
        };

        sources.insert(match &expected {
            StatusSource::Known(_) => "known",
            StatusSource::SelfBoost(_) => "self_boost",
            StatusSource::FetchActivityPub { .. } => "fetch_activitypub",
            StatusSource::FetchByUrl(_) => "fetch_by_url",
            StatusSource::None => "none",
        });
        assert_eq!(actual, expected, "status_from_object({object})");
    }
    assert_eq!(
        sources.len(),
        5,
        "every StatusSource arm must be exercised by the corpus"
    );
    assert!(deviations >= 4, "only {deviations} CLAUDE.md D63 rows");

    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT id FROM statuses WHERE uri = $1")
            .bind(&seed.known_status_uri)
            .fetch_one(&pool)
            .await
            .expect("seeded status"),
        seed.known_status_id
    );

    cleanup(&pool, &fixture).await;
}

#[tokio::test]
async fn a_like_delivery_creates_the_upstream_favourite() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    let Some(mut redis) = redis().await else {
        return;
    };
    let fixture = fixture();
    let seed = seed_of(&fixture);
    seed_rows(&pool, &fixture).await;

    let local_status_id = fixture["seed"]["foreign_quoted_id"].as_i64().unwrap();
    let local_account_id = fixture["seed"]["follower_id"].as_i64().unwrap();
    let local_username = fixture["seed"]["follower_username"].as_str().unwrap();
    let web_domain = fixture["seed"]["web_domain"].as_str().unwrap();
    let local_domain = fixture["seed"]["local_domain"].as_str().unwrap();
    let status_uri =
        format!("https://{web_domain}/users/{local_username}/statuses/{local_status_id}");
    let activity_id = "https://remote.example/activities/like-1";
    let body = serde_json::json!({
        "@context": "https://www.w3.org/ns/activitystreams",
        "id": activity_id,
        "type": "Like",
        "actor": seed.sender_uri,
        "object": status_uri,
    })
    .to_string();

    sqlx::query("DELETE FROM favourites WHERE account_id = $1 AND status_id = $2")
        .bind(seed.sender_id)
        .bind(local_status_id)
        .execute(&pool)
        .await
        .unwrap();
    let _: () = redis::cmd("DEL")
        .arg(format!(
            "delete_upon_arrival:{}:{activity_id}",
            seed.sender_id
        ))
        .query_async(&mut redis)
        .await
        .unwrap();

    let renderer = renderer(local_domain);
    let config = MastodonConfig::default();
    let loader = NoRemoteContexts;
    let verifier = RefusingVerifier;
    let paperclip_options: mastodon::support::paperclip::attachment::Options =
        mastodon::config::paperclip::resolve(
            mastodon::config::env::process(),
            mastodon::config::env::RailsEnv::Test,
            "/srv/mastodon",
        );
    let store = mastodon::support::paperclip::storage::Backend::Filesystem;
    let storage = mastodon::models::concerns::attachmentable::Storage {
        options: &paperclip_options,
        store: &store,
    };
    let environment = mastodon::app::lib::request::Environment {
        user_agent: "Mastodon/test".to_owned(),
        transport: mastodon::app::lib::request::Transport::default(),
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
        ffprobe_binary: std::path::Path::new("ffprobe"),
        binaries: &BINARIES,
        s3_permissions: "public-read",
        cache_buster_enabled: false,
        date: &date,
        now: chrono::Utc::now(),
    };

    let outcome = processing_worker::perform(
        &verifier,
        &mut context,
        &storage,
        seed.sender_id,
        &body,
        Some(local_account_id),
        "Account",
    )
    .await
    .unwrap();
    let processing_worker::Outcome::Processed(
        mastodon::app::services::activitypub_process_activity_service::Outcome::Processed(items),
    ) = outcome
    else {
        panic!("Like was not processed: {outcome:?}");
    };
    assert!(matches!(
        items.as_slice(),
        [ItemOutcome::Like(
            mastodon::app::lib::activitypub::activity::like::Outcome::Created(_)
        )]
    ));
    assert!(
        Favourite::find_by_pair(&pool, seed.sender_id, local_status_id)
            .await
            .unwrap()
            .is_some()
    );

    sqlx::query("DELETE FROM favourites WHERE account_id = $1 AND status_id = $2")
        .bind(seed.sender_id)
        .bind(local_status_id)
        .execute(&pool)
        .await
        .unwrap();
    cleanup(&pool, &fixture).await;
}

#[tokio::test]
async fn a_remote_vote_is_counted_in_the_poll() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    let Some(mut redis) = redis().await else {
        return;
    };
    let fixture = fixture();
    let seed = seed_of(&fixture);
    seed_rows(&pool, &fixture).await;

    let local_status_id = fixture["seed"]["foreign_quoted_id"].as_i64().unwrap();
    let local_account_id = fixture["seed"]["follower_id"].as_i64().unwrap();
    let local_username = fixture["seed"]["follower_username"].as_str().unwrap();
    let web_domain = fixture["seed"]["web_domain"].as_str().unwrap();
    let local_domain = fixture["seed"]["local_domain"].as_str().unwrap();
    sqlx::query("DELETE FROM polls WHERE status_id=$1")
        .bind(local_status_id)
        .execute(&pool)
        .await
        .unwrap();
    let poll_id: i64 = sqlx::query_scalar(
        "INSERT INTO polls (account_id,status_id,options,cached_tallies,multiple,hide_totals,\
         votes_count,voters_count,expires_at,created_at,updated_at) \
         VALUES ($1,$2,'{red,blue}','{0,0}',FALSE,FALSE,0,0,now()+interval '1 day',now(),now()) \
         RETURNING id",
    )
    .bind(local_account_id)
    .bind(local_status_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    sqlx::query("UPDATE statuses SET poll_id=$2 WHERE id=$1")
        .bind(local_status_id)
        .bind(poll_id)
        .execute(&pool)
        .await
        .unwrap();
    let status_uri =
        format!("https://{web_domain}/users/{local_username}/statuses/{local_status_id}");
    let follower_uri = format!("https://{web_domain}/users/{local_username}");
    let body = serde_json::json!({
        "@context": "https://www.w3.org/ns/activitystreams",
        "id": format!("{}#votes/1/activity", seed.sender_uri),
        "type": "Create",
        "actor": seed.sender_uri,
        "to": follower_uri,
        "object": {
            "id": format!("{}#votes/1", seed.sender_uri),
            "type": "Note",
            "name": "blue",
            "attributedTo": seed.sender_uri,
            "to": follower_uri,
            "inReplyTo": status_uri,
        },
    })
    .to_string();

    let renderer = renderer(local_domain);
    let config = MastodonConfig::default();
    let loader = NoRemoteContexts;
    let verifier = RefusingVerifier;
    let paperclip_options: mastodon::support::paperclip::attachment::Options =
        mastodon::config::paperclip::resolve(
            mastodon::config::env::process(),
            mastodon::config::env::RailsEnv::Test,
            "/srv/mastodon",
        );
    let store = mastodon::support::paperclip::storage::Backend::Filesystem;
    let storage = mastodon::models::concerns::attachmentable::Storage {
        options: &paperclip_options,
        store: &store,
    };
    let environment = mastodon::app::lib::request::Environment {
        user_agent: "Mastodon/test".to_owned(),
        transport: mastodon::app::lib::request::Transport::default(),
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
        ffprobe_binary: std::path::Path::new("ffprobe"),
        binaries: &BINARIES,
        s3_permissions: "public-read",
        cache_buster_enabled: false,
        date: &date,
        now: chrono::Utc::now(),
    };

    let outcome = processing_worker::perform(
        &verifier,
        &mut context,
        &storage,
        seed.sender_id,
        &body,
        Some(local_account_id),
        "Account",
    )
    .await
    .unwrap();
    let counts: (Vec<i64>, i64, Option<i64>) =
        sqlx::query_as("SELECT cached_tallies, votes_count, voters_count FROM polls WHERE id=$1")
            .bind(poll_id)
            .fetch_one(&pool)
            .await
            .unwrap();

    sqlx::query("UPDATE statuses SET poll_id=NULL WHERE id=$1")
        .bind(local_status_id)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM polls WHERE id=$1")
        .bind(poll_id)
        .execute(&pool)
        .await
        .unwrap();
    cleanup(&pool, &fixture).await;
    assert_eq!(counts, (vec![0, 1], 1, Some(1)), "{outcome:?}");
}

/// `next if target_account.suspended? || target_account.permanently_deleted?`: a report about an
/// account whose deletion is done is dropped, as one about a suspended account is.
#[tokio::test]
async fn a_flag_against_a_deleted_account_is_dropped() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    let Some(mut redis) = redis().await else {
        return;
    };
    let fixture = fixture();
    let seed = seed_of(&fixture);
    seed_rows(&pool, &fixture).await;

    let local_account_id = fixture["seed"]["follower_id"].as_i64().unwrap();
    let local_username = fixture["seed"]["follower_username"].as_str().unwrap();
    let web_domain = fixture["seed"]["web_domain"].as_str().unwrap();
    let local_domain = fixture["seed"]["local_domain"].as_str().unwrap();
    let follower_uri = format!("https://{web_domain}/users/{local_username}");
    let flag = |n: u32| {
        serde_json::json!({
            "@context": "https://www.w3.org/ns/activitystreams",
            "id": format!("{}#flags/{n}", seed.sender_uri),
            "type": "Flag",
            "actor": seed.sender_uri,
            "content": "flagged",
            "object": [follower_uri],
        })
        .to_string()
    };
    let reports = |pool: sqlx::PgPool| async move {
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM reports WHERE target_account_id=$1")
            .bind(local_account_id)
            .fetch_one(&pool)
            .await
            .unwrap()
    };
    sqlx::query("DELETE FROM reports WHERE target_account_id=$1")
        .bind(local_account_id)
        .execute(&pool)
        .await
        .unwrap();

    let renderer = renderer(local_domain);
    let config = MastodonConfig::default();
    let loader = NoRemoteContexts;
    let verifier = RefusingVerifier;
    let paperclip_options: mastodon::support::paperclip::attachment::Options =
        mastodon::config::paperclip::resolve(
            mastodon::config::env::process(),
            mastodon::config::env::RailsEnv::Test,
            "/srv/mastodon",
        );
    let store = mastodon::support::paperclip::storage::Backend::Filesystem;
    let storage = mastodon::models::concerns::attachmentable::Storage {
        options: &paperclip_options,
        store: &store,
    };
    let environment = mastodon::app::lib::request::Environment {
        user_agent: "Mastodon/test".to_owned(),
        transport: mastodon::app::lib::request::Transport::default(),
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
        ffprobe_binary: std::path::Path::new("ffprobe"),
        binaries: &BINARIES,
        s3_permissions: "public-read",
        cache_buster_enabled: false,
        date: &date,
        now: chrono::Utc::now(),
    };

    let mut counts = Vec::new();
    for (n, deleted) in [(1, true), (2, false)] {
        sqlx::query(
            "UPDATE accounts SET requested_deletion_at = CASE WHEN $2 THEN now() END WHERE id=$1",
        )
        .bind(local_account_id)
        .bind(deleted)
        .execute(&pool)
        .await
        .unwrap();
        processing_worker::perform(
            &verifier,
            &mut context,
            &storage,
            seed.sender_id,
            &flag(n),
            None,
            "Account",
        )
        .await
        .unwrap();
        counts.push(reports(pool.clone()).await);
    }

    sqlx::query("DELETE FROM reports WHERE target_account_id=$1")
        .bind(local_account_id)
        .execute(&pool)
        .await
        .unwrap();
    cleanup(&pool, &fixture).await;
    assert_eq!(counts, [0, 1]);
}

#[tokio::test]
async fn remove_deliveries_delete_each_upstream_target() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    let Some(mut redis) = redis().await else {
        return;
    };
    let fixture = fixture();
    let seed = seed_of(&fixture);
    seed_rows(&pool, &fixture).await;

    const PIN: i64 = 116_997_180_883_459_901;
    const TAG: i64 = 116_997_180_883_459_902;
    const FEATURED_TAG: i64 = 116_997_180_883_459_903;
    const COLLECTION: i64 = 116_997_180_883_459_904;
    const COLLECTION_CHILD: i64 = 116_997_180_883_459_905;
    const ITEM_COLLECTION: i64 = 116_997_180_883_459_906;
    const ITEM: i64 = 116_997_180_883_459_907;

    let status_id = seed.known_status_id;
    let featured_url = format!("{}/featured", seed.sender_uri);
    let collections_url = format!("{}/collections", seed.sender_uri);
    let collection_uri = format!("{collections_url}/one");
    let item_collection_uri = format!("{collections_url}/two");
    let collection_child_uri = format!("{collection_uri}/items/one");
    let item_uri = format!("{item_collection_uri}/items/two");

    sqlx::query(
        "UPDATE accounts SET featured_collection_url = $2, collections_url = $3 WHERE id = $1",
    )
    .bind(seed.sender_id)
    .bind(&featured_url)
    .bind(&collections_url)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO status_pins (id, account_id, status_id, created_at, updated_at) \
         VALUES ($1, $2, $3, now(), now())",
    )
    .bind(PIN)
    .bind(seed.sender_id)
    .bind(status_id)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO tags (id, name, created_at, updated_at) VALUES ($1, 'removeme', now(), now())",
    )
    .bind(TAG)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO featured_tags \
         (id, account_id, tag_id, name, statuses_count, created_at, updated_at) \
         VALUES ($1, $2, $3, 'RemoveMe', 0, now(), now())",
    )
    .bind(FEATURED_TAG)
    .bind(seed.sender_id)
    .bind(TAG)
    .execute(&pool)
    .await
    .unwrap();
    for (id, uri) in [
        (COLLECTION, collection_uri.as_str()),
        (ITEM_COLLECTION, item_collection_uri.as_str()),
    ] {
        sqlx::query(
            "INSERT INTO collections \
             (id, account_id, name, discoverable, local, sensitive, item_count, uri, created_at, updated_at) \
             VALUES ($1, $2, 'remove', false, false, false, 1, $3, now(), now())",
        )
        .bind(id)
        .bind(seed.sender_id)
        .bind(uri)
        .execute(&pool)
        .await
        .unwrap();
    }
    for (id, collection_id, uri) in [
        (COLLECTION_CHILD, COLLECTION, collection_child_uri.as_str()),
        (ITEM, ITEM_COLLECTION, item_uri.as_str()),
    ] {
        sqlx::query(
            "INSERT INTO collection_items \
             (id, collection_id, account_id, uri, object_uri, position, state, created_at, updated_at) \
             VALUES ($1, $2, $3, $4, $4, 1, 1, now(), now())",
        )
        .bind(id)
        .bind(collection_id)
        .bind(seed.sender_id)
        .bind(uri)
        .execute(&pool)
        .await
        .unwrap();
    }

    let renderer = renderer(fixture["seed"]["local_domain"].as_str().unwrap());
    let config = MastodonConfig::default();
    let loader = NoRemoteContexts;
    let verifier = RefusingVerifier;
    let paperclip_options: mastodon::support::paperclip::attachment::Options =
        mastodon::config::paperclip::resolve(
            mastodon::config::env::process(),
            mastodon::config::env::RailsEnv::Test,
            "/srv/mastodon",
        );
    let store = mastodon::support::paperclip::storage::Backend::Filesystem;
    let storage = mastodon::models::concerns::attachmentable::Storage {
        options: &paperclip_options,
        store: &store,
    };
    let environment = mastodon::app::lib::request::Environment {
        user_agent: "Mastodon/test".to_owned(),
        transport: mastodon::app::lib::request::Transport::default(),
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
        ffprobe_binary: std::path::Path::new("ffprobe"),
        binaries: &BINARIES,
        s3_permissions: "public-read",
        cache_buster_enabled: false,
        date: &date,
        now: chrono::Utc::now(),
    };

    let activities = [
        serde_json::json!({
            "@context": "https://www.w3.org/ns/activitystreams",
            "id": "https://remote.example/remove/pin",
            "type": "Remove",
            "actor": &seed.sender_uri,
            "object": &seed.known_status_uri,
            "target": &featured_url,
        }),
        serde_json::json!({
            "@context": "https://www.w3.org/ns/activitystreams",
            "id": "https://remote.example/remove/tag",
            "type": "Remove",
            "actor": &seed.sender_uri,
            "object": { "type": "Hashtag", "name": "#RemoveMe" },
            "target": &featured_url,
        }),
        serde_json::json!({
            "@context": "https://www.w3.org/ns/activitystreams",
            "id": "https://remote.example/remove/collection",
            "type": "Remove",
            "actor": &seed.sender_uri,
            "object": &collection_uri,
            "target": &collections_url,
        }),
        serde_json::json!({
            "@context": "https://www.w3.org/ns/activitystreams",
            "id": "https://remote.example/remove/item",
            "type": "Remove",
            "actor": &seed.sender_uri,
            "object": &item_uri,
            "target": &item_collection_uri,
        }),
    ];
    let expected = [PIN, FEATURED_TAG, COLLECTION, ITEM];

    for (activity, expected_id) in activities.into_iter().zip(expected) {
        let outcome = processing_worker::perform(
            &verifier,
            &mut context,
            &storage,
            seed.sender_id,
            &activity.to_string(),
            None,
            "Account",
        )
        .await
        .unwrap();
        let processing_worker::Outcome::Processed(
            mastodon::app::services::activitypub_process_activity_service::Outcome::Processed(
                items,
            ),
        ) = outcome
        else {
            panic!("Remove was not processed: {outcome:?}");
        };
        let [ItemOutcome::Remove(removed)] = items.as_slice() else {
            panic!("Remove did not dispatch: {items:?}");
        };
        let removed_id = match removed {
            mastodon::app::lib::activitypub::activity::remove::Outcome::RemovedPin(id)
            | mastodon::app::lib::activitypub::activity::remove::Outcome::RemovedFeaturedTag(id)
            | mastodon::app::lib::activitypub::activity::remove::Outcome::RemovedCollection(id)
            | mastodon::app::lib::activitypub::activity::remove::Outcome::RemovedCollectionItem(
                id,
            ) => *id,
            other => panic!("Remove did not delete its target: {other:?}"),
        };
        assert_eq!(removed_id, expected_id);
    }

    for (table, id) in [
        ("status_pins", PIN),
        ("featured_tags", FEATURED_TAG),
        ("collections", COLLECTION),
        ("collection_items", COLLECTION_CHILD),
        ("collection_items", ITEM),
    ] {
        let exists: bool = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT EXISTS(SELECT 1 FROM {table} WHERE id = $1)"
        )))
        .bind(id)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert!(!exists, "{table} {id} survived Remove");
    }

    sqlx::query("DELETE FROM collections WHERE id = $1")
        .bind(ITEM_COLLECTION)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM tags WHERE id = $1")
        .bind(TAG)
        .execute(&pool)
        .await
        .unwrap();
    cleanup(&pool, &fixture).await;
}

#[tokio::test]
async fn block_deliveries_match_creation_refresh_teardown_and_prior_undo() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    let Some(mut redis) = redis().await else {
        return;
    };
    let fixture = fixture();
    let seed = seed_of(&fixture);
    seed_rows(&pool, &fixture).await;

    let target_id = seed.follower_id;
    let target_username = fixture["seed"]["follower_username"].as_str().unwrap();
    let domain = fixture["seed"]["local_domain"].as_str().unwrap();
    let target_uri = format!("https://{domain}/users/{target_username}");
    sqlx::query(
        "DELETE FROM follows WHERE \
         (account_id = $1 AND target_account_id = $2) OR \
         (account_id = $2 AND target_account_id = $1)",
    )
    .bind(seed.sender_id)
    .bind(target_id)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("DELETE FROM blocks WHERE account_id = $1 AND target_account_id = $2")
        .bind(seed.sender_id)
        .bind(target_id)
        .execute(&pool)
        .await
        .unwrap();

    let renderer = renderer(domain);
    let config = MastodonConfig::default();
    let loader = NoRemoteContexts;
    let paperclip_options: mastodon::support::paperclip::attachment::Options =
        mastodon::config::paperclip::resolve(
            mastodon::config::env::process(),
            mastodon::config::env::RailsEnv::Test,
            "/srv/mastodon",
        );
    let store = mastodon::support::paperclip::storage::Backend::Filesystem;
    let storage = mastodon::models::concerns::attachmentable::Storage {
        options: &paperclip_options,
        store: &store,
    };
    let environment = mastodon::app::lib::request::Environment {
        user_agent: "Mastodon/test".to_owned(),
        transport: mastodon::app::lib::request::Transport::default(),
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
        ffprobe_binary: std::path::Path::new("ffprobe"),
        binaries: &BINARIES,
        s3_permissions: "public-read",
        cache_buster_enabled: false,
        date: &date,
        now: chrono::Utc::now(),
    };

    async fn deliver(
        verifier: &RefusingVerifier,
        context: &mut Context<'_>,
        storage: &mastodon::models::concerns::attachmentable::Storage<'_>,
        actor_id: i64,
        actor_uri: &str,
        target_uri: &str,
        id: &str,
    ) -> mastodon::app::lib::activitypub::activity::block::Outcome {
        let body = serde_json::json!({
            "@context": "https://www.w3.org/ns/activitystreams",
            "id": id,
            "type": "Block",
            "actor": actor_uri,
            "object": target_uri,
        })
        .to_string();
        let outcome = processing_worker::perform(
            verifier, context, storage, actor_id, &body, None, "Account",
        )
        .await
        .unwrap();
        let processing_worker::Outcome::Processed(
            mastodon::app::services::activitypub_process_activity_service::Outcome::Processed(
                items,
            ),
        ) = outcome
        else {
            panic!("Block was not processed: {outcome:?}");
        };
        let [ItemOutcome::Block(outcome)] = items.as_slice() else {
            panic!("Block did not dispatch: {items:?}");
        };
        *outcome
    }

    let first_id = "https://remote.example/blocks/one";
    assert!(matches!(
        deliver(
            &RefusingVerifier,
            &mut context,
            &storage,
            seed.sender_id,
            &seed.sender_uri,
            &target_uri,
            first_id,
        )
        .await,
        mastodon::app::lib::activitypub::activity::block::Outcome::Created(_)
    ));
    let first = Block::find_by_pair(&pool, seed.sender_id, target_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(first.uri.as_deref(), Some(first_id));

    let second_id = "https://remote.example/blocks/two";
    assert_eq!(
        deliver(
            &RefusingVerifier,
            &mut context,
            &storage,
            seed.sender_id,
            &seed.sender_uri,
            &target_uri,
            second_id,
        )
        .await,
        mastodon::app::lib::activitypub::activity::block::Outcome::Updated(first.id)
    );
    assert_eq!(
        Block::find_by_pair(&pool, seed.sender_id, target_id)
            .await
            .unwrap()
            .unwrap()
            .uri
            .as_deref(),
        Some(second_id)
    );
    first.destroy(&pool, context.redis).await.unwrap();

    const FOLLOW_ONE: i64 = 116_997_180_883_459_921;
    sqlx::query(
        "INSERT INTO follows \
         (id, account_id, target_account_id, uri, created_at, updated_at) \
         VALUES ($1, $2, $3, 'https://local.example/follows/one', now(), now())",
    )
    .bind(FOLLOW_ONE)
    .bind(target_id)
    .bind(seed.sender_id)
    .execute(&pool)
    .await
    .unwrap();
    assert!(matches!(
        deliver(
            &RefusingVerifier,
            &mut context,
            &storage,
            seed.sender_id,
            &seed.sender_uri,
            &target_uri,
            "https://remote.example/blocks/three",
        )
        .await,
        mastodon::app::lib::activitypub::activity::block::Outcome::Created(_)
    ));
    assert!(
        mastodon::models::follow::Follow::find_by_pair(&pool, target_id, seed.sender_id)
            .await
            .unwrap()
            .is_none()
    );
    Block::find_by_pair(&pool, seed.sender_id, target_id)
        .await
        .unwrap()
        .unwrap()
        .destroy(&pool, context.redis)
        .await
        .unwrap();

    const FOLLOW_TWO: i64 = 116_997_180_883_459_922;
    let undone_id = "https://remote.example/blocks/four";
    sqlx::query(
        "INSERT INTO follows \
         (id, account_id, target_account_id, uri, created_at, updated_at) \
         VALUES ($1, $2, $3, 'https://local.example/follows/two', now(), now())",
    )
    .bind(FOLLOW_TWO)
    .bind(target_id)
    .bind(seed.sender_id)
    .execute(&pool)
    .await
    .unwrap();
    let tombstone = format!("delete_upon_arrival:{}:{undone_id}", seed.sender_id);
    let _: () = redis::cmd("SETEX")
        .arg(&tombstone)
        .arg(21_600)
        .arg("true")
        .query_async(context.redis)
        .await
        .unwrap();
    assert_eq!(
        deliver(
            &RefusingVerifier,
            &mut context,
            &storage,
            seed.sender_id,
            &seed.sender_uri,
            &target_uri,
            undone_id,
        )
        .await,
        mastodon::app::lib::activitypub::activity::block::Outcome::DeletedFirst
    );
    assert!(
        mastodon::models::follow::Follow::find_by_pair(&pool, target_id, seed.sender_id)
            .await
            .unwrap()
            .is_none()
    );
    assert!(Block::find_by_pair(&pool, seed.sender_id, target_id)
        .await
        .unwrap()
        .is_none());
    let _: () = redis::cmd("DEL")
        .arg(tombstone)
        .query_async(context.redis)
        .await
        .unwrap();

    cleanup(&pool, &fixture).await;
}

#[tokio::test]
async fn the_delete_tombstone_matches_rails() {
    let Some(mut redis) = redis().await else {
        return;
    };
    let fixture = fixture();
    let seed = seed_of(&fixture);
    let expected = &fixture["delete_tombstone"];

    let uri = "https://remote.example/s/gone";
    let sender = Activity::new(
        serde_json::json!({ "type": "Delete" }),
        ActivityAccount {
            id: seed.sender_id,
            uri: seed.sender_uri.clone(),
        },
        ActivityOptions::default(),
    );
    let other = Activity::new(
        serde_json::json!({ "type": "Delete" }),
        ActivityAccount {
            id: seed.other_id,
            uri: seed.other_uri.clone(),
        },
        ActivityOptions::default(),
    );

    assert_eq!(
        sender.delete_upon_arrival_key(uri),
        expected["key"].as_str().unwrap()
    );

    let _: () = redis::cmd("DEL")
        .arg(sender.delete_upon_arrival_key(uri))
        .query_async(&mut redis)
        .await
        .expect("del");

    assert_eq!(
        sender
            .delete_arrived_first(&mut redis, uri)
            .await
            .expect("exists"),
        expected["before"].as_bool().unwrap()
    );

    sender.delete_later(&mut redis, uri).await.expect("setex");

    assert_eq!(
        sender
            .delete_arrived_first(&mut redis, uri)
            .await
            .expect("exists"),
        expected["after"].as_bool().unwrap()
    );
    assert_eq!(
        other
            .delete_arrived_first(&mut redis, uri)
            .await
            .expect("exists"),
        expected["other_account_sees_it"].as_bool().unwrap(),
        "the tombstone key is scoped to the SENDING account"
    );

    let stored: String = redis::cmd("GET")
        .arg(sender.delete_upon_arrival_key(uri))
        .query_async(&mut redis)
        .await
        .expect("get");
    assert_eq!(stored, expected["stored"].as_str().unwrap());

    let ttl: i64 = redis::cmd("TTL")
        .arg(sender.delete_upon_arrival_key(uri))
        .query_async(&mut redis)
        .await
        .expect("ttl");
    let recorded = expected["ttl"].as_i64().unwrap();
    assert!(
        (ttl - recorded).abs() <= 2,
        "ttl {ttl} is not the recorded {recorded}"
    );

    let _: () = redis::cmd("DEL")
        .arg(sender.delete_upon_arrival_key(uri))
        .query_async(&mut redis)
        .await
        .expect("del");
}

async fn seed_rows(pool: &PgPool, fixture: &Value) {
    cleanup(pool, fixture).await;
    let seed = &fixture["seed"];
    let int = |key: &str| seed[key].as_i64().expect(key);
    let string = |key: &str| seed[key].as_str().expect(key);

    for (id, username, domain, uri, inbox) in [
        (
            int("sender_id"),
            "apactalice",
            Some("remote.example"),
            string("sender_uri"),
            Some("https://remote.example/users/apactalice/inbox"),
        ),
        (
            int("follower_id"),
            string("follower_username"),
            None,
            "",
            None,
        ),
        (
            int("older_follower_id"),
            string("older_follower_username"),
            None,
            "",
            None,
        ),
        (
            int("other_id"),
            "apactother",
            Some("other.example"),
            string("other_uri"),
            None,
        ),
    ] {
        sqlx::query(
            "INSERT INTO accounts (id, username, domain, uri, inbox_url, created_at, updated_at) \
             VALUES ($1, $2, $3, NULLIF($4, ''), COALESCE($5, ''), now(), now())",
        )
        .bind(id)
        .bind(username)
        .bind(domain)
        .bind(uri)
        .bind(inbox)
        .execute(pool)
        .await
        .expect("seed account");
    }

    for (id, account_id, target_id, uri) in [
        (
            int("older_follow_id"),
            int("older_follower_id"),
            int("sender_id"),
            None,
        ),
        (
            int("newer_follow_id"),
            int("follower_id"),
            int("sender_id"),
            None,
        ),
        (
            int("inbound_follow_id"),
            int("other_id"),
            int("sender_id"),
            Some(string("inbound_follow_uri")),
        ),
        (
            int("decoy_follow_id"),
            int("sender_id"),
            int("other_id"),
            Some(string("decoy_follow_uri")),
        ),
    ] {
        sqlx::query(
            "INSERT INTO follows (id, account_id, target_account_id, uri, created_at, updated_at) \
             VALUES ($1, $2, $3, $4, now(), now())",
        )
        .bind(id)
        .bind(account_id)
        .bind(target_id)
        .bind(uri)
        .execute(pool)
        .await
        .expect("seed follow");
    }

    for (id, account_id, target_id, uri) in [
        (
            int("follow_request_id"),
            int("other_id"),
            int("sender_id"),
            string("follow_request_uri"),
        ),
        (
            int("decoy_follow_request_id"),
            int("sender_id"),
            int("other_id"),
            string("decoy_follow_request_uri"),
        ),
    ] {
        sqlx::query(
            "INSERT INTO follow_requests (id, account_id, target_account_id, uri, created_at, updated_at) \
             VALUES ($1, $2, $3, $4, now(), now())",
        )
        .bind(id)
        .bind(account_id)
        .bind(target_id)
        .bind(uri)
        .execute(pool)
        .await
        .expect("seed follow request");
    }

    for (id, account_id, uri) in [
        (
            int("known_status_id"),
            int("sender_id"),
            string("known_status_uri"),
        ),
        (
            int("quoting_status_id"),
            int("other_id"),
            string("quoting_status_uri"),
        ),
        (
            int("other_own_status_id"),
            int("sender_id"),
            string("other_own_status_uri"),
        ),
        (
            int("foreign_quoting_id"),
            int("other_id"),
            string("foreign_quoting_uri"),
        ),
    ] {
        sqlx::query(
            "INSERT INTO statuses (id, account_id, uri, text, created_at, updated_at) \
             VALUES ($1, $2, $3, 'seed', now(), now())",
        )
        .bind(id)
        .bind(account_id)
        .bind(uri)
        .execute(pool)
        .await
        .expect("seed status");
    }

    sqlx::query(
        "INSERT INTO statuses (id, account_id, uri, text, created_at, updated_at) \
         VALUES ($1, $2, NULL, 'seed', now(), now())",
    )
    .bind(int("foreign_quoted_id"))
    .bind(int("follower_id"))
    .execute(pool)
    .await
    .expect("seed foreign quoted status");

    sqlx::query(
        "INSERT INTO statuses (id, account_id, uri, text, created_at, updated_at) \
         VALUES ($1, $2, NULL, 'decoy', now(), now())",
    )
    .bind(int("decoy_quoting_id"))
    .bind(int("follower_id"))
    .execute(pool)
    .await
    .expect("seed decoy quoting status");

    for (id, status_id, quoted_status_id, quoted_account_id, activity_uri) in [
        (
            int("quote_id"),
            int("quoting_status_id"),
            int("known_status_id"),
            int("sender_id"),
            string("quote_activity_uri"),
        ),
        (
            int("foreign_quote_id"),
            int("foreign_quoting_id"),
            int("foreign_quoted_id"),
            int("follower_id"),
            "https://other.example/qr/2",
        ),
        (
            int("decoy_quote_id"),
            int("decoy_quoting_id"),
            int("decoy_quote_quoted_status_id"),
            int("decoy_quote_quoted_account_id"),
            string("decoy_quote_activity_uri"),
        ),
    ] {
        sqlx::query(
            "INSERT INTO quotes (id, status_id, account_id, quoted_status_id, quoted_account_id, activity_uri, state, created_at, updated_at) \
             VALUES ($1, $2, $3, $4, $5, $6, 0, now(), now())",
        )
        .bind(id)
        .bind(status_id)
        .bind(int("other_id"))
        .bind(quoted_status_id)
        .bind(quoted_account_id)
        .bind(activity_uri)
        .execute(pool)
        .await
        .expect("seed quote");
    }

    for (id, account_id, local, uri) in [
        (int("collection_id"), int("follower_id"), true, None),
        (int("decoy_collection_id"), int("follower_id"), true, None),
        (int("nil_uri_collection_id"), int("follower_id"), true, None),
        (
            int("remote_collection_id"),
            int("other_id"),
            false,
            Some("https://other.example/c/1"),
        ),
    ] {
        sqlx::query(
            "INSERT INTO collections (id, account_id, name, discoverable, local, sensitive, item_count, uri, created_at, updated_at) \
             VALUES ($1, $2, 'c', false, $3, false, 0, $4, now(), now())",
        )
        .bind(id)
        .bind(account_id)
        .bind(local)
        .bind(uri)
        .execute(pool)
        .await
        .expect("seed collection");
    }

    for (id, collection_id, activity_uri, uri) in [
        (
            int("collection_item_id"),
            int("collection_id"),
            string("collection_item_activity_uri"),
            None,
        ),
        (
            int("remote_item_id"),
            int("remote_collection_id"),
            string("remote_item_activity_uri"),
            Some("https://other.example/ci/2"),
        ),
    ] {
        sqlx::query(
            "INSERT INTO collection_items (id, collection_id, account_id, activity_uri, uri, object_uri, position, state, created_at, updated_at) \
             VALUES ($1, $2, $3, $4, $5, $6, 1, 0, now(), now())",
        )
        .bind(id)
        .bind(collection_id)
        .bind(int("sender_id"))
        .bind(activity_uri)
        .bind(uri)
        .bind(string("known_status_uri"))
        .execute(pool)
        .await
        .expect("seed collection item");
    }

    sqlx::query(
        "INSERT INTO collection_items (id, collection_id, account_id, activity_uri, object_uri, position, state, created_at, updated_at) \
         VALUES ($1, $2, $3, $4, $5, 1, 0, now(), now())",
    )
    .bind(int("decoy_item_id"))
    .bind(int("decoy_collection_id"))
    .bind(int("other_id"))
    .bind(string("decoy_item_activity_uri"))
    .bind(string("known_status_uri"))
    .execute(pool)
    .await
    .expect("seed decoy collection item");

    sqlx::query(
        "INSERT INTO collection_items (id, collection_id, account_id, activity_uri, object_uri, position, state, created_at, updated_at) \
         VALUES ($1, $2, $3, NULL, $4, 1, 0, now(), now())",
    )
    .bind(int("nil_uri_item_id"))
    .bind(int("nil_uri_collection_id"))
    .bind(int("sender_id"))
    .bind(string("known_status_uri"))
    .execute(pool)
    .await
    .expect("seed nil-uri collection item");

    for relay in seed["relays"].as_array().expect("relay seeds") {
        let text = |key: &str| relay[key].as_str().expect(key).to_owned();
        let number = |key: &str| relay[key].as_i64().expect(key);
        sqlx::query(
            "INSERT INTO accounts (id, username, domain, uri, inbox_url, actor_type, created_at, updated_at) \
             VALUES ($1, $2, $3, $4, $5, 'Application', now(), now())",
        )
        .bind(number("account_id"))
        .bind(text("username"))
        .bind(text("domain"))
        .bind(text("uri"))
        .bind(text("inbox_url"))
        .execute(pool)
        .await
        .expect("seed relay actor");
        sqlx::query(
            "INSERT INTO relays (account_id, uri, inbox_url, state, direction, created_at, updated_at) \
             VALUES ($1, $2, $3, $4, $5, now(), now())",
        )
        .bind(number("account_id"))
        .bind(text("uri"))
        .bind(text("inbox_url"))
        .bind(number("state") as i32)
        .bind(number("direction") as i32)
        .execute(pool)
        .await
        .expect("seed relay");
    }
}

async fn cleanup(pool: &PgPool, fixture: &Value) {
    let seed = &fixture["seed"];
    for username in ["apactalice", "apactfollower", "apactmention", "apactother"] {
        let _ = sqlx::query(
            "DELETE FROM collection_items WHERE account_id IN (SELECT id FROM accounts WHERE username = $1)",
        )
        .bind(username)
        .execute(pool)
        .await;
        for table in ["quotes", "collections", "statuses"] {
            let _ = sqlx::query(sqlx::AssertSqlSafe(format!(
                "DELETE FROM {table} WHERE account_id IN (SELECT id FROM accounts WHERE username = $1)"
            )))
            .bind(username)
            .execute(pool)
            .await;
        }
        for (table, column) in [
            ("follows", "account_id"),
            ("follows", "target_account_id"),
            ("follow_requests", "account_id"),
            ("follow_requests", "target_account_id"),
        ] {
            let _ = sqlx::query(sqlx::AssertSqlSafe(format!(
                "DELETE FROM {table} WHERE {column} IN (SELECT id FROM accounts WHERE username = $1)"
            )))
            .bind(username)
            .execute(pool)
            .await;
        }
        let _ = sqlx::query("DELETE FROM accounts WHERE username = $1")
            .bind(username)
            .execute(pool)
            .await;
    }

    let int = |key: &str| seed[key].as_i64().expect(key);

    for relay in seed["relays"].as_array().into_iter().flatten() {
        let _ = sqlx::query("DELETE FROM relays WHERE uri = $1")
            .bind(relay["uri"].as_str())
            .execute(pool)
            .await;
        let _ = sqlx::query("DELETE FROM accounts WHERE uri = $1")
            .bind(relay["uri"].as_str())
            .execute(pool)
            .await;
    }
    for (table, ids) in [
        (
            "collection_items",
            vec![
                int("collection_item_id"),
                int("remote_item_id"),
                int("decoy_item_id"),
                int("nil_uri_item_id"),
            ],
        ),
        (
            "collections",
            vec![
                int("collection_id"),
                int("remote_collection_id"),
                int("decoy_collection_id"),
                int("nil_uri_collection_id"),
            ],
        ),
        (
            "quotes",
            vec![
                int("quote_id"),
                int("foreign_quote_id"),
                int("decoy_quote_id"),
            ],
        ),
        (
            "statuses",
            vec![
                int("known_status_id"),
                int("quoting_status_id"),
                int("other_own_status_id"),
                int("foreign_quoting_id"),
                int("foreign_quoted_id"),
                int("decoy_quoting_id"),
            ],
        ),
        (
            "follow_requests",
            vec![int("follow_request_id"), int("decoy_follow_request_id")],
        ),
        (
            "follows",
            vec![
                int("older_follow_id"),
                int("newer_follow_id"),
                int("inbound_follow_id"),
                int("decoy_follow_id"),
            ],
        ),
        (
            "accounts",
            vec![
                int("sender_id"),
                int("follower_id"),
                int("older_follower_id"),
                int("other_id"),
            ],
        ),
    ] {
        for id in ids {
            let _ = sqlx::query(sqlx::AssertSqlSafe(format!(
                "DELETE FROM {table} WHERE id = $1"
            )))
            .bind(id)
            .execute(pool)
            .await;
        }
    }
}
