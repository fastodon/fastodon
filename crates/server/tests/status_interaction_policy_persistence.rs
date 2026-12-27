use mastodon::models::status::{QuotePolicy, Status, Visibility};

const AUTHOR_ID: i64 = 9_640_001;
const VIEWER_ID: i64 = 9_640_002;
const STATUS_ID: i64 = 9_640_003;

#[tokio::test]
async fn persisted_status_loads_and_resolves_followers_policy() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };

    let _ = sqlx::query("DELETE FROM statuses WHERE id = $1")
        .bind(STATUS_ID)
        .execute(&pool)
        .await;
    let _ = sqlx::query(
        "DELETE FROM follows WHERE account_id IN ($1, $2) OR target_account_id IN ($1, $2)",
    )
    .bind(AUTHOR_ID)
    .bind(VIEWER_ID)
    .execute(&pool)
    .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id IN ($1, $2)")
        .bind(AUTHOR_ID)
        .bind(VIEWER_ID)
        .execute(&pool)
        .await;

    for (id, username) in [
        (AUTHOR_ID, "status-policy-author"),
        (VIEWER_ID, "status-policy-viewer"),
    ] {
        sqlx::query(
            "INSERT INTO accounts (id, username, created_at, updated_at) VALUES ($1, $2, now(), now())",
        )
        .bind(id)
        .bind(username)
        .execute(&pool)
        .await
        .unwrap();
    }
    sqlx::query(
        "INSERT INTO statuses \
           (id, account_id, text, visibility, quote_approval_policy, created_at, updated_at) \
         VALUES ($1, $2, '', 2, $3, now(), now())",
    )
    .bind(STATUS_ID)
    .bind(AUTHOR_ID)
    .bind(4_i32 << 16)
    .execute(&pool)
    .await
    .unwrap();

    let status = Status::find(&pool, STATUS_ID).await.unwrap();
    assert_eq!(status.visibility, Some(Visibility::Private));
    assert_eq!(
        status
            .quote_policy_for_account_db(&pool, Some(VIEWER_ID))
            .await
            .unwrap(),
        QuotePolicy::Denied
    );

    sqlx::query(
        "INSERT INTO follows (account_id, target_account_id, created_at, updated_at) \
         VALUES ($1, $2, now(), now())",
    )
    .bind(VIEWER_ID)
    .bind(AUTHOR_ID)
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(
        status
            .quote_policy_for_account_db(&pool, Some(VIEWER_ID))
            .await
            .unwrap(),
        QuotePolicy::Automatic
    );

    sqlx::query("DELETE FROM statuses WHERE id = $1")
        .bind(STATUS_ID)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM follows WHERE account_id = $1")
        .bind(VIEWER_ID)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM accounts WHERE id IN ($1, $2)")
        .bind(AUTHOR_ID)
        .bind(VIEWER_ID)
        .execute(&pool)
        .await
        .unwrap();
}
