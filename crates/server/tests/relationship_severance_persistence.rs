use mastodon::models::account_relationship_severance_event::AccountRelationshipSeveranceEvent;
use mastodon::models::follow::Follow;
use mastodon::models::notification::NotificationRow;
use mastodon::models::relationship_severance_event::{EventType, RelationshipSeveranceEvent};
use mastodon::models::severed_relationship::Direction;
use sqlx::PgPool;

const LOCAL: i64 = 9_687_200_001;
const REMOTE: i64 = 9_687_200_002;
const ACTIVITY: i64 = 9_687_200_003;

async fn cleanup(pool: &PgPool) {
    let _ = sqlx::query(
        "DELETE FROM account_relationship_severance_events WHERE id=$1 OR account_id=$2",
    )
    .bind(ACTIVITY)
    .bind(LOCAL)
    .execute(pool)
    .await;
    let _ = sqlx::query(
        "DELETE FROM relationship_severance_events WHERE id IN \
         (SELECT relationship_severance_event_id FROM severed_relationships \
          WHERE local_account_id=$1 OR remote_account_id=$1)",
    )
    .bind(LOCAL)
    .execute(pool)
    .await;
    let _ =
        sqlx::query("DELETE FROM follows WHERE account_id=ANY($1) OR target_account_id=ANY($1)")
            .bind([LOCAL, REMOTE])
            .execute(pool)
            .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id=ANY($1)")
        .bind([LOCAL, REMOTE])
        .execute(pool)
        .await;
}

#[tokio::test]
async fn relationship_severance_import_counts_delegates_and_activity_table_are_wired() {
    let Some(pool) = crate::support::db::pg().await else {
        eprintln!("skipping: PostgreSQL unavailable");
        return;
    };
    cleanup(&pool).await;
    sqlx::query(
        "INSERT INTO accounts (id,username,created_at,updated_at) VALUES \
         ($1,'severance-local',now(),now()),\
         ($2,'severance-remote',now(),now())",
    )
    .bind(LOCAL)
    .bind(REMOTE)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("UPDATE accounts SET domain='remote.example' WHERE id=$1")
        .bind(REMOTE)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO follows \
         (account_id,target_account_id,show_reblogs,notify,languages,created_at,updated_at) VALUES \
         ($1,$2,FALSE,TRUE,ARRAY['en'],now(),now()),\
         ($2,$1,TRUE,FALSE,ARRAY['fr'],now(),now())",
    )
    .bind(LOCAL)
    .bind(REMOTE)
    .execute(&pool)
    .await
    .unwrap();
    let active = Follow::find_by_pair(&pool, LOCAL, REMOTE)
        .await
        .unwrap()
        .unwrap();
    let passive = Follow::find_by_pair(&pool, REMOTE, LOCAL)
        .await
        .unwrap()
        .unwrap();
    let event = RelationshipSeveranceEvent::create(&pool, EventType::DomainBlock, "remote.example")
        .await
        .unwrap();
    assert_eq!(
        event
            .import_from_active_follows(&pool, &[active])
            .await
            .unwrap(),
        1
    );
    assert_eq!(
        event
            .import_from_passive_follows(&pool, &[passive])
            .await
            .unwrap(),
        1
    );
    assert_eq!(event.event_type(), Some(EventType::DomainBlock));
    let relationships = event.severed_relationships(&pool).await.unwrap();
    assert_eq!(relationships.len(), 2);
    let active = relationships.iter().find(|row| row.active()).unwrap();
    assert_eq!(active.direction(), Some(Direction::Active));
    assert_eq!(active.account_id(), LOCAL);
    assert_eq!(active.target_account_id(), REMOTE);
    assert_eq!(active.show_reblogs, Some(false));
    assert_eq!(active.notify, Some(true));
    assert_eq!(active.languages.as_deref(), Some(&["en".to_owned()][..]));
    let passive = relationships.iter().find(|row| row.passive()).unwrap();
    assert_eq!(passive.account_id(), REMOTE);
    assert_eq!(passive.target_account_id(), LOCAL);
    assert_eq!(event.affected_local_accounts(&pool).await.unwrap().len(), 1);
    let account_event = AccountRelationshipSeveranceEvent::create(&pool, LOCAL, event.id)
        .await
        .unwrap();
    assert_eq!(account_event.followers_count, 1);
    assert_eq!(account_event.following_count, 1);
    assert_eq!(
        account_event.identifier(&pool).await.unwrap(),
        format!(
            "remote.example-{}",
            account_event.created_at.format("%Y-%m-%d")
        )
    );
    let activity_created_at = account_event.created_at;
    let activity_updated_at = account_event.updated_at;
    account_event.destroy(&pool).await.unwrap();
    sqlx::query(
        "INSERT INTO account_relationship_severance_events \
         (id,account_id,relationship_severance_event_id,created_at,updated_at) \
         VALUES ($1,$2,$3,now(),now())",
    )
    .bind(ACTIVITY)
    .bind(LOCAL)
    .bind(event.id)
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(
        mastodon::app::controllers::severed_relationships_controller::owned_event(
            &pool, ACTIVITY, LOCAL,
        )
        .await
        .unwrap()
        .id,
        ACTIVITY
    );
    assert!(
        mastodon::app::controllers::severed_relationships_controller::owned_event(
            &pool, ACTIVITY, REMOTE,
        )
        .await
        .is_err()
    );
    assert_eq!(
        mastodon::app::controllers::severed_relationships_controller::csv_rows(
            &pool,
            event.id,
            LOCAL,
            Direction::Active,
            "local.example",
        )
        .await
        .unwrap(),
        vec![vec![
            Some("severance-remote@remote.example".to_owned()),
            Some("false".to_owned()),
            Some("true".to_owned()),
            Some("en".to_owned()),
        ]]
    );
    assert_eq!(
        mastodon::app::controllers::severed_relationships_controller::csv_rows(
            &pool,
            event.id,
            LOCAL,
            Direction::Passive,
            "local.example",
        )
        .await
        .unwrap(),
        vec![vec![Some("severance-remote@remote.example".to_owned())]]
    );
    let notification = NotificationRow {
        id: 1,
        account_id: LOCAL,
        activity_id: ACTIVITY,
        activity_type: "AccountRelationshipSeveranceEvent".to_owned(),
        created_at: activity_created_at,
        filtered: false,
        from_account_id: LOCAL,
        group_key: None,
        notification_type: Some("severed_relationships".to_owned()),
        updated_at: activity_updated_at,
    };
    assert!(notification.activity_exists(&pool).await.unwrap());

    cleanup(&pool).await;
}
