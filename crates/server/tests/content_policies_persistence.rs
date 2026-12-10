use std::time::Duration;

use mastodon::policies::status_policy::{
    collection_item_revoke_db, media_attachment_download_db, poll_vote_db,
    AccountRelationshipPolicy, CollectionPolicy,
};
use sqlx::postgres::PgPoolOptions;

const OWNER_ID: i64 = 9_643_001;
const VIEWER_ID: i64 = 9_643_002;
const STATUS_ID: i64 = 9_643_003;
const POLL_ID: i64 = 9_643_004;
const ATTACHMENT_ID: i64 = 9_643_005;
const COLLECTION_ID: i64 = 9_643_006;
const COLLECTION_ITEM_ID: i64 = 9_643_007;

#[tokio::test]
async fn composing_policies_load_live_records_and_relationships() {
    let url = std::env::var("TEST_DATABASE_URL")
        .unwrap_or_else(|_| "postgresql://localhost/mastodon_test".to_owned());
    let Ok(pool) = PgPoolOptions::new()
        .acquire_timeout(Duration::from_secs(2))
        .connect(&url)
        .await
    else {
        eprintln!("skipping: PostgreSQL unavailable");
        return;
    };

    let _ = sqlx::query("DELETE FROM media_attachments WHERE id = $1")
        .bind(ATTACHMENT_ID)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM polls WHERE id = $1")
        .bind(POLL_ID)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM collection_items WHERE id = $1")
        .bind(COLLECTION_ITEM_ID)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM collections WHERE id = $1")
        .bind(COLLECTION_ID)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM statuses WHERE id = $1")
        .bind(STATUS_ID)
        .execute(&pool)
        .await;
    for table in ["follows", "blocks"] {
        let sql = format!(
            "DELETE FROM {table} WHERE account_id IN ($1,$2) OR target_account_id IN ($1,$2)"
        );
        let _ = sqlx::query(sqlx::AssertSqlSafe(&*sql))
            .bind(OWNER_ID)
            .bind(VIEWER_ID)
            .execute(&pool)
            .await;
    }
    let _ = sqlx::query("DELETE FROM account_domain_blocks WHERE account_id IN ($1,$2)")
        .bind(OWNER_ID)
        .bind(VIEWER_ID)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id IN ($1,$2)")
        .bind(OWNER_ID)
        .bind(VIEWER_ID)
        .execute(&pool)
        .await;

    sqlx::query(
        "INSERT INTO accounts \
           (id,username,domain,uri,feature_approval_policy,created_at,updated_at) VALUES \
         ($1,'policy-owner','owner.example','https://owner.example/users/policy-owner',$2,now(),now()), \
         ($3,'policy-viewer','viewer.example','https://viewer.example/users/policy-viewer',0,now(),now())",
    )
    .bind(OWNER_ID)
    .bind(4_i32 << 16)
    .bind(VIEWER_ID)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO statuses (id,account_id,text,visibility,created_at,updated_at) \
         VALUES ($1,$2,'',0,now(),now())",
    )
    .bind(STATUS_ID)
    .bind(OWNER_ID)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO polls (id,account_id,status_id,created_at,updated_at) \
         VALUES ($1,$2,$3,now(),now())",
    )
    .bind(POLL_ID)
    .bind(OWNER_ID)
    .bind(STATUS_ID)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO media_attachments (id,account_id,status_id,created_at,updated_at) \
         VALUES ($1,$2,$3,now(),now())",
    )
    .bind(ATTACHMENT_ID)
    .bind(OWNER_ID)
    .bind(STATUS_ID)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO collections \
           (id,account_id,name,discoverable,local,sensitive,created_at,updated_at) \
         VALUES ($1,$2,'policy collection',true,false,false,now(),now())",
    )
    .bind(COLLECTION_ID)
    .bind(OWNER_ID)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO collection_items \
           (id,account_id,collection_id,created_at,updated_at) \
         VALUES ($1,$2,$3,now(),now())",
    )
    .bind(COLLECTION_ITEM_ID)
    .bind(VIEWER_ID)
    .bind(COLLECTION_ID)
    .execute(&pool)
    .await
    .unwrap();

    assert!(poll_vote_db(&pool, POLL_ID, VIEWER_ID).await.unwrap());
    assert!(
        media_attachment_download_db(&pool, ATTACHMENT_ID, Some(VIEWER_ID), false)
            .await
            .unwrap()
    );

    let collection = CollectionPolicy::load(&pool, COLLECTION_ID, Some(VIEWER_ID), true)
        .await
        .unwrap();
    assert!(collection.show());
    assert!(collection.create());
    assert!(!collection.owner());
    assert!(
        collection_item_revoke_db(&pool, COLLECTION_ITEM_ID, Some(VIEWER_ID))
            .await
            .unwrap()
    );
    assert!(
        !collection_item_revoke_db(&pool, COLLECTION_ITEM_ID, Some(OWNER_ID))
            .await
            .unwrap()
    );

    let account = AccountRelationshipPolicy::load(&pool, OWNER_ID, Some(VIEWER_ID))
        .await
        .unwrap();
    assert!(!account.feature());
    assert!(account.index_collections());
    assert!(!account.index_featured_in_collections());

    sqlx::query(
        "INSERT INTO follows (account_id,target_account_id,created_at,updated_at) \
         VALUES ($1,$2,now(),now())",
    )
    .bind(VIEWER_ID)
    .bind(OWNER_ID)
    .execute(&pool)
    .await
    .unwrap();
    assert!(
        AccountRelationshipPolicy::load(&pool, OWNER_ID, Some(VIEWER_ID))
            .await
            .unwrap()
            .feature()
    );

    sqlx::query(
        "INSERT INTO blocks (account_id,target_account_id,created_at,updated_at) \
         VALUES ($1,$2,now(),now())",
    )
    .bind(OWNER_ID)
    .bind(VIEWER_ID)
    .execute(&pool)
    .await
    .unwrap();
    assert!(!poll_vote_db(&pool, POLL_ID, VIEWER_ID).await.unwrap());
    assert!(
        !CollectionPolicy::load(&pool, COLLECTION_ID, Some(VIEWER_ID), true)
            .await
            .unwrap()
            .show()
    );
    let blocked = AccountRelationshipPolicy::load(&pool, OWNER_ID, Some(VIEWER_ID))
        .await
        .unwrap();
    assert!(!blocked.feature());
    assert!(!blocked.index_collections());

    sqlx::query("UPDATE statuses SET deleted_at = now() WHERE id = $1")
        .bind(STATUS_ID)
        .execute(&pool)
        .await
        .unwrap();
    assert!(
        !media_attachment_download_db(&pool, ATTACHMENT_ID, Some(VIEWER_ID), false)
            .await
            .unwrap()
    );
    assert!(
        media_attachment_download_db(&pool, ATTACHMENT_ID, Some(VIEWER_ID), true)
            .await
            .unwrap()
    );

    sqlx::query("DELETE FROM media_attachments WHERE id = $1")
        .bind(ATTACHMENT_ID)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM polls WHERE id = $1")
        .bind(POLL_ID)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM collection_items WHERE id = $1")
        .bind(COLLECTION_ITEM_ID)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM collections WHERE id = $1")
        .bind(COLLECTION_ID)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM statuses WHERE id = $1")
        .bind(STATUS_ID)
        .execute(&pool)
        .await
        .unwrap();
    for table in ["follows", "blocks"] {
        let sql = format!("DELETE FROM {table} WHERE account_id IN ($1,$2)");
        sqlx::query(sqlx::AssertSqlSafe(&*sql))
            .bind(OWNER_ID)
            .bind(VIEWER_ID)
            .execute(&pool)
            .await
            .unwrap();
    }
    sqlx::query("DELETE FROM accounts WHERE id IN ($1,$2)")
        .bind(OWNER_ID)
        .bind(VIEWER_ID)
        .execute(&pool)
        .await
        .unwrap();
}
