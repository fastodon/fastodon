use mastodon::models::tagged_object::{NewTaggedObject, TaggedObject};

const ACCOUNT: i64 = 9_695_100_001;
const STATUS: i64 = 9_695_100_002;

#[tokio::test]
async fn tagged_object_optional_polymorphism_and_both_upsert_indexes_are_wired() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    let _ = sqlx::query("DELETE FROM tagged_objects WHERE status_id=$1")
        .bind(STATUS)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM statuses WHERE id=$1")
        .bind(STATUS)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id=$1")
        .bind(ACCOUNT)
        .execute(&pool)
        .await;
    sqlx::query(
        "INSERT INTO accounts (id,username,created_at,updated_at) VALUES ($1,'tagged',now(),now())",
    )
    .bind(ACCOUNT)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO statuses (id,account_id,text,created_at,updated_at) \
         VALUES ($1,$2,'',now(),now())",
    )
    .bind(STATUS)
    .bind(ACCOUNT)
    .execute(&pool)
    .await
    .unwrap();
    let unresolved = TaggedObject::create(
        &pool,
        NewTaggedObject {
            ap_type: "FeaturedCollection".to_owned(),
            object_id: None,
            object_type: None,
            status_id: STATUS,
            uri: Some("https://example.com/collections/1".to_owned()),
        },
    )
    .await
    .unwrap();
    assert!(unresolved.collection(&pool).await.unwrap().is_none());
    let rows = TaggedObject::upsert_collections_by_uri(
        &pool,
        STATUS,
        &[(7, "https://example.com/collections/1".to_owned())],
    )
    .await
    .unwrap();
    assert_eq!(rows[0].id, unresolved.id);
    assert_eq!(rows[0].object_id, Some(7));
    let same = TaggedObject::upsert_collection(
        &pool,
        STATUS,
        7,
        Some("https://example.com/collections/1"),
    )
    .await
    .unwrap();
    assert_eq!(same.id, unresolved.id);

    sqlx::query("DELETE FROM tagged_objects WHERE status_id=$1")
        .bind(STATUS)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM statuses WHERE id=$1")
        .bind(STATUS)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM accounts WHERE id=$1")
        .bind(ACCOUNT)
        .execute(&pool)
        .await
        .unwrap();
}
