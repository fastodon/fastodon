use mastodon::models::status_search::{indexable_ids, searchable_by};
use sqlx::PgPool;

const AUTHOR: i64 = 9_681_000_001;
const MENTIONED: i64 = 9_681_000_002;
const FAVOURITER: i64 = 9_681_000_003;
const REBLOGGER: i64 = 9_681_000_004;
const BOOKMARKER: i64 = 9_681_000_005;
const VOTER: i64 = 9_681_000_006;
const REMOTE: i64 = 9_681_000_007;
const DELETED_REBLOGGER: i64 = 9_681_000_008;
const STATUS: i64 = 9_681_000_101;
const REBLOG: i64 = 9_681_000_102;
const DELETED_REBLOG: i64 = 9_681_000_103;
const DELETED_STATUS: i64 = 9_681_000_104;
const POLL: i64 = 9_681_000_201;

async fn cleanup(pool: &PgPool) {
    let _ = sqlx::query("DELETE FROM poll_votes WHERE poll_id=$1")
        .bind(POLL)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM polls WHERE id=$1")
        .bind(POLL)
        .execute(pool)
        .await;
    for table in ["mentions", "favourites", "bookmarks"] {
        let _ = sqlx::query(sqlx::AssertSqlSafe(format!(
            "DELETE FROM {table} WHERE status_id=$1"
        )))
        .bind(STATUS)
        .execute(pool)
        .await;
    }
    let _ = sqlx::query("DELETE FROM statuses WHERE id=ANY($1)")
        .bind([STATUS, REBLOG, DELETED_REBLOG, DELETED_STATUS])
        .execute(pool)
        .await;
    let ids = [
        AUTHOR,
        MENTIONED,
        FAVOURITER,
        REBLOGGER,
        BOOKMARKER,
        VOTER,
        REMOTE,
        DELETED_REBLOGGER,
    ];
    let _ = sqlx::query("DELETE FROM accounts WHERE id=ANY($1)")
        .bind(&ids[..])
        .execute(pool)
        .await;
}

#[tokio::test]
async fn indexable_and_searchable_by_queries_are_wired() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    cleanup(&pool).await;
    for (id, domain) in [
        (AUTHOR, None),
        (MENTIONED, None),
        (FAVOURITER, None),
        (REBLOGGER, None),
        (BOOKMARKER, None),
        (VOTER, None),
        (REMOTE, Some("remote.example")),
        (DELETED_REBLOGGER, None),
    ] {
        sqlx::query(
            "INSERT INTO accounts \
             (id,username,domain,indexable,created_at,updated_at) \
             VALUES ($1,$2,$3,TRUE,now(),now())",
        )
        .bind(id)
        .bind(format!("status-search-{id}"))
        .bind(domain)
        .execute(&pool)
        .await
        .unwrap();
    }
    sqlx::query(
        "INSERT INTO statuses \
         (id,account_id,text,local,visibility,created_at,updated_at) \
         VALUES ($1,$2,'',TRUE,0,now(),now())",
    )
    .bind(STATUS)
    .bind(AUTHOR)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO statuses \
         (id,account_id,text,reblog_of_id,visibility,created_at,updated_at) \
         VALUES ($1,$2,'',$3,0,now(),now())",
    )
    .bind(REBLOG)
    .bind(REBLOGGER)
    .bind(STATUS)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO statuses \
         (id,account_id,text,reblog_of_id,visibility,deleted_at,created_at,updated_at) \
         VALUES ($1,$2,'',$3,0,now(),now(),now())",
    )
    .bind(DELETED_REBLOG)
    .bind(DELETED_REBLOGGER)
    .bind(STATUS)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO statuses \
         (id,account_id,text,local,visibility,deleted_at,created_at,updated_at) \
         VALUES ($1,$2,'',TRUE,0,now(),now(),now())",
    )
    .bind(DELETED_STATUS)
    .bind(AUTHOR)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO mentions (account_id,status_id,silent,created_at,updated_at) \
         VALUES ($1,$2,FALSE,now(),now()),($3,$2,TRUE,now(),now())",
    )
    .bind(MENTIONED)
    .bind(STATUS)
    .bind(REMOTE)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO favourites (account_id,status_id,created_at,updated_at) \
         VALUES ($1,$2,now(),now())",
    )
    .bind(FAVOURITER)
    .bind(STATUS)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO bookmarks (account_id,status_id,created_at,updated_at) \
         VALUES ($1,$2,now(),now())",
    )
    .bind(BOOKMARKER)
    .bind(STATUS)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO polls \
         (id,account_id,status_id,options,cached_tallies,created_at,updated_at) \
         VALUES ($1,$2,$3,ARRAY['a','b'],ARRAY[0,0]::bigint[],now(),now())",
    )
    .bind(POLL)
    .bind(AUTHOR)
    .bind(STATUS)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("UPDATE statuses SET poll_id=$1 WHERE id=$2")
        .bind(POLL)
        .bind(STATUS)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO poll_votes (account_id,poll_id,choice,created_at,updated_at) \
         VALUES ($1,$2,0,now(),now())",
    )
    .bind(VOTER)
    .bind(POLL)
    .execute(&pool)
    .await
    .unwrap();

    let ids = searchable_by(&pool, STATUS).await.unwrap();
    for expected in [AUTHOR, MENTIONED, FAVOURITER, REBLOGGER, BOOKMARKER, VOTER] {
        assert!(ids.contains(&expected), "missing {expected}: {ids:?}");
    }
    assert!(!ids.contains(&REMOTE));
    assert!(
        !ids.contains(&DELETED_REBLOGGER),
        "a discarded reblog must not grant search access: {ids:?}"
    );

    let indexable = indexable_ids(&pool).await.unwrap();
    assert!(indexable.contains(&STATUS));
    assert!(!indexable.contains(&REBLOG));
    assert!(
        !indexable.contains(&DELETED_STATUS),
        "a discarded public status must not be indexable: {indexable:?}"
    );
    let mut descending = indexable.clone();
    descending.sort_by(|a, b| b.cmp(a));
    assert_eq!(indexable, descending, "Status.indexable orders by id DESC");

    cleanup(&pool).await;
}
