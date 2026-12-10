use chrono::{Duration as ChronoDuration, Utc};
use mastodon::models::record_filters::{
    account, announcement, follow_recommendation, invite, relationship,
};
use sqlx::PgPool;

const OWNER: i64 = 9_677_000_001;
const FOLLOWING: i64 = 9_677_000_002;
const MUTUAL: i64 = 9_677_000_003;
const INVITED: i64 = 9_677_000_004;
const REMOTE: i64 = 9_677_000_005;
const USER_OWNER: i64 = 9_677_000_101;
const USER_FOLLOWING: i64 = 9_677_000_102;
const USER_MUTUAL: i64 = 9_677_000_103;
const USER_INVITED: i64 = 9_677_000_104;
const INVITE_ID: i64 = 9_677_000_201;
const ANNOUNCEMENT_OLD: i64 = 9_677_000_301;
const ANNOUNCEMENT_NEW: i64 = 9_677_000_302;

fn params(values: &[(&str, &str)]) -> Vec<(String, String)> {
    values
        .iter()
        .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
        .collect()
}

async fn cleanup(pool: &PgPool) {
    let account_ids = [OWNER, FOLLOWING, MUTUAL, INVITED, REMOTE];
    let user_ids = [USER_OWNER, USER_FOLLOWING, USER_MUTUAL, USER_INVITED];
    let _ =
        sqlx::query("DELETE FROM follow_recommendation_suppressions WHERE account_id = ANY($1)")
            .bind(&account_ids[..])
            .execute(pool)
            .await;
    let _ = sqlx::query(
        "DELETE FROM follows WHERE account_id = ANY($1) OR target_account_id = ANY($1)",
    )
    .bind(&account_ids[..])
    .execute(pool)
    .await;
    let _ = sqlx::query("DELETE FROM account_stats WHERE account_id = ANY($1)")
        .bind(&account_ids[..])
        .execute(pool)
        .await;
    let _ = sqlx::query("UPDATE users SET invite_id = NULL WHERE id = ANY($1)")
        .bind(&user_ids[..])
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM invites WHERE id = $1")
        .bind(INVITE_ID)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id = ANY($1)")
        .bind(&user_ids[..])
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM announcements WHERE id = ANY($1)")
        .bind([ANNOUNCEMENT_OLD, ANNOUNCEMENT_NEW])
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id = ANY($1)")
        .bind(&account_ids[..])
        .execute(pool)
        .await;
}

#[tokio::test]
async fn all_filter_scope_bodies_execute_with_upstream_ordering() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    cleanup(&pool).await;
    let now = Utc::now();

    for (id, username, domain) in [
        (OWNER, "filter-owner", None),
        (FOLLOWING, "filter-following", None),
        (MUTUAL, "filter-mutual", None),
        (INVITED, "filter-invited", None),
        (REMOTE, "filter-remote", Some("filters.example")),
    ] {
        sqlx::query(
            "INSERT INTO accounts (id, username, domain, display_name, created_at, updated_at) \
             VALUES ($1, $2, $3, $2, now(), now())",
        )
        .bind(id)
        .bind(username)
        .bind(domain)
        .execute(&pool)
        .await
        .unwrap();
    }
    for (id, account_id, email, ip, approved, disabled) in [
        (
            USER_OWNER,
            OWNER,
            "filter-owner@example.com",
            Some("192.0.2.1"),
            true,
            false,
        ),
        (
            USER_FOLLOWING,
            FOLLOWING,
            "filter-following@example.com",
            None,
            true,
            false,
        ),
        (
            USER_MUTUAL,
            MUTUAL,
            "filter-mutual@example.com",
            None,
            false,
            false,
        ),
        (
            USER_INVITED,
            INVITED,
            "filter-invited@example.com",
            None,
            true,
            true,
        ),
    ] {
        sqlx::query(
            "INSERT INTO users \
             (id, account_id, email, sign_up_ip, approved, disabled, created_at, updated_at) \
             VALUES ($1, $2, $3, $4::inet, $5, $6, now(), now())",
        )
        .bind(id)
        .bind(account_id)
        .bind(email)
        .bind(ip)
        .bind(approved)
        .bind(disabled)
        .execute(&pool)
        .await
        .unwrap();
    }
    sqlx::query(
        "INSERT INTO invites (id, user_id, code, created_at, updated_at) \
         VALUES ($1, $2, 'filterinvite', $3, $3)",
    )
    .bind(INVITE_ID)
    .bind(USER_OWNER)
    .bind(now - ChronoDuration::days(1))
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("UPDATE users SET invite_id = $1 WHERE id = $2")
        .bind(INVITE_ID)
        .bind(USER_INVITED)
        .execute(&pool)
        .await
        .unwrap();

    for (source, target) in [(OWNER, FOLLOWING), (OWNER, MUTUAL), (MUTUAL, OWNER)] {
        sqlx::query(
            "INSERT INTO follows (account_id, target_account_id, created_at, updated_at) \
             VALUES ($1, $2, now(), now())",
        )
        .bind(source)
        .bind(target)
        .execute(&pool)
        .await
        .unwrap();
    }
    for (account_id, last_status_at) in [
        (FOLLOWING, now - ChronoDuration::days(2)),
        (MUTUAL, now - ChronoDuration::days(40)),
        (INVITED, now - ChronoDuration::days(3)),
    ] {
        sqlx::query(
            "INSERT INTO account_stats \
             (account_id, last_status_at, created_at, updated_at) VALUES ($1, $2, now(), now())",
        )
        .bind(account_id)
        .bind(last_status_at)
        .execute(&pool)
        .await
        .unwrap();
    }

    assert_eq!(
        account::execute(&pool, &params(&[("ip", "192.0.2.0/24")]))
            .await
            .unwrap(),
        [OWNER]
    );
    assert_eq!(
        account::execute(
            &pool,
            &params(&[("origin", "remote"), ("by_domain", "filters.example")])
        )
        .await
        .unwrap(),
        [REMOTE]
    );
    assert_eq!(
        account::execute(&pool, &params(&[("invited_by", &USER_OWNER.to_string())]))
            .await
            .unwrap(),
        [INVITED]
    );

    assert_eq!(
        relationship::execute(&pool, OWNER, &[], now).await.unwrap(),
        [MUTUAL, FOLLOWING]
    );
    assert_eq!(
        relationship::execute(&pool, OWNER, &params(&[("relationship", "mutual")]), now)
            .await
            .unwrap(),
        [MUTUAL]
    );
    assert_eq!(
        relationship::execute(&pool, OWNER, &params(&[("relationship", "invited")]), now)
            .await
            .unwrap(),
        [INVITED]
    );
    assert_eq!(
        relationship::execute(
            &pool,
            OWNER,
            &params(&[("relationship", "following"), ("activity", "dormant")]),
            now
        )
        .await
        .unwrap(),
        [MUTUAL]
    );

    for (id, published, created_at, starts_at) in [
        (ANNOUNCEMENT_OLD, true, now - ChronoDuration::days(2), None),
        (
            ANNOUNCEMENT_NEW,
            false,
            now - ChronoDuration::days(1),
            Some(now + ChronoDuration::days(1)),
        ),
    ] {
        sqlx::query(
            "INSERT INTO announcements \
             (id, text, published, created_at, updated_at, starts_at) \
             VALUES ($1, 'filter', $2, $3, $3, $4)",
        )
        .bind(id)
        .bind(published)
        .bind(created_at)
        .bind(starts_at)
        .execute(&pool)
        .await
        .unwrap();
    }
    assert_eq!(
        announcement::execute(&pool, &[]).await.unwrap(),
        [ANNOUNCEMENT_OLD, ANNOUNCEMENT_NEW]
    );
    assert_eq!(
        announcement::execute(&pool, &params(&[("published", "1")]))
            .await
            .unwrap(),
        [ANNOUNCEMENT_OLD]
    );
    assert_eq!(
        invite::execute(&pool, &params(&[("available", "1")]), now)
            .await
            .unwrap(),
        [INVITE_ID]
    );

    sqlx::query(
        "INSERT INTO follow_recommendation_suppressions \
         (account_id, created_at, updated_at) VALUES ($1, now(), now())",
    )
    .bind(FOLLOWING)
    .execute(&pool)
    .await
    .unwrap();
    assert!(
        follow_recommendation::execute(&pool, Some("suppressed"), None)
            .await
            .unwrap()
            .contains(&FOLLOWING)
    );
    follow_recommendation::execute(&pool, None, Some("en"))
        .await
        .unwrap();

    cleanup(&pool).await;
}
