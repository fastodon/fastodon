use mastodon::models::account::{find, FeaturePolicy};

const TARGET_ID: i64 = 9_641_001;
const VIEWER_ID: i64 = 9_641_002;

#[tokio::test]
async fn feature_policy_resolves_the_live_follow_graph() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };

    let _ = sqlx::query(
        "DELETE FROM follows WHERE account_id IN ($1, $2) OR target_account_id IN ($1, $2)",
    )
    .bind(TARGET_ID)
    .bind(VIEWER_ID)
    .execute(&pool)
    .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id IN ($1, $2)")
        .bind(TARGET_ID)
        .bind(VIEWER_ID)
        .execute(&pool)
        .await;

    sqlx::query(
        "INSERT INTO accounts \
           (id, username, domain, uri, feature_approval_policy, created_at, updated_at) \
         VALUES ($1, 'feature-target', 'remote.example', \
                 'https://remote.example/users/feature-target', $2, now(), now()), \
                ($3, 'feature-viewer', NULL, '', 0, now(), now())",
    )
    .bind(TARGET_ID)
    .bind(4_i32 << 16)
    .bind(VIEWER_ID)
    .execute(&pool)
    .await
    .unwrap();

    let target = find(&pool, TARGET_ID).await.unwrap();
    assert_eq!(
        target
            .feature_policy_for_account_db(&pool, Some(VIEWER_ID))
            .await
            .unwrap(),
        FeaturePolicy::Denied
    );
    sqlx::query(
        "INSERT INTO follows (account_id, target_account_id, created_at, updated_at) \
         VALUES ($1, $2, now(), now())",
    )
    .bind(VIEWER_ID)
    .bind(TARGET_ID)
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(
        target
            .feature_policy_for_account_db(&pool, Some(VIEWER_ID))
            .await
            .unwrap(),
        FeaturePolicy::Automatic
    );
    assert!(target
        .featureable_by_db(&pool, Some(VIEWER_ID))
        .await
        .unwrap());

    sqlx::query("DELETE FROM follows WHERE account_id = $1 AND target_account_id = $2")
        .bind(VIEWER_ID)
        .bind(TARGET_ID)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM accounts WHERE id IN ($1, $2)")
        .bind(TARGET_ID)
        .bind(VIEWER_ID)
        .execute(&pool)
        .await
        .unwrap();
}
