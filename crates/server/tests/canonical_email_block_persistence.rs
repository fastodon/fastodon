use mastodon::models::canonical_email::canonicalize_email;
use mastodon::models::canonical_email_block::{self, Error};
use mastodon::support::mastodon::cli::canonical_email_blocks as cli;
use serde_json::Value;
use sqlx::PgPool;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/canonical_email_block.json")).expect("valid JSON")
}

fn cli_fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/cli_canonical_email_blocks.json"))
        .expect("valid CLI JSON")
}

async fn reset(pool: &PgPool) {
    sqlx::query("DELETE FROM canonical_email_blocks")
        .execute(pool)
        .await
        .expect("clear canonical_email_blocks");
}

#[tokio::test]
async fn matches_rails_over_the_real_table() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    let fixture = fixture();
    reset(&pool).await;

    for case in fixture["writes"].as_array().unwrap() {
        let email = case["email"].as_str().unwrap();
        assert!(case["saved"].as_bool().unwrap(), "{email:?} saves upstream");

        assert_eq!(
            canonicalize_email(email),
            case["canonicalized"].as_str().unwrap(),
            "canonicalize_email({email:?})"
        );

        let record = canonical_email_block::create(&pool, email, None)
            .await
            .expect("create query")
            .unwrap_or_else(|e| panic!("{email:?} should save, got {e:?}"));
        assert_eq!(
            record.canonical_email_hash,
            case["canonical_email_hash"].as_str().unwrap(),
            "stored digest for {email:?}"
        );
    }

    let duplicate = &fixture["duplicate"];
    let email = duplicate["email"].as_str().unwrap();
    assert!(!duplicate["saved"].as_bool().unwrap());
    assert_eq!(
        canonical_email_block::create(&pool, email, None)
            .await
            .expect("create query"),
        Err(Error::HashTaken),
        "{email:?}"
    );

    for case in fixture["probes"].as_array().unwrap() {
        let email = case["email"].as_str().unwrap();
        assert_eq!(
            canonical_email_block::digest_for(email),
            case["digest"].as_str().unwrap(),
            "digest for {email:?}"
        );
        assert_eq!(
            canonical_email_block::is_blocked(&pool, email)
                .await
                .expect("block? query"),
            case["blocked"].as_bool().unwrap(),
            "block?({email:?})"
        );

        let rows = canonical_email_block::matching_email(&pool, email)
            .await
            .expect("matching_email query");
        assert_eq!(
            !rows.is_empty(),
            case["blocked"].as_bool().unwrap(),
            "matching_email({email:?})"
        );
    }

    reset(&pool).await;
}

#[tokio::test]
async fn deleting_by_reference_account_is_scoped_to_it() {
    let Some(pool) = crate::support::db::pg().await else {
        return;
    };

    let account_ids = [8_811_000_001_i64, 8_811_000_002];
    for id in account_ids {
        sqlx::query(
            "INSERT INTO accounts (id, username, domain, created_at, updated_at) \
             VALUES ($1, $2, NULL, now(), now()) ON CONFLICT (id) DO NOTHING",
        )
        .bind(id)
        .bind(format!("cebtest{id}"))
        .execute(&pool)
        .await
        .expect("seed account");
    }

    let kept = canonical_email_block::create(&pool, "keep@cebtest.example", Some(account_ids[1]))
        .await
        .expect("create query")
        .expect("saves");
    canonical_email_block::create(&pool, "drop@cebtest.example", Some(account_ids[0]))
        .await
        .expect("create query")
        .expect("saves");

    let deleted = canonical_email_block::delete_for_reference_account(&pool, account_ids[0])
        .await
        .expect("delete query");
    assert_eq!(deleted, 1);
    assert!(
        !canonical_email_block::is_blocked(&pool, "drop@cebtest.example")
            .await
            .expect("block? query")
    );
    assert!(
        canonical_email_block::is_blocked(&pool, "keep@cebtest.example")
            .await
            .expect("block? query")
    );

    assert!(canonical_email_block::destroy(&pool, kept.id)
        .await
        .expect("destroy query"));
    assert!(!canonical_email_block::destroy(&pool, kept.id)
        .await
        .expect("destroy query"));

    for id in account_ids {
        sqlx::query("DELETE FROM accounts WHERE id = $1")
            .bind(id)
            .execute(&pool)
            .await
            .expect("clean up account");
    }
}

#[tokio::test]
async fn cli_find_and_atomic_remove_match_ruby_output() {
    let fixture = cli_fixture();
    let email = "user@example.com";
    assert_eq!(
        format!("{}\n", cli::message(email, cli::Outcome::Blocked)),
        fixture["find_blocked"]["output"]
    );
    assert_eq!(
        format!("{}\n", cli::message(email, cli::Outcome::NotBlocked)),
        fixture["find_missing"]["output"]
    );
    assert_eq!(
        format!("{}\n", cli::message(email, cli::Outcome::Unblocked)),
        fixture["remove_blocked"]["output"]
    );
    assert_eq!(
        format!("{}\n", cli::message(email, cli::Outcome::NotBlocked)),
        fixture["remove_missing"]["output"]
    );
    assert_eq!(fixture["remove_blocked"]["destroyed"], true);
    assert_eq!(fixture["remove_missing"]["destroyed"], false);

    let Some(pool) = crate::support::db::pg().await else {
        return;
    };
    reset(&pool).await;
    assert_eq!(
        cli::find(&pool, email).await.unwrap(),
        cli::Outcome::NotBlocked
    );
    canonical_email_block::create(&pool, email, None)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        cli::find(&pool, email).await.unwrap(),
        cli::Outcome::Blocked
    );
    assert_eq!(
        cli::remove(&pool, "u.s.e.r+tag@EXAMPLE.COM").await.unwrap(),
        cli::Outcome::Unblocked
    );
    assert_eq!(
        cli::remove(&pool, email).await.unwrap(),
        cli::Outcome::NotBlocked
    );
    reset(&pool).await;
}
