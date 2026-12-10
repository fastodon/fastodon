use mastodon::app::lib::permalink_redirector::{Object, PermalinkRedirector, PgRecords};
use mastodon::app::lib::tag_manager::TagManager;
use mastodon::config::Routes;
use sqlx::PgPool;

const REMOTE_ACCOUNT: i64 = 9_620_601;
const LOCAL_ACCOUNT: i64 = 9_620_602;
const SUSPENDED_ACCOUNT: i64 = 9_620_603;
const REMOTE_STATUS: i64 = 9_620_611;
const DISCARDED_STATUS: i64 = 9_620_612;
const PRIVATE_STATUS: i64 = 9_620_613;
const LOCAL_STATUS: i64 = 9_620_614;
const SUSPENDED_STATUS: i64 = 9_620_615;
const ZERO_ID_STATUS: i64 = 0;
const REMOTE_COLLECTION: i64 = 9_620_621;
const LOCAL_COLLECTION: i64 = 9_620_622;

const LOCAL_DOMAIN: &str = "local.test";

async fn cleanup(pool: &PgPool) {
    let accounts = vec![REMOTE_ACCOUNT, LOCAL_ACCOUNT, SUSPENDED_ACCOUNT];
    for table in ["collections", "statuses"] {
        let _ = sqlx::query(sqlx::AssertSqlSafe(format!(
            "DELETE FROM {table} WHERE account_id = ANY($1)"
        )))
        .bind(&accounts)
        .execute(pool)
        .await;
    }
    let _ = sqlx::query("DELETE FROM statuses WHERE id = $1")
        .bind(ZERO_ID_STATUS)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id = ANY($1)")
        .bind(&accounts)
        .execute(pool)
        .await;
}

async fn seed(pool: &PgPool) {
    cleanup(pool).await;

    sqlx::query(
        "INSERT INTO accounts (id, username, domain, uri, url, suspended_at, created_at, updated_at) \
         VALUES ($1, 'alice', 'example.com', 'https://example.com/users/alice', \
                 'https://example.com/@alice', NULL, now(), now()), \
                ($2, 'localuser', NULL, NULL, NULL, NULL, now(), now()), \
                ($3, 'banned', 'example.com', 'https://example.com/users/banned', \
                 'https://example.com/@banned', now(), now(), now())",
    )
    .bind(REMOTE_ACCOUNT)
    .bind(LOCAL_ACCOUNT)
    .bind(SUSPENDED_ACCOUNT)
    .execute(pool)
    .await
    .unwrap();

    sqlx::query(
        "INSERT INTO statuses (id, account_id, visibility, local, uri, url, deleted_at, text, created_at, updated_at) \
         VALUES ($1, $6, 0, false, 'https://example.com/s/1', 'https://example.com/@alice/1', NULL, '', now(), now()), \
                ($2, $6, 0, false, 'https://example.com/s/2', 'https://example.com/@alice/2', now(), '', now(), now()), \
                ($3, $6, 2, false, 'https://example.com/s/3', 'https://example.com/@alice/3', NULL, '', now(), now()), \
                ($4, $7, 0, true,  NULL, NULL, NULL, '', now(), now()), \
                ($5, $8, 0, false, 'https://example.com/s/5', 'https://example.com/@banned/5', NULL, '', now(), now()), \
                ($9, $6, 0, false, 'https://example.com/s/0', 'https://example.com/@alice/0', NULL, '', now(), now())",
    )
    .bind(REMOTE_STATUS)
    .bind(DISCARDED_STATUS)
    .bind(PRIVATE_STATUS)
    .bind(LOCAL_STATUS)
    .bind(SUSPENDED_STATUS)
    .bind(REMOTE_ACCOUNT)
    .bind(LOCAL_ACCOUNT)
    .bind(SUSPENDED_ACCOUNT)
    .bind(ZERO_ID_STATUS)
    .execute(pool)
    .await
    .unwrap();

    sqlx::query(
        "INSERT INTO collections (id, account_id, name, local, sensitive, discoverable, uri, url, created_at, updated_at) \
         VALUES ($1, $3, 'remote list', false, false, true, 'https://example.com/c/1', 'https://example.com/lists/1', now(), now()), \
                ($2, $4, 'local list',  true,  false, true, NULL, NULL, now(), now())",
    )
    .bind(REMOTE_COLLECTION)
    .bind(LOCAL_COLLECTION)
    .bind(REMOTE_ACCOUNT)
    .bind(LOCAL_ACCOUNT)
    .execute(pool)
    .await
    .unwrap();
}

fn routes() -> Routes {
    Routes::new(LOCAL_DOMAIN, true)
}

fn tag_manager() -> TagManager {
    TagManager::new(LOCAL_DOMAIN, LOCAL_DOMAIN)
}

#[tokio::test]
async fn pg_records_resolve_the_real_rows() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    seed(&pool).await;

    let routes = routes();
    let tag_manager = tag_manager();
    let records = PgRecords {
        pool: &pool,
        tag_manager: &tag_manager,
        routes: &routes,
    };

    let object = |path: String| {
        let records = &records;
        async move {
            PermalinkRedirector::new(&path, records)
                .expect("a redirector")
                .object()
                .await
                .expect("an object lookup")
        }
    };

    for path in [
        format!("/@alice@example.com/{REMOTE_STATUS}"),
        format!("/statuses/{REMOTE_STATUS}"),
    ] {
        match object(path.clone()).await {
            Some(Object::Status(status)) => {
                assert_eq!(status.id, REMOTE_STATUS.to_string(), "{path}");
                assert_eq!(status.uri.as_deref(), Some("https://example.com/s/1"));
                assert_eq!(status.url.as_deref(), Some("https://example.com/@alice/1"));
            }
            other => panic!("{path} resolved to {other:?}"),
        }
    }

    assert_eq!(object(format!("/statuses/{DISCARDED_STATUS}")).await, None);
    assert_eq!(object(format!("/statuses/{PRIVATE_STATUS}")).await, None);
    assert_eq!(object(format!("/statuses/{LOCAL_STATUS}")).await, None);
    assert_eq!(object(format!("/statuses/{SUSPENDED_STATUS}")).await, None);

    assert!(matches!(
        object(format!("/statuses/{REMOTE_STATUS}abc")).await,
        Some(Object::Status(_))
    ));
    assert_eq!(object("/statuses/a1".to_owned()).await, None);
    assert_eq!(object("/statuses/9abc".to_owned()).await, None);
    assert_eq!(
        object("/statuses/99999999999999999999".to_owned()).await,
        None
    );
    assert!(matches!(
        object("/statuses/0".to_owned()).await,
        Some(Object::Status(_))
    ));
    assert_eq!(object("/statuses/a0".to_owned()).await, None);

    match object("/@alice@example.com".to_owned()).await {
        Some(Object::Account(account)) => {
            assert_eq!(account.id, REMOTE_ACCOUNT.to_string());
            assert_eq!(
                account.uri.as_deref(),
                Some("https://example.com/users/alice")
            );
            assert_eq!(account.url.as_deref(), Some("https://example.com/@alice"));
        }
        other => panic!("account handle resolved to {other:?}"),
    }
    assert!(matches!(
        object("/@ALICE@EXAMPLE.COM".to_owned()).await,
        Some(Object::Account(_))
    ));
    assert_eq!(object(format!("/@localuser@{LOCAL_DOMAIN}")).await, None);
    assert_eq!(object("/@localuser".to_owned()).await, None);
    assert_eq!(object("/@banned@example.com".to_owned()).await, None);
    assert!(matches!(
        object(format!("/accounts/{REMOTE_ACCOUNT}")).await,
        Some(Object::Account(_))
    ));
    assert_eq!(object(format!("/accounts/{LOCAL_ACCOUNT}")).await, None);

    match object(format!("/collections/{REMOTE_COLLECTION}")).await {
        Some(Object::Collection(collection)) => {
            assert_eq!(collection.id, REMOTE_COLLECTION.to_string());
            assert_eq!(collection.uri.as_deref(), Some("https://example.com/c/1"));
        }
        other => panic!("collection resolved to {other:?}"),
    }
    assert_eq!(
        object(format!("/collections/{LOCAL_COLLECTION}")).await,
        None
    );

    let redirector = PermalinkRedirector::new(&format!("/statuses/{REMOTE_STATUS}"), &records)
        .expect("a redirector");
    assert_eq!(
        redirector.redirect_path().await.unwrap().as_deref(),
        Some("https://example.com/@alice/1")
    );
    assert_eq!(
        redirector.redirect_uri().await.unwrap().as_deref(),
        Some("https://example.com/s/1")
    );
    assert_eq!(
        redirector.redirect_confirmation_path().await.unwrap(),
        Some(routes.redirect_status_path(REMOTE_STATUS))
    );

    let redirector = PermalinkRedirector::new("/statuses/a1", &records).expect("a redirector");
    assert_eq!(redirector.redirect_path().await.unwrap(), None);
    let redirector =
        PermalinkRedirector::new("/deck/directory?local=true", &records).expect("a redirector");
    assert_eq!(
        redirector.redirect_path().await.unwrap().as_deref(),
        Some("/directory?local=true")
    );

    sqlx::query("UPDATE statuses SET url = 'gopher://example.com/1' WHERE id = $1")
        .bind(REMOTE_STATUS)
        .execute(&pool)
        .await
        .unwrap();

    let records = PgRecords {
        pool: &pool,
        tag_manager: &tag_manager,
        routes: &routes,
    };
    let redirector = PermalinkRedirector::new(&format!("/statuses/{REMOTE_STATUS}"), &records)
        .expect("a redirector");
    assert_eq!(
        redirector.redirect_path().await.unwrap().as_deref(),
        Some("https://example.com/s/1")
    );

    cleanup(&pool).await;
}
