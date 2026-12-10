use mastodon::models::status::{self, Counter, StatusStat, Visibility};
use serde_json::Value;
use sqlx::PgPool;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/status_associations.json")).expect("fixture")
}

fn ids(cell: &Value) -> Vec<i64> {
    cell["value"]
        .as_array()
        .expect("an id array")
        .iter()
        .map(|id| id.as_i64().expect("an id"))
        .collect()
}

#[test]
fn promote_by_matches_rails() {
    let fixture = fixture();
    let corpus = fixture["promote_by"].as_array().unwrap();
    assert!(corpus.len() >= 10, "corpus shrank to {}", corpus.len());

    let mut reordered = 0;

    for row in corpus {
        let flags: Vec<bool> = row["input"]
            .as_array()
            .unwrap()
            .iter()
            .map(|flag| flag.as_bool().unwrap())
            .collect();
        let expected: Vec<usize> = row["output"]
            .as_array()
            .unwrap()
            .iter()
            .map(|index| index.as_u64().unwrap() as usize)
            .collect();

        let mut items: Vec<(bool, usize)> = flags.iter().copied().zip(0..).collect();
        status::promote_by(&mut items, |item| item.0);
        let actual: Vec<usize> = items.iter().map(|item| item.1).collect();

        if actual != (0..flags.len()).collect::<Vec<_>>() {
            reordered += 1;
        }
        assert_eq!(actual, expected, "promote_by({flags:?})");
    }

    assert!(
        reordered >= 4,
        "only {reordered} inputs were actually reordered — the corpus is degenerate"
    );
}

#[test]
fn ordered_media_attachments_matches_rails() {
    let fixture = fixture();
    let mut filtered = 0;
    let mut capped = 0;

    for row in fixture["ordered_media"].as_array().unwrap() {
        let attachment_ids: Vec<i64> = row["ids"]
            .as_array()
            .unwrap()
            .iter()
            .map(|id| id.as_i64().unwrap())
            .collect();
        let ordered: Option<Vec<i64>> = row["ordered"]
            .as_array()
            .map(|list| list.iter().map(|id| id.as_i64().unwrap()).collect());
        let expected: Vec<i64> = row["result"]
            .as_array()
            .unwrap()
            .iter()
            .map(|id| id.as_i64().unwrap())
            .collect();

        if let Some(order) = &ordered {
            if order.iter().any(|id| !attachment_ids.contains(id)) {
                filtered += 1;
            }
        }
        if attachment_ids.len() > 4 {
            capped += 1;
        }

        assert_eq!(
            status::ordered_media_attachments(&attachment_ids, ordered.as_deref()),
            expected,
            "ordered_media_attachments({attachment_ids:?}, {ordered:?})"
        );
    }

    assert!(filtered >= 1, "no row exercised the id-not-found filter");
    assert!(capped >= 2, "no row exercised the four-attachment cap");
}

#[test]
fn the_counter_updates_match_rails() {
    let fixture = fixture();
    let corpus = fixture["counters"].as_array().unwrap();
    assert!(corpus.len() >= 12, "corpus shrank to {}", corpus.len());

    let mut paired = 0;
    let mut floored = 0;

    for row in corpus {
        let counter = match row["key"].as_str().unwrap() {
            "favourites_count" => Counter::Favourites,
            "reblogs_count" => Counter::Reblogs,
            "replies_count" => Counter::Replies,
            "quotes_count" => Counter::Quotes,
            other => panic!("unexpected counter {other}"),
        };
        let value = row["value"].as_i64().unwrap();
        let local = row["local"].as_bool().unwrap();
        let stat = StatusStat {
            replies_count: value,
            reblogs_count: value,
            favourites_count: value,
            quotes_count: value,
            untrusted_favourites_count: row["untrusted_favourites"].as_i64(),
            untrusted_reblogs_count: row["untrusted_reblogs"].as_i64(),
        };

        let update = match row["direction"].as_str().unwrap() {
            "increment" => stat.increment(counter, local),
            _ => stat.decrement(counter, local),
        };

        let applied = row["applied"].as_object().unwrap();
        assert_eq!(
            applied.get(counter.column()).and_then(Value::as_i64),
            Some(update.value),
            "{row}"
        );

        let untrusted_column = match counter {
            Counter::Favourites => "untrusted_favourites_count",
            Counter::Reblogs => "untrusted_reblogs_count",
            _ => "",
        };
        assert_eq!(
            applied.get(untrusted_column).and_then(Value::as_i64),
            update.untrusted,
            "the untrusted pair for {row}"
        );

        if update.untrusted.is_some() {
            paired += 1;
        }
        if update.value == 0 && value == 0 && row["direction"] == "decrement" {
            floored += 1;
        }

        assert_eq!(
            applied.len(),
            if update.untrusted.is_some() { 2 } else { 1 },
            "{row}"
        );
    }

    assert!(paired >= 4, "only {paired} rows moved the untrusted pair");
    assert!(floored >= 2, "only {floored} rows exercised the zero floor");
}

#[test]
fn counter_caches_match_rails() {
    let fixture = fixture();
    let mut direct = 0;

    for row in fixture["counter_caches"].as_array().unwrap() {
        let visibility = Visibility::from_name(row["visibility"].as_str().unwrap()).unwrap();
        let mut record = mastodon::models::status::Status {
            visibility: Some(visibility),
            ..Default::default()
        };
        if row["reblog"].as_bool().unwrap() {
            record.reblog_of_id = Some(1);
        }
        if row["in_reply_to"].as_bool().unwrap() {
            record.in_reply_to_id = Some(2);
        }

        let caches = status::counter_caches(&record);
        assert_eq!(
            caches.account_statuses,
            row["account_statuses"].as_bool().unwrap(),
            "{row}"
        );
        assert_eq!(
            caches.reblog_reblogs,
            row["reblog_reblogs"].as_bool().unwrap(),
            "{row}"
        );
        assert_eq!(
            caches.thread_replies,
            row["thread_replies"].as_bool().unwrap(),
            "{row}"
        );

        if visibility == Visibility::Direct {
            direct += 1;
            assert!(!caches.account_statuses && !caches.reblog_reblogs && !caches.thread_replies);
        }
    }

    assert!(
        direct >= 4,
        "the direct-visibility short-circuit is untested"
    );
    let private_reply = mastodon::models::status::Status {
        visibility: Some(Visibility::Private),
        in_reply_to_id: Some(2),
        ..Default::default()
    };
    assert!(!status::counter_caches(&private_reply).thread_replies);
}

#[test]
fn carried_over_reply_to_account_id_matches_rails() {
    let fixture = fixture();
    let mut carried = 0;

    for row in fixture["carry_over"].as_array().unwrap() {
        let account_id = row["account_id"].as_i64().unwrap();
        let thread = status::ThreadFacts {
            id: 1,
            account_id: row["thread_account_id"].as_i64().unwrap(),
            in_reply_to_account_id: row["thread_reply_to"].as_i64(),
            is_reply: row["thread_is_reply"].as_bool().unwrap(),
            conversation_id: None,
            reblog_of_id: None,
        };
        let expected = row["result"].as_i64();
        let actual = status::carried_over_reply_to_account_id(&thread, account_id);

        if thread.account_id == account_id && thread.is_reply {
            carried += 1;
        }
        assert_eq!(actual, expected, "{row}");
    }

    assert!(
        carried >= 1,
        "no row exercised the self-reply carry-over, which is the whole point"
    );
}

#[tokio::test]
async fn the_threading_queries_match_rails() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    let fixture = fixture();
    let seed = &fixture["seed"];
    let int = |key: &str| seed[key].as_i64().expect(key);

    seed_rows(&pool, &fixture).await;

    for row in fixture["ancestors"].as_array().unwrap() {
        let id = row["id"].as_i64().unwrap();
        let limit = row["limit"].as_i64().unwrap();
        let in_reply_to_id: Option<i64> =
            sqlx::query_scalar("SELECT in_reply_to_id FROM statuses WHERE id = $1")
                .bind(id)
                .fetch_one(&pool)
                .await
                .expect("query");

        assert_eq!(
            status::ancestor_ids(&pool, in_reply_to_id, limit)
                .await
                .expect("query"),
            ids(&row["ids"]),
            "ancestor_ids({id}, {limit})"
        );
    }

    for row in fixture["descendants"].as_array().unwrap() {
        let id = row["id"].as_i64().unwrap();
        let limit = row["limit"].as_i64();
        let depth = row["depth"].as_i64();

        assert_eq!(
            status::descendant_ids(&pool, id, limit, depth)
                .await
                .expect("query"),
            ids(&row["ids"]),
            "descendant_ids({id}, {limit:?}, {depth:?})"
        );
    }

    for row in fixture["self_replies"].as_array().unwrap() {
        let id = row["id"].as_i64().unwrap();
        let limit = row["limit"].as_i64().unwrap();
        assert_eq!(
            status::self_replies(&pool, int("author_id"), id, limit)
                .await
                .expect("query"),
            ids(&row["ids"]),
            "self_replies({id}, {limit})"
        );
    }
    let all = status::self_replies(&pool, int("author_id"), int("root_id"), 10)
        .await
        .expect("query");
    assert!(all.contains(&int("unlisted_self_id")));
    assert!(!all.contains(&int("private_self_id")));

    for row in fixture["inbox_owners"].as_array().unwrap() {
        let id = row["id"].as_i64().unwrap();
        let direct = row["direct"].as_bool().unwrap();
        let expected: Vec<i64> = row["owners"]
            .as_array()
            .unwrap()
            .iter()
            .map(|id| id.as_i64().unwrap())
            .collect();

        let visibility = if direct {
            Some(Visibility::Direct)
        } else {
            Some(Visibility::Public)
        };
        assert_eq!(
            status::conversation_inbox_owners(&pool, id, int("author_id"), visibility, true)
                .await
                .expect("query"),
            expected,
            "inbox owners for {id}"
        );
    }

    cleanup(&pool).await;
}

async fn seed_rows(pool: &PgPool, fixture: &Value) {
    cleanup(pool).await;
    let seed = &fixture["seed"];
    let int = |key: &str| seed[key].as_i64().expect(key);

    for (id, username) in [
        (int("author_id"), "statassa"),
        (int("other_id"), "statassb"),
    ] {
        sqlx::query(
            "INSERT INTO accounts (id, username, domain, uri, created_at, updated_at) \
             VALUES ($1, $2, NULL, NULL, now(), now())",
        )
        .bind(id)
        .bind(username)
        .execute(pool)
        .await
        .expect("seed account");
    }

    for (id, account_id, in_reply_to_id, visibility) in [
        (int("root_id"), int("author_id"), None, 0_i32),
        (
            int("reply_other_id"),
            int("other_id"),
            Some(int("root_id")),
            0,
        ),
        (
            int("reply_self_id"),
            int("author_id"),
            Some(int("root_id")),
            0,
        ),
        (
            int("deep_id"),
            int("other_id"),
            Some(int("reply_other_id")),
            0,
        ),
        (
            int("unlisted_self_id"),
            int("author_id"),
            Some(int("root_id")),
            1,
        ),
        (
            int("private_self_id"),
            int("author_id"),
            Some(int("root_id")),
            2,
        ),
        (int("direct_id"), int("author_id"), None, 3),
    ] {
        sqlx::query(
            "INSERT INTO statuses (id, account_id, in_reply_to_id, text, visibility, created_at, updated_at) \
             VALUES ($1, $2, $3, 'seed', $4, now(), now())",
        )
        .bind(id)
        .bind(account_id)
        .bind(in_reply_to_id)
        .bind(visibility)
        .execute(pool)
        .await
        .expect("seed status");
    }

    sqlx::query(
        "INSERT INTO mentions (status_id, account_id, silent, created_at, updated_at) \
         VALUES ($1, $2, false, now(), now())",
    )
    .bind(int("direct_id"))
    .bind(int("other_id"))
    .execute(pool)
    .await
    .expect("seed mention");
}

async fn cleanup(pool: &PgPool) {
    for username in ["statassa", "statassb"] {
        let _ = sqlx::query(
            "DELETE FROM mentions WHERE status_id IN \
             (SELECT id FROM statuses WHERE account_id IN (SELECT id FROM accounts WHERE username = $1)) \
             OR account_id IN (SELECT id FROM accounts WHERE username = $1)",
        )
        .bind(username)
        .execute(pool)
        .await;
    }
    for _ in 0..4 {
        let _ = sqlx::query(
            "DELETE FROM statuses WHERE account_id IN \
             (SELECT id FROM accounts WHERE username IN ('statassa', 'statassb')) \
             AND id NOT IN (SELECT in_reply_to_id FROM statuses WHERE in_reply_to_id IS NOT NULL)",
        )
        .execute(pool)
        .await;
    }
    let _ = sqlx::query("DELETE FROM accounts WHERE username IN ('statassa', 'statassb')")
        .execute(pool)
        .await;
}
