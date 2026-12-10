use std::panic::AssertUnwindSafe;

use chrono::{NaiveDateTime, TimeZone, Utc};
use futures_util::FutureExt;
use mastodon::app::lib::vacuum::{
    access_tokens_vacuum, backups_vacuum, feeds_vacuum, imports_vacuum, media_attachments_vacuum,
    preview_cards_vacuum, statuses_vacuum,
};
use mastodon::config::env::{Env, RailsEnv};
use mastodon::config::paperclip;
use mastodon::support::paperclip::storage::Backend;
use sqlx::PgPool;

const ACTIVE: i64 = 9_684_000_001;
const INACTIVE: i64 = 9_684_000_002;
const UNCONFIRMED: i64 = 9_684_000_003;
const ACCOUNTS: [i64; 3] = [ACTIVE, INACTIVE, UNCONFIRMED];

const LIST_ACTIVE: i64 = 9_684_100_001;
const LIST_INACTIVE: i64 = 9_684_100_002;

const MEDIA_ORPHAN: i64 = 9_684_200_001;
const MEDIA_ATTACHED: i64 = 9_684_200_002;
const MEDIA_CACHED: i64 = 9_684_200_003;
const MEDIA_LOCAL: i64 = 9_684_200_004;
const MEDIA: [i64; 4] = [MEDIA_ORPHAN, MEDIA_ATTACHED, MEDIA_CACHED, MEDIA_LOCAL];

const CARD_CACHED: i64 = 9_684_300_001;
const CARD_UNCACHED: i64 = 9_684_300_002;
const CARDS: [i64; 2] = [CARD_CACHED, CARD_UNCACHED];

const STATUS: i64 = 9_684_400_001;

async fn cleanup(pool: &PgPool) {
    let _ = sqlx::query("DELETE FROM preview_cards WHERE id = ANY($1)")
        .bind(CARDS.as_slice())
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM media_attachments WHERE id = ANY($1)")
        .bind(MEDIA.as_slice())
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM statuses WHERE id = $1")
        .bind(STATUS)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM lists WHERE id = ANY($1)")
        .bind([LIST_ACTIVE, LIST_INACTIVE].as_slice())
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE account_id = ANY($1)")
        .bind(ACCOUNTS.as_slice())
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id = ANY($1)")
        .bind(ACCOUNTS.as_slice())
        .execute(pool)
        .await;
}

#[tokio::test]
async fn the_vacuum_scopes_select_what_rails_selects() {
    let Some(pool) = crate::support::db::pg().await else {
        eprintln!("skipping: PostgreSQL unavailable");
        return;
    };
    cleanup(&pool).await;

    let old = Utc.with_ymd_and_hms(2019, 5, 1, 0, 0, 0).unwrap();
    let cutoff = Utc.with_ymd_and_hms(2020, 1, 1, 0, 0, 0).unwrap();

    for (id, username) in [
        (ACTIVE, "vacuum-active"),
        (INACTIVE, "vacuum-inactive"),
        (UNCONFIRMED, "vacuum-unconfirmed"),
    ] {
        sqlx::query(
            "INSERT INTO accounts (id,username,created_at,updated_at) VALUES ($1,$2,now(),now())",
        )
        .bind(id)
        .bind(username)
        .execute(&pool)
        .await
        .unwrap();
    }
    for (account, confirmed, signed_in) in [
        (ACTIVE, true, Utc::now()),
        (INACTIVE, true, old),
        (UNCONFIRMED, false, old),
    ] {
        sqlx::query(
            "INSERT INTO users (account_id,email,encrypted_password,confirmed_at,current_sign_in_at,created_at,updated_at) \
             VALUES ($1,$2,'',$3,$4,now(),now())",
        )
        .bind(account)
        .bind(format!("vacuum-{account}@example.com"))
        .bind(confirmed.then(|| Utc::now().naive_utc()))
        .bind(signed_in.naive_utc())
        .execute(&pool)
        .await
        .unwrap();
    }
    for (id, account) in [(LIST_ACTIVE, ACTIVE), (LIST_INACTIVE, INACTIVE)] {
        sqlx::query("INSERT INTO lists (id,account_id,title,created_at,updated_at) VALUES ($1,$2,'l',now(),now())")
            .bind(id)
            .bind(account)
            .execute(&pool)
            .await
            .unwrap();
    }

    let inactive = feeds_vacuum::inactive_user_account_ids(&pool, 7)
        .await
        .unwrap();
    assert!(inactive.contains(&INACTIVE));
    assert!(!inactive.contains(&ACTIVE), "recently signed in is kept");
    assert!(
        !inactive.contains(&UNCONFIRMED),
        "unconfirmed is not selected"
    );

    let lists = feeds_vacuum::inactive_list_ids(&pool, 7).await.unwrap();
    assert!(lists.contains(&LIST_INACTIVE));
    assert!(!lists.contains(&LIST_ACTIVE));

    sqlx::query("INSERT INTO statuses (id,account_id,text,created_at,updated_at) VALUES ($1,$2,'',now(),now())")
        .bind(STATUS)
        .bind(ACTIVE)
        .execute(&pool)
        .await
        .unwrap();
    for (id, status_id, remote_url, file_name) in [
        (
            MEDIA_ORPHAN,
            None,
            "https://remote.example/a.png",
            Some("a.png"),
        ),
        (
            MEDIA_ATTACHED,
            Some(STATUS),
            "https://remote.example/b.png",
            Some("b.png"),
        ),
        (
            MEDIA_CACHED,
            Some(STATUS),
            "https://remote.example/c.png",
            Some("c.png"),
        ),
        (MEDIA_LOCAL, Some(STATUS), "", Some("d.png")),
    ] {
        sqlx::query(
            "INSERT INTO media_attachments (id,account_id,status_id,remote_url,file_file_name,created_at,updated_at) \
             VALUES ($1,$2,$3,$4,$5,$6,$6)",
        )
        .bind(id)
        .bind(ACTIVE)
        .bind(status_id)
        .bind(remote_url)
        .bind(file_name)
        .bind(old.naive_utc())
        .execute(&pool)
        .await
        .unwrap();
    }

    let orphaned: Vec<i64> = media_attachments_vacuum::orphaned(&pool, cutoff, 0)
        .await
        .unwrap()
        .iter()
        .map(|row| row.id)
        .collect();
    assert!(orphaned.contains(&MEDIA_ORPHAN));
    assert!(
        !orphaned.contains(&MEDIA_ATTACHED),
        "attached media is not orphaned"
    );

    let cached: Vec<i64> = media_attachments_vacuum::cached_past_retention_period(&pool, cutoff, 0)
        .await
        .unwrap()
        .iter()
        .map(|row| row.id)
        .collect();
    assert!(cached.contains(&MEDIA_CACHED));
    assert!(
        !cached.contains(&MEDIA_LOCAL),
        "local media has no remote_url"
    );

    for (id, image) in [(CARD_CACHED, Some("card.png")), (CARD_UNCACHED, None)] {
        sqlx::query(
            "INSERT INTO preview_cards (id,url,image_file_name,created_at,updated_at) \
             VALUES ($1,$2,$3,$4,$4)",
        )
        .bind(id)
        .bind(format!("https://cards.example/{id}"))
        .bind(image)
        .bind(old.naive_utc())
        .execute(&pool)
        .await
        .unwrap();
    }

    let stale: Vec<i64> = preview_cards_vacuum::cached_past_retention_period(&pool, cutoff, 0)
        .await
        .unwrap()
        .iter()
        .map(|card| card.id)
        .collect();
    assert!(stale.contains(&CARD_CACHED));
    assert!(
        !stale.contains(&CARD_UNCACHED),
        "a card with no image is not cached"
    );

    cleanup(&pool).await;
}

const OAUTH_ACCOUNT: i64 = 9_684_500_001;
const OAUTH_USER: i64 = 9_684_500_002;
const OAUTH_APPLICATION: i64 = 9_684_500_003;
const TOKEN_EXPIRED: i64 = 9_684_510_001;
const TOKEN_REVOKED: i64 = 9_684_510_002;
const TOKEN_LIVE: i64 = 9_684_510_003;
const GRANT_EXPIRED: i64 = 9_684_520_001;
const GRANT_REVOKED: i64 = 9_684_520_002;
const GRANT_LIVE: i64 = 9_684_520_003;

async fn cleanup_oauth(pool: &PgPool) {
    let _ = sqlx::query("DELETE FROM oauth_access_tokens WHERE resource_owner_id = $1")
        .bind(OAUTH_USER)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM oauth_access_grants WHERE resource_owner_id = $1")
        .bind(OAUTH_USER)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM oauth_applications WHERE id = $1")
        .bind(OAUTH_APPLICATION)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(OAUTH_USER)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id = $1")
        .bind(OAUTH_ACCOUNT)
        .execute(pool)
        .await;
}

fn stamp(value: &str) -> NaiveDateTime {
    NaiveDateTime::parse_from_str(value, "%F %T").unwrap()
}

#[tokio::test]
async fn the_access_tokens_vacuum_deletes_every_expired_and_revoked_row() {
    let Some(pool) = crate::support::db::pg().await else {
        eprintln!("skipping: PostgreSQL unavailable");
        return;
    };
    cleanup_oauth(&pool).await;
    // Clean up even when an assertion panics, so no fixture row outlives the test.
    let outcome = AssertUnwindSafe(exercise_access_tokens_vacuum(pool.clone()))
        .catch_unwind()
        .await;
    cleanup_oauth(&pool).await;
    if let Err(panic) = outcome {
        std::panic::resume_unwind(panic);
    }
}

async fn exercise_access_tokens_vacuum(pool: PgPool) {
    let now = stamp("2026-07-29 12:00:00");

    sqlx::query(
        "INSERT INTO accounts (id,username,created_at,updated_at) \
         VALUES ($1,'vacuum-oauth',now(),now())",
    )
    .bind(OAUTH_ACCOUNT)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO users (id,account_id,email,created_at,updated_at) \
         VALUES ($1,$2,'vacuum-oauth@example.com',now(),now())",
    )
    .bind(OAUTH_USER)
    .bind(OAUTH_ACCOUNT)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO oauth_applications (id,name,uid,secret,redirect_uri,scopes) \
         VALUES ($1,'vacuum','vacuum-uid','secret','https://callback.example','read')",
    )
    .bind(OAUTH_APPLICATION)
    .execute(&pool)
    .await
    .unwrap();

    for (id, created_at, expires_in, revoked_at) in [
        (TOKEN_EXPIRED, "2026-07-29 11:00:00", Some(60), None),
        (
            TOKEN_REVOKED,
            "2026-07-29 11:00:00",
            None,
            Some("2026-07-29 11:30:00"),
        ),
        (TOKEN_LIVE, "2026-07-29 11:59:00", Some(3600), None),
    ] {
        sqlx::query(
            "INSERT INTO oauth_access_tokens \
             (id,application_id,resource_owner_id,token,scopes,created_at,expires_in,revoked_at) \
             VALUES ($1,$2,$3,$4,'read',$5,$6,$7)",
        )
        .bind(id)
        .bind(OAUTH_APPLICATION)
        .bind(OAUTH_USER)
        .bind(format!("vacuum-token-{id}"))
        .bind(stamp(created_at))
        .bind(expires_in)
        .bind(revoked_at.map(stamp))
        .execute(&pool)
        .await
        .unwrap();
    }

    for (id, created_at, expires_in, revoked_at) in [
        (GRANT_EXPIRED, "2026-07-29 11:00:00", 60, None),
        (
            GRANT_REVOKED,
            "2026-07-29 11:00:00",
            3600,
            Some("2026-07-29 11:30:00"),
        ),
        (GRANT_LIVE, "2026-07-29 11:59:00", 3600, None),
    ] {
        sqlx::query(
            "INSERT INTO oauth_access_grants \
             (id,application_id,resource_owner_id,token,expires_in,redirect_uri,scopes,\
              created_at,revoked_at) \
             VALUES ($1,$2,$3,$4,$5,'https://callback.example','read',$6,$7)",
        )
        .bind(id)
        .bind(OAUTH_APPLICATION)
        .bind(OAUTH_USER)
        .bind(format!("vacuum-grant-{id}"))
        .bind(expires_in)
        .bind(stamp(created_at))
        .bind(revoked_at.map(stamp))
        .execute(&pool)
        .await
        .unwrap();
    }

    // The vacuum sweeps the whole shared tables, so stale rows other tests left behind add
    // to its counts. The survivor checks below pin down exactly which of this test's rows
    // went: both stale ones of each kind, and not the live one.
    let (tokens, grants) = access_tokens_vacuum::perform(&pool, now).await.unwrap();
    assert!(
        tokens >= 2,
        "deleted {tokens} access tokens, expected at least 2"
    );
    assert!(
        grants >= 2,
        "deleted {grants} access grants, expected at least 2"
    );

    let surviving_tokens: Vec<i64> =
        sqlx::query_scalar("SELECT id FROM oauth_access_tokens WHERE resource_owner_id=$1")
            .bind(OAUTH_USER)
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(surviving_tokens, [TOKEN_LIVE]);

    let surviving_grants: Vec<i64> =
        sqlx::query_scalar("SELECT id FROM oauth_access_grants WHERE resource_owner_id=$1")
            .bind(OAUTH_USER)
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(surviving_grants, [GRANT_LIVE]);
}

const IMPORT_ACCOUNT: i64 = 9_684_600_001;
const IMPORT_UNCONFIRMED_OLD: i64 = 9_684_610_001;
const IMPORT_UNCONFIRMED_FRESH: i64 = 9_684_610_002;
const IMPORT_ARCHIVED: i64 = 9_684_610_003;
const IMPORT_RECENT: i64 = 9_684_610_004;

async fn cleanup_imports(pool: &PgPool) {
    let _ = sqlx::query("DELETE FROM bulk_imports WHERE account_id = $1")
        .bind(IMPORT_ACCOUNT)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id = $1")
        .bind(IMPORT_ACCOUNT)
        .execute(pool)
        .await;
}

#[tokio::test]
async fn the_imports_vacuum_deletes_missed_confirmations_and_archived_imports() {
    let Some(pool) = crate::support::db::pg().await else {
        eprintln!("skipping: PostgreSQL unavailable");
        return;
    };
    cleanup_imports(&pool).await;

    let now = Utc.with_ymd_and_hms(2026, 7, 29, 12, 0, 0).unwrap();

    sqlx::query(
        "INSERT INTO accounts (id,username,created_at,updated_at) \
         VALUES ($1,'vacuum-imports',now(),now())",
    )
    .bind(IMPORT_ACCOUNT)
    .execute(&pool)
    .await
    .unwrap();

    for (id, state, created_at) in [
        (IMPORT_UNCONFIRMED_OLD, 0, "2026-07-29 11:49:00"),
        (IMPORT_UNCONFIRMED_FRESH, 0, "2026-07-29 11:55:00"),
        (IMPORT_ARCHIVED, 3, "2026-07-20 12:00:00"),
        (IMPORT_RECENT, 3, "2026-07-29 11:00:00"),
    ] {
        sqlx::query(
            "INSERT INTO bulk_imports (id,account_id,type,state,created_at,updated_at) \
             VALUES ($1,$2,0,$3,$4,$4)",
        )
        .bind(id)
        .bind(IMPORT_ACCOUNT)
        .bind(state)
        .bind(stamp(created_at))
        .execute(&pool)
        .await
        .unwrap();
    }

    let (unconfirmed, old) = imports_vacuum::perform(&pool, now).await.unwrap();
    assert_eq!(unconfirmed, 1);
    assert_eq!(old, 1);

    let mut surviving: Vec<i64> =
        sqlx::query_scalar("SELECT id FROM bulk_imports WHERE account_id=$1 ORDER BY id")
            .bind(IMPORT_ACCOUNT)
            .fetch_all(&pool)
            .await
            .unwrap();
    surviving.sort_unstable();
    assert_eq!(surviving, [IMPORT_UNCONFIRMED_FRESH, IMPORT_RECENT]);

    cleanup_imports(&pool).await;
}

const BACKUP_ACCOUNT: i64 = 9_684_700_001;
const BACKUP_USER: i64 = 9_684_700_002;
const BACKUP_OLD: i64 = 9_684_710_001;
const BACKUP_FRESH: i64 = 9_684_710_002;

async fn cleanup_backups(pool: &PgPool) {
    let _ = sqlx::query("DELETE FROM backups WHERE user_id = $1")
        .bind(BACKUP_USER)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(BACKUP_USER)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id = $1")
        .bind(BACKUP_ACCOUNT)
        .execute(pool)
        .await;
}

#[tokio::test]
async fn the_backups_vacuum_only_destroys_rows_past_the_retention_period() {
    let Some(pool) = crate::support::db::pg().await else {
        eprintln!("skipping: PostgreSQL unavailable");
        return;
    };
    cleanup_backups(&pool).await;

    let now = Utc.with_ymd_and_hms(2026, 7, 29, 12, 0, 0).unwrap();
    let options = paperclip::resolve(&Env::new(), RailsEnv::Test, "/tmp/vacuum-backups");
    let backend = Backend::Filesystem;

    sqlx::query(
        "INSERT INTO accounts (id,username,created_at,updated_at) \
         VALUES ($1,'vacuum-backups',now(),now())",
    )
    .bind(BACKUP_ACCOUNT)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO users (id,account_id,email,created_at,updated_at) \
         VALUES ($1,$2,'vacuum-backups@example.com',now(),now())",
    )
    .bind(BACKUP_USER)
    .bind(BACKUP_ACCOUNT)
    .execute(&pool)
    .await
    .unwrap();

    for (id, created_at) in [
        (BACKUP_OLD, "2026-07-20 12:00:00"),
        (BACKUP_FRESH, "2026-07-29 11:00:00"),
    ] {
        sqlx::query(
            "INSERT INTO backups (id,user_id,dump_file_name,dump_content_type,dump_updated_at,\
             created_at,updated_at) \
             VALUES ($1,$2,'archive.zip','application/zip',$3,$3,$3)",
        )
        .bind(id)
        .bind(BACKUP_USER)
        .bind(stamp(created_at))
        .execute(&pool)
        .await
        .unwrap();
    }

    assert_eq!(
        backups_vacuum::perform(&pool, &options, &backend, None, now)
            .await
            .unwrap(),
        0,
        "no retention period is a no-op"
    );

    let destroyed = backups_vacuum::perform(
        &pool,
        &options,
        &backend,
        Some(chrono::Duration::days(7)),
        now,
    )
    .await
    .unwrap();
    assert_eq!(destroyed, 1);

    let surviving: Vec<i64> =
        sqlx::query_scalar("SELECT id FROM backups WHERE user_id=$1 ORDER BY id")
            .bind(BACKUP_USER)
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(surviving, [BACKUP_FRESH]);

    cleanup_backups(&pool).await;
}

const SWEEP_LOCAL: i64 = 9_684_800_001;
const SWEEP_REMOTE: i64 = 9_684_800_002;
const SWEEP_MENTIONED: i64 = 9_684_800_003;
const SWEEP_ACCOUNTS: [i64; 3] = [SWEEP_LOCAL, SWEEP_REMOTE, SWEEP_MENTIONED];
const SWEEP_CONVERSATION: i64 = 9_684_820_001;

async fn cleanup_sweep(pool: &PgPool) {
    let _ = sqlx::query("DELETE FROM account_conversations WHERE conversation_id = $1")
        .bind(SWEEP_CONVERSATION)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM statuses WHERE account_id = ANY($1)")
        .bind(SWEEP_ACCOUNTS.as_slice())
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM conversations WHERE id = $1")
        .bind(SWEEP_CONVERSATION)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM accounts WHERE id = ANY($1)")
        .bind(SWEEP_ACCOUNTS.as_slice())
        .execute(pool)
        .await;
}

#[tokio::test]
async fn the_statuses_vacuum_sweeps_only_kept_remote_statuses_below_the_snowflake_cutoff() {
    let Some(pool) = crate::support::db::pg().await else {
        eprintln!("skipping: PostgreSQL unavailable");
        return;
    };
    let Ok(mut redis) = mastodon::config::redis::connect().await else {
        eprintln!("skipping: Redis unavailable");
        return;
    };
    cleanup_sweep(&pool).await;

    let now = Utc.with_ymd_and_hms(2026, 7, 29, 12, 0, 0).unwrap();
    let retention = chrono::Duration::days(7);
    let cutoff = statuses_vacuum::retention_period_as_id(retention, now).unwrap();
    assert_eq!(
        cutoff,
        mastodon::support::mastodon::snowflake::id_at_seconds((now - retention).timestamp()),
        "the cutoff is the deterministic snowflake of the retention boundary"
    );

    for (id, username, domain) in [
        (SWEEP_LOCAL, "vacuum-sweep-local", None),
        (SWEEP_REMOTE, "vacuum-sweep-remote", Some("remote.example")),
        (SWEEP_MENTIONED, "vacuum-sweep-mentioned", None),
    ] {
        sqlx::query(
            "INSERT INTO accounts (id,username,domain,created_at,updated_at) \
             VALUES ($1,$2,$3,now(),now())",
        )
        .bind(id)
        .bind(username)
        .bind(domain)
        .execute(&pool)
        .await
        .unwrap();
    }
    sqlx::query("INSERT INTO conversations (id,created_at,updated_at) VALUES ($1,now(),now())")
        .bind(SWEEP_CONVERSATION)
        .execute(&pool)
        .await
        .unwrap();

    for (id, account, discarded, conversation) in [
        (cutoff - 1, SWEEP_REMOTE, false, Some(SWEEP_CONVERSATION)),
        (cutoff - 2, SWEEP_REMOTE, true, None),
        (cutoff + 1, SWEEP_REMOTE, false, None),
        (cutoff - 3, SWEEP_LOCAL, false, None),
    ] {
        sqlx::query(
            "INSERT INTO statuses \
             (id,account_id,text,visibility,deleted_at,conversation_id,created_at,updated_at) \
             VALUES ($1,$2,'',3,$3,$4,now(),now())",
        )
        .bind(id)
        .bind(account)
        .bind(discarded.then(|| now.naive_utc()))
        .bind(conversation)
        .execute(&pool)
        .await
        .unwrap();
    }

    sqlx::query(
        "INSERT INTO mentions (account_id,status_id,silent,created_at,updated_at) \
         VALUES ($1,$2,FALSE,now(),now())",
    )
    .bind(SWEEP_MENTIONED)
    .bind(cutoff - 1)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO account_conversations \
         (account_id,conversation_id,participant_account_ids,status_ids,last_status_id) \
         VALUES ($1,$2,$3,$4,$5)",
    )
    .bind(SWEEP_MENTIONED)
    .bind(SWEEP_CONVERSATION)
    .bind([SWEEP_REMOTE].as_slice())
    .bind([cutoff - 1].as_slice())
    .bind(cutoff - 1)
    .execute(&pool)
    .await
    .unwrap();

    let scope: Vec<i64> = statuses_vacuum::statuses_scope(&pool, cutoff, 0)
        .await
        .unwrap()
        .iter()
        .map(|row| row.id)
        .collect();
    assert_eq!(
        scope,
        [cutoff - 1],
        "discarded, local and post-cutoff statuses stay out of the scope"
    );

    let deleted = statuses_vacuum::perform(&pool, &mut redis, Some(retention), now)
        .await
        .unwrap();
    assert_eq!(deleted, 1);

    let mut surviving: Vec<i64> =
        sqlx::query_scalar("SELECT id FROM statuses WHERE account_id = ANY($1) ORDER BY id")
            .bind(SWEEP_ACCOUNTS.as_slice())
            .fetch_all(&pool)
            .await
            .unwrap();
    surviving.sort_unstable();
    assert_eq!(surviving, [cutoff - 3, cutoff - 2, cutoff + 1]);

    let conversations: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM account_conversations WHERE conversation_id = $1")
            .bind(SWEEP_CONVERSATION)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(
        conversations, 0,
        "the direct status is unlinked from its conversations before the rows go"
    );

    assert_eq!(
        statuses_vacuum::perform(&pool, &mut redis, None, now)
            .await
            .unwrap(),
        0,
        "no retention period is a no-op"
    );

    cleanup_sweep(&pool).await;
}
