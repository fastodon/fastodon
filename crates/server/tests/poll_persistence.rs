use chrono::{Duration as ChronoDuration, Utc};
use mastodon::models::poll::{NewPoll, PollChanges, PollRow};
use mastodon::models::poll_vote::NewPollVote;
use redis::AsyncCommands;
use sqlx::PgPool;

const OWNER: i64 = 9_680_000_001;
const VOTER: i64 = 9_680_000_002;
const STATUS: i64 = 9_680_000_003;

async fn connect() -> Option<(PgPool, redis::aio::ConnectionManager)> {
    crate::support::db::pg_and_redis("redis://127.0.0.1:6379").await
}

async fn cleanup(pool: &PgPool) {
    let poll_ids: Vec<i64> = sqlx::query_scalar("SELECT id FROM polls WHERE status_id=$1")
        .bind(STATUS)
        .fetch_all(pool)
        .await
        .unwrap_or_default();
    let _ = sqlx::query("DELETE FROM poll_votes WHERE poll_id=ANY($1)")
        .bind(&poll_ids)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM polls WHERE id=ANY($1)")
        .bind(&poll_ids)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM statuses WHERE id=$1")
        .bind(STATUS)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id=ANY($1)")
        .bind([OWNER, VOTER])
        .execute(pool)
        .await;
}

#[tokio::test]
async fn poll_persistence_votes_validation_order_and_cache_callback_are_wired() {
    let Some((pool, mut redis)) = connect().await else {
        eprintln!("skipping: PostgreSQL or Redis unavailable");
        return;
    };
    cleanup(&pool).await;
    for (id, username) in [(OWNER, "poll-owner"), (VOTER, "poll-voter")] {
        sqlx::query(
            "INSERT INTO accounts (id,username,created_at,updated_at) VALUES ($1,$2,now(),now())",
        )
        .bind(id)
        .bind(username)
        .execute(&pool)
        .await
        .unwrap();
    }
    sqlx::query(
        "INSERT INTO statuses (id,account_id,text,created_at,updated_at) \
         VALUES ($1,$2,'',now(),now())",
    )
    .bind(STATUS)
    .bind(OWNER)
    .execute(&pool)
    .await
    .unwrap();

    let poll = PollRow::create(
        &pool,
        NewPoll {
            account_id: OWNER,
            status_id: STATUS,
            options: vec![" Yes ".to_owned(), "No".to_owned()],
            cached_tallies: Vec::new(),
            expires_at: Some((Utc::now() + ChronoDuration::hours(1)).naive_utc()),
            hide_totals: false,
            multiple: false,
            voters_count: None,
            votes_count: 7,
        },
    )
    .await
    .unwrap();
    assert_eq!(poll.options, ["Yes", "No"]);
    assert_eq!(poll.cached_tallies, [0, 0]);
    assert_eq!(
        poll.votes_count, 7,
        "votes_count is prepared before an empty tally is seeded"
    );
    assert!(poll.voted(&pool, OWNER).await.unwrap());
    assert!(!poll.voted(&pool, VOTER).await.unwrap());

    sqlx::query(
        "INSERT INTO poll_votes (poll_id,account_id,choice,created_at,updated_at) \
         VALUES ($1,$2,1,now(),now())",
    )
    .bind(poll.id)
    .bind(VOTER)
    .execute(&pool)
    .await
    .unwrap();
    assert!(poll.voted(&pool, VOTER).await.unwrap());
    assert_eq!(poll.own_votes(&pool, VOTER).await.unwrap(), [1]);
    assert_eq!(poll.voter_ids(&pool).await.unwrap(), [VOTER]);
    assert_eq!(poll.local_voter_ids(&pool).await.unwrap(), [VOTER]);

    let key = mastodon::config::cache::normalize_key(&format!("v3:statuses/{STATUS}"));
    let bare = format!("v3:statuses/{STATUS}");
    assert_eq!(key, format!("cache:v3:statuses/{STATUS}"));
    let _: () = redis.set(&key, "stale").await.unwrap();
    let _: () = redis.set(&bare, "stale").await.unwrap();
    let updated = poll
        .update(
            &pool,
            &mut redis,
            PollChanges {
                cached_tallies: Some(vec![2, 3]),
                ..Default::default()
            },
        )
        .await
        .unwrap()
        .unwrap();
    assert_eq!(updated.votes_count, 5);
    assert_eq!(
        redis.get::<_, Option<String>>(&key).await.unwrap(),
        None,
        "the NAMESPACED Rails.cache entry must be gone"
    );
    let _: () = redis.del(&bare).await.unwrap();

    let _: () = redis.set(&key, "stale").await.unwrap();
    let reset = updated.reset_votes(&pool, &mut redis).await.unwrap();
    assert_eq!(reset.cached_tallies, [0, 0]);
    assert_eq!(reset.votes_count, 0);
    assert_eq!(reset.voters_count, Some(0));
    assert!(reset.own_votes(&pool, VOTER).await.unwrap().is_empty());
    assert_eq!(redis.get::<_, Option<String>>(&key).await.unwrap(), None);

    let _: () = redis.set(&key, "stale").await.unwrap();
    let vote = NewPollVote {
        account_id: VOTER,
        choice: 1,
        poll_id: poll.id,
        uri: None,
    }
    .create(&pool, &mut redis, Utc::now().naive_utc())
    .await
    .unwrap();
    assert_eq!(vote.object_type(), "vote");
    let tallies: Vec<i64> = sqlx::query_scalar("SELECT cached_tallies FROM polls WHERE id=$1")
        .bind(poll.id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(tallies, [0, 1]);
    assert_eq!(redis.get::<_, Option<String>>(&key).await.unwrap(), None);
    let duplicate = NewPollVote {
        account_id: VOTER,
        choice: 0,
        poll_id: poll.id,
        uri: None,
    }
    .create(&pool, &mut redis, Utc::now().naive_utc())
    .await
    .unwrap_err();
    assert_eq!(
        duplicate.to_string(),
        "Validation failed: You have already voted on this poll"
    );

    cleanup(&pool).await;
}

/// `PollExpirationValidator` runs only when `expires_at` changes: a vote in a local poll's last
/// five minutes is counted.
#[tokio::test]
async fn a_poll_closing_soon_still_takes_votes() {
    const OWNER: i64 = 9_680_000_011;
    const VOTER: i64 = 9_680_000_012;
    const STATUS: i64 = 9_680_000_013;
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    let cleanup = |pool: PgPool| async move {
        for sql in [
            "DELETE FROM poll_votes WHERE poll_id IN (SELECT id FROM polls WHERE status_id=$1)",
            "DELETE FROM polls WHERE status_id=$1",
            "DELETE FROM statuses WHERE id=$1",
        ] {
            let _ = sqlx::query(sql).bind(STATUS).execute(&pool).await;
        }
        let _ = sqlx::query("DELETE FROM accounts WHERE id=ANY($1)")
            .bind([OWNER, VOTER])
            .execute(&pool)
            .await;
    };
    cleanup(pool.clone()).await;
    for (id, username) in [(OWNER, "closing-owner"), (VOTER, "closing-voter")] {
        sqlx::query(
            "INSERT INTO accounts (id,username,created_at,updated_at) VALUES ($1,$2,now(),now())",
        )
        .bind(id)
        .bind(username)
        .execute(&pool)
        .await
        .unwrap();
    }
    sqlx::query(
        "INSERT INTO statuses (id,account_id,text,created_at,updated_at) \
         VALUES ($1,$2,'',now(),now())",
    )
    .bind(STATUS)
    .bind(OWNER)
    .execute(&pool)
    .await
    .unwrap();
    let poll_id: i64 = sqlx::query_scalar(
        "INSERT INTO polls (account_id,status_id,options,cached_tallies,multiple,hide_totals,\
         votes_count,voters_count,expires_at,created_at,updated_at) \
         VALUES ($1,$2,'{yes,no}','{0,0}',FALSE,FALSE,0,0,\
         (now() AT TIME ZONE 'utc') + interval '2 minutes',now(),now()) RETURNING id",
    )
    .bind(OWNER)
    .bind(STATUS)
    .fetch_one(&pool)
    .await
    .unwrap();

    // The vote service bumps `voters_count` with `@poll.save`, which ran the validator here.
    let voter = mastodon::models::account::find(&pool, VOTER).await.unwrap();
    let poll = PollRow::find(&pool, poll_id).await.unwrap();
    let vote = mastodon::app::services::vote_service::call(
        &pool,
        &mut redis,
        &voter,
        &poll,
        &["1".to_owned()],
        &mastodon::app::lib::inline_renderer::Renderer::shared().ctx,
    )
    .await;
    let tallies: Vec<i64> = sqlx::query_scalar("SELECT cached_tallies FROM polls WHERE id=$1")
        .bind(poll_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    cleanup(pool.clone()).await;
    assert!(vote.is_ok(), "{:?}", vote.err());
    assert_eq!(tallies, [0, 1]);
}
