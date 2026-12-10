use mastodon::models::account_summary::AccountSummary;
use mastodon::models::follow_recommendation::FollowRecommendation;
use mastodon::models::follow_recommendation_suppression::FollowRecommendationSuppression;
use sqlx::PgPool;

const TARGET: i64 = 9_699_820_001;
const STATUS: i64 = 9_699_820_002;
const FOLLOWER_START: i64 = 9_699_820_010;

fn account_ids() -> Vec<i64> {
    std::iter::once(TARGET)
        .chain((0..5).map(|offset| FOLLOWER_START + offset))
        .collect()
}

async fn cleanup(pool: &PgPool) {
    let ids = account_ids();
    let _ = sqlx::query("DELETE FROM follow_recommendation_suppressions WHERE account_id=$1")
        .bind(TARGET)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM follows WHERE account_id=ANY($1) OR target_account_id=$2")
        .bind(&ids)
        .bind(TARGET)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE account_id=ANY($1)")
        .bind(&ids)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM statuses WHERE id=$1")
        .bind(STATUS)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id=ANY($1)")
        .bind(&ids)
        .execute(pool)
        .await;
}

async fn refresh(pool: &PgPool) {
    AccountSummary::refresh(pool).await.unwrap();
    FollowRecommendation::refresh(pool).await.unwrap();
}

#[tokio::test]
async fn follow_recommendations_view_suppression_localization_and_associations_are_wired() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    cleanup(&pool).await;
    let ids = account_ids();
    for (index, id) in ids.iter().enumerate() {
        sqlx::query(
            "INSERT INTO accounts \
             (id,username,discoverable,locked,created_at,updated_at) \
             VALUES ($1,$2,TRUE,FALSE,now(),now())",
        )
        .bind(id)
        .bind(format!("follow-recommendation-{index}"))
        .execute(&pool)
        .await
        .unwrap();
    }
    sqlx::query(
        "INSERT INTO statuses \
         (id,account_id,text,language,sensitive,created_at,updated_at) \
         VALUES ($1,$2,'','en',FALSE,now(),now())",
    )
    .bind(STATUS)
    .bind(TARGET)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO account_stats \
         (account_id,statuses_count,last_status_at,created_at,updated_at) \
         VALUES ($1,1,now(),now(),now())",
    )
    .bind(TARGET)
    .execute(&pool)
    .await
    .unwrap();
    for follower in FOLLOWER_START..FOLLOWER_START + 5 {
        sqlx::query(
            "INSERT INTO users \
             (account_id,email,encrypted_password,current_sign_in_at,created_at,updated_at) \
             VALUES ($1,$2,'hash',now(),now(),now())",
        )
        .bind(follower)
        .bind(format!("follow-recommendation-{follower}@example.com"))
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO follows (account_id,target_account_id,created_at,updated_at) \
             VALUES ($1,$2,now(),now())",
        )
        .bind(follower)
        .bind(TARGET)
        .execute(&pool)
        .await
        .unwrap();
    }
    refresh(&pool).await;

    let recommendation = FollowRecommendation::find(&pool, TARGET).await.unwrap();
    assert!(recommendation.reason.contains(&"most_followed".to_owned()));
    assert!(recommendation.readonly());
    assert_eq!(recommendation.account(&pool).await.unwrap().id, TARGET);
    assert_eq!(
        recommendation
            .account_summary(&pool)
            .await
            .unwrap()
            .unwrap()
            .language
            .as_deref(),
        Some("en")
    );
    assert!(FollowRecommendation::localized(&pool, "en")
        .await
        .unwrap()
        .iter()
        .any(|row| row.account_id == TARGET));
    FollowRecommendation::refresh(&pool).await.unwrap();

    let suppression = FollowRecommendationSuppression::create(&pool, TARGET)
        .await
        .unwrap();
    assert!(!FollowRecommendation::unsuppressed(&pool)
        .await
        .unwrap()
        .iter()
        .any(|row| row.account_id == TARGET));
    suppression.destroy(&pool).await.unwrap();

    cleanup(&pool).await;
    refresh(&pool).await;
}
