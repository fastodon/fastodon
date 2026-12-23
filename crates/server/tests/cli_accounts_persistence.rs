use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use chrono::{TimeZone, Utc};
use mastodon::config::env::{Env, RailsEnv};
use mastodon::support::mastodon::cli::accounts::{
    self, BatchSummary, CreateOptions, CreateOutcome, CullSummary, DeleteSummary, Error,
    RefreshSummary,
};
use mastodon::support::paperclip::storage::Backend;
use redis::aio::ConnectionManager;
use serde_json::Value;
use sqlx::PgPool;

const BASE: i64 = 130_200_000_000_000_000;
const REATTACHED: i64 = BASE + 1;
const PENDING: i64 = BASE + 2;
const PENDING_USER: i64 = BASE + 11;
const CULL_404: i64 = BASE + 21;
const CULL_OK: i64 = BASE + 22;
const CULL_BAD_1: i64 = BASE + 23;
const CULL_BAD_2: i64 = BASE + 24;
const CULL_BAD_3: i64 = BASE + 25;
const CULL_RECENT: i64 = BASE + 26;

struct CullProbe {
    active: AtomicUsize,
    maximum: AtomicUsize,
    calls: Mutex<Vec<String>>,
}

impl accounts::CullFetcher for CullProbe {
    fn head(&self, uri: &str) -> Result<u16, String> {
        let active = self.active.fetch_add(1, Ordering::SeqCst) + 1;
        self.maximum.fetch_max(active, Ordering::SeqCst);
        self.calls.lock().unwrap().push(uri.to_owned());
        std::thread::sleep(Duration::from_millis(30));
        self.active.fetch_sub(1, Ordering::SeqCst);
        if uri.ends_with("gone") {
            Ok(404)
        } else if uri.ends_with("ok") {
            Ok(200)
        } else {
            Err("unavailable".to_owned())
        }
    }
}

async fn connect() -> Option<(PgPool, ConnectionManager)> {
    crate::support::db::pg_and_redis("redis://127.0.0.1:6379").await
}

async fn cleanup(pool: &PgPool) {
    let _ = sqlx::query("DELETE FROM backups WHERE user_id IN (SELECT id FROM users WHERE email LIKE '%@cli-accounts.example')")
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE email LIKE '%@cli-accounts.example'")
        .execute(pool)
        .await;
    let _ = sqlx::query(
        "DELETE FROM accounts WHERE (id>$1 AND id<$2) OR username LIKE 'cli-accounts-%'",
    )
    .bind(BASE)
    .bind(BASE + 100)
    .execute(pool)
    .await;
}

fn oracle() -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/cli_accounts.json");
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

#[test]
fn accounts_text_matches_the_ruby_oracle() {
    let oracle = oracle();
    assert_eq!(Error::NoAccounts.to_string(), oracle["no_accounts"]);
    assert_eq!(
        Error::DeleteSelectorConflict.to_string(),
        oracle["delete_conflict"]
    );
    assert_eq!(Error::NoUsername.to_string(), oracle["no_username"]);
    assert_eq!(Error::NegativeNumber.to_string(), oracle["negative_number"]);
    assert_eq!(
        Error::MissingRelationshipDirection.to_string(),
        oracle["relationship_direction"]
    );
    assert_eq!(
        Error::MigrationConflict.to_string(),
        oracle["migration_conflict"]
    );
    assert_eq!(
        Error::MissingMigrationMode.to_string(),
        oracle["migration_mode"]
    );
    assert_eq!(accounts::rotate_output(true, 3), oracle["rotate_all"]);
    assert_eq!(
        accounts::delete_output(DeleteSummary {
            statuses: 12,
            dry_run: true,
        }),
        oracle["delete"]
    );
    assert_eq!(
        accounts::cull_output(
            &CullSummary {
                visited: 7,
                removed: 2,
                ..CullSummary::default()
            },
            true,
        ),
        oracle["cull"]
    );
    assert_eq!(
        accounts::refresh_output(
            &RefreshSummary {
                processed: 6,
                bulk: true,
                ..RefreshSummary::default()
            },
            true,
        ),
        oracle["refresh"]
    );
    assert_eq!(
        accounts::follow_output(&BatchSummary {
            visited: 5,
            ..BatchSummary::default()
        }),
        oracle["follow"]
    );
    assert_eq!(
        accounts::unfollow_output(&BatchSummary {
            visited: 4,
            ..BatchSummary::default()
        }),
        oracle["unfollow"]
    );
    assert_eq!(
        accounts::prune_output(
            &BatchSummary {
                changed: 4,
                ..BatchSummary::default()
            },
            true,
        ),
        oracle["prune"]
    );
}

#[tokio::test]
async fn accounts_create_reattaches_then_rotate_modify_approve_backup_and_delete_persist() {
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    cleanup(&pool).await;
    sqlx::query(
        "INSERT INTO accounts (id,username,suspended_at,created_at,updated_at)
         VALUES ($1,'cli-accounts-reattach',TIMESTAMP '2020-01-01',TIMESTAMP '2020-01-01',TIMESTAMP '2020-01-01'),
                ($2,'cli-accounts-pending',NULL,TIMESTAMP '2020-01-01',TIMESTAMP '2020-01-01')",
    )
    .bind(REATTACHED)
    .bind(PENDING)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO keypairs \
         (account_id,local_fragment,public_key,private_key,revoked,type,created_at,updated_at) \
         VALUES ($1,'#main-key','old-public-key','old-private-key',FALSE,0,TIMESTAMP '2020-01-01',TIMESTAMP '2020-01-01')",
    )
    .bind(REATTACHED)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO users (id,account_id,email,encrypted_password,approved,created_at,updated_at)
         VALUES ($1,$2,'pending@cli-accounts.example','x',false,TIMESTAMP '2020-01-01',TIMESTAMP '2020-01-01')",
    )
    .bind(PENDING_USER)
    .bind(PENDING)
    .execute(&pool)
    .await
    .unwrap();

    let directory = tempfile::tempdir().unwrap();
    let env: Env = [
        (
            "PAPERCLIP_ROOT_PATH".to_owned(),
            directory.path().to_string_lossy().into_owned(),
        ),
        ("LOCAL_DOMAIN".to_owned(), "cli-accounts.local".to_owned()),
    ]
    .into_iter()
    .collect();
    let renderer = mastodon::app::lib::inline_renderer::Renderer::resolve(&env, RailsEnv::Test);
    let backend = Backend::Filesystem;
    let storage = mastodon::models::concerns::attachmentable::Storage {
        options: &renderer.paperclip,
        store: &backend,
    };
    let now = Utc.with_ymd_and_hms(2035, 1, 1, 0, 0, 0).unwrap();
    let outcome = {
        let mut context = mastodon::app::services::delete_account_service::Context {
            pool: &pool,
            redis: &mut redis,
            ap_ctx: &renderer.ctx,
            now,
        };
        accounts::create(
            &mut context,
            &storage,
            "cli-accounts-reattach",
            &CreateOptions {
                email: "reattached@cli-accounts.example".to_owned(),
                confirmed: true,
                reattach: true,
                approve: true,
                ..CreateOptions::default()
            },
            &mastodon::models::user::SignUpContext {
                registrations_mode: "open",
                require_invite_text: false,
                email_allowlist: "",
                email_denylist: "",
                min_age: None,
                postpone_confirmation_emails: false,
                rails_env: RailsEnv::Test,
                pepper: None,
            },
            now,
        )
        .await
        .unwrap()
    };
    assert!(matches!(outcome, CreateOutcome::Created(_)));
    let linked: (i64, bool, bool, bool) = sqlx::query_as(
        "SELECT users.account_id,users.confirmed_at IS NOT NULL,users.approved,
                accounts.suspended_at IS NULL
         FROM users JOIN accounts ON accounts.id=users.account_id
         WHERE users.email='reattached@cli-accounts.example'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(linked, (REATTACHED, true, true, true));

    let old_key: String = sqlx::query_scalar("SELECT public_key FROM keypairs WHERE account_id=$1")
        .bind(REATTACHED)
        .fetch_one(&pool)
        .await
        .unwrap();
    accounts::rotate(
        &pool,
        &mut redis,
        &renderer.ctx,
        Some("cli-accounts-reattach"),
        false,
    )
    .await
    .unwrap();
    let new_key: String = sqlx::query_scalar("SELECT public_key FROM keypairs WHERE account_id=$1")
        .bind(REATTACHED)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_ne!(old_key, new_key);

    accounts::modify(
        &pool,
        &mut redis,
        "cli-accounts-reattach",
        &accounts::ModifyOptions {
            disable: true,
            disable_2fa: true,
            ..accounts::ModifyOptions::default()
        },
        "open",
        RailsEnv::Test,
        now,
    )
    .await
    .unwrap();
    let disabled: bool = sqlx::query_scalar(
        "SELECT disabled FROM users WHERE email='reattached@cli-accounts.example'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(disabled);

    assert!(accounts::approve(
        &pool,
        &mut redis,
        Some("cli-accounts-pending"),
        false,
        None,
        now,
    )
    .await
    .unwrap());
    assert!(
        sqlx::query_scalar::<_, bool>("SELECT approved FROM users WHERE id=$1")
            .bind(PENDING_USER)
            .fetch_one(&pool)
            .await
            .unwrap()
    );
    let backup_id = accounts::backup(&pool, &mut redis, "cli-accounts-reattach")
        .await
        .unwrap();
    assert!(
        sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT 1 FROM backups WHERE id=$1)")
            .bind(backup_id)
            .fetch_one(&pool)
            .await
            .unwrap()
    );

    sqlx::query(
        "INSERT INTO follows (account_id,target_account_id,created_at,updated_at) \
         VALUES ($1,$2,now(),now())",
    )
    .bind(PENDING)
    .bind(REATTACHED)
    .execute(&pool)
    .await
    .unwrap();
    let unfollowed = accounts::unfollow(&pool, &redis, &renderer, "cli-accounts-reattach", 1)
        .await
        .unwrap();
    assert_eq!(unfollowed.visited, 1);
    assert!(!sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT 1 FROM follows WHERE target_account_id=$1)"
    )
    .bind(REATTACHED)
    .fetch_one(&pool)
    .await
    .unwrap());

    {
        let mut context = mastodon::app::services::delete_account_service::Context {
            pool: &pool,
            redis: &mut redis,
            ap_ctx: &renderer.ctx,
            now,
        };
        let by_email = accounts::delete(
            &mut context,
            &storage,
            None,
            Some("reattached@cli-accounts.example"),
            true,
        )
        .await
        .unwrap();
        assert!(by_email.dry_run);
        let dry = accounts::delete(
            &mut context,
            &storage,
            Some("cli-accounts-reattach"),
            None,
            true,
        )
        .await
        .unwrap();
        assert!(dry.dry_run);
        accounts::delete(
            &mut context,
            &storage,
            Some("cli-accounts-reattach"),
            None,
            false,
        )
        .await
        .unwrap();
    }
    assert!(
        !sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT 1 FROM accounts WHERE id=$1)")
            .bind(REATTACHED)
            .fetch_one(&pool)
            .await
            .unwrap()
    );
    cleanup(&pool).await;
}

#[tokio::test]
async fn accounts_cull_probes_concurrently_skips_recent_and_unavailable_domains_and_touches() {
    let Some((pool, mut redis)) = connect().await else {
        return;
    };
    cleanup(&pool).await;
    sqlx::query(
        "INSERT INTO accounts (id,username,domain,uri,protocol,created_at,updated_at)
         VALUES ($1,'cull-gone','cull-good.example','https://cull-good.example/gone',1,TIMESTAMP '2020-01-01',TIMESTAMP '2020-01-01'),
                ($2,'cull-ok','cull-good.example','https://cull-good.example/ok',1,TIMESTAMP '2020-01-01',TIMESTAMP '2020-01-01'),
                ($3,'cull-bad-1','cull-bad.example','https://cull-bad.example/1',1,TIMESTAMP '2020-01-01',TIMESTAMP '2020-01-01'),
                ($4,'cull-bad-2','cull-bad.example','https://cull-bad.example/2',1,TIMESTAMP '2020-01-01',TIMESTAMP '2020-01-01'),
                ($5,'cull-bad-3','cull-bad.example','https://cull-bad.example/3',1,TIMESTAMP '2020-01-01',TIMESTAMP '2020-01-01'),
                ($6,'cull-recent','cull-good.example','https://cull-good.example/recent',1,TIMESTAMP '2020-01-01',TIMESTAMP '2034-12-31')",
    )
    .bind(CULL_404)
    .bind(CULL_OK)
    .bind(CULL_BAD_1)
    .bind(CULL_BAD_2)
    .bind(CULL_BAD_3)
    .bind(CULL_RECENT)
    .execute(&pool)
    .await
    .unwrap();
    let directory = tempfile::tempdir().unwrap();
    let env: Env = [
        (
            "PAPERCLIP_ROOT_PATH".to_owned(),
            directory.path().to_string_lossy().into_owned(),
        ),
        ("LOCAL_DOMAIN".to_owned(), "cli-accounts.local".to_owned()),
    ]
    .into_iter()
    .collect();
    let renderer = mastodon::app::lib::inline_renderer::Renderer::resolve(&env, RailsEnv::Test);
    let backend = Backend::Filesystem;
    let storage = mastodon::models::concerns::attachmentable::Storage {
        options: &renderer.paperclip,
        store: &backend,
    };
    let now = Utc.with_ymd_and_hms(2035, 1, 1, 0, 0, 0).unwrap();
    let fetcher = Arc::new(CullProbe {
        active: AtomicUsize::new(0),
        maximum: AtomicUsize::new(0),
        calls: Mutex::new(Vec::new()),
    });
    let summary = {
        let mut context = mastodon::app::services::delete_account_service::Context {
            pool: &pool,
            redis: &mut redis,
            ap_ctx: &renderer.ctx,
            now,
        };
        accounts::cull(
            &mut context,
            &storage,
            fetcher.clone(),
            &[
                "cull-good.example".to_owned(),
                "cull-bad.example".to_owned(),
            ],
            2,
            true,
            now,
        )
        .await
        .unwrap()
    };
    assert_eq!(summary.visited, 6);
    assert_eq!(summary.removed, 1);
    assert_eq!(summary.unavailable_domains, ["cull-bad.example"]);
    assert_eq!(fetcher.maximum.load(Ordering::SeqCst), 2);
    {
        let calls = fetcher.calls.lock().unwrap();
        assert_eq!(calls.len(), 4);
        assert!(!calls.iter().any(|uri| uri.ends_with("/3")));
        assert!(!calls.iter().any(|uri| uri.ends_with("recent")));
    }
    let stamps: Vec<(i64, chrono::NaiveDateTime)> =
        sqlx::query_as("SELECT id,updated_at FROM accounts WHERE id=ANY($1) ORDER BY id")
            .bind(vec![CULL_404, CULL_OK, CULL_BAD_1, CULL_BAD_2, CULL_BAD_3])
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(
        stamps[0].1,
        Utc.with_ymd_and_hms(2020, 1, 1, 0, 0, 0)
            .unwrap()
            .naive_utc()
    );
    assert!(
        stamps[1].1
            > Utc
                .with_ymd_and_hms(2020, 1, 1, 0, 0, 0)
                .unwrap()
                .naive_utc()
    );
    assert!(
        stamps[2].1
            > Utc
                .with_ymd_and_hms(2020, 1, 1, 0, 0, 0)
                .unwrap()
                .naive_utc()
    );
    assert!(
        stamps[3].1
            > Utc
                .with_ymd_and_hms(2020, 1, 1, 0, 0, 0)
                .unwrap()
                .naive_utc()
    );
    assert_eq!(
        stamps[4].1,
        Utc.with_ymd_and_hms(2020, 1, 1, 0, 0, 0)
            .unwrap()
            .naive_utc()
    );
    cleanup(&pool).await;
}
