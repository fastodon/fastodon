use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::workers;
use crate::error::AppResult;
use crate::models::account::{AccountAttributes, AccountRow};

pub const PREVIEW_CARD_REATTRIBUTION_LIMIT: i64 = 1_000;

const AUTHORIZE_BULK_LIMIT: usize = 1_000;

pub async fn call(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    account: &mut AccountRow,
    attributes: &AccountAttributes,
) -> AppResult<()> {
    call_inner(pool, redis, account, attributes, false).await
}

pub async fn call_preassigned(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    account: &mut AccountRow,
    attributes: &AccountAttributes,
) -> AppResult<()> {
    call_inner(pool, redis, account, attributes, true).await
}

async fn call_inner(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    account: &mut AccountRow,
    attributes: &AccountAttributes,
    preassigned: bool,
) -> AppResult<()> {
    let was_locked = account.locked;
    let previous_attribution_domains = account.attribution_domains.clone();

    if preassigned {
        account
            .update_preassigned_with_callbacks(pool, redis, attributes)
            .await?;
    } else {
        account
            .update_with_callbacks(pool, redis, attributes)
            .await?;
    }

    if was_locked && !account.locked {
        authorize_all_follow_requests(pool, redis, account).await?;
    }

    check_links(redis, account).await?;
    process_hashtags(pool, redis, account).await?;

    if previous_attribution_domains != account.attribution_domains {
        process_attribution_domains(pool, redis, account).await?;
    }

    Ok(())
}

async fn authorize_all_follow_requests(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    account: &AccountRow,
) -> AppResult<()> {
    let pairs: Vec<(i64, i64)> = sqlx::query_as(
        "SELECT follow_requests.account_id, follow_requests.target_account_id \
         FROM follow_requests \
         INNER JOIN accounts ON accounts.id = follow_requests.account_id \
         WHERE follow_requests.target_account_id = $1 AND accounts.silenced_at IS NULL \
         ORDER BY follow_requests.id ASC",
    )
    .bind(account.id)
    .fetch_all(pool)
    .await?;

    for chunk in pairs.chunks(AUTHORIZE_BULK_LIMIT) {
        let args: Vec<Vec<serde_json::Value>> = chunk
            .iter()
            .map(|(account_id, target_account_id)| {
                vec![
                    serde_json::json!(account_id),
                    serde_json::json!(target_account_id),
                ]
            })
            .collect();
        workers::perform_bulk(redis, workers::authorize_follow(), args).await?;
    }

    Ok(())
}

async fn check_links(redis: &mut ConnectionManager, account: &AccountRow) -> AppResult<()> {
    if !account
        .fields()
        .iter()
        .any(crate::models::account_field::Field::requires_verification)
    {
        return Ok(());
    }

    workers::perform_async(
        redis,
        workers::verify_account_links(),
        vec![serde_json::json!(account.id)],
    )
    .await?;

    Ok(())
}

async fn process_hashtags(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    account: &AccountRow,
) -> AppResult<()> {
    let names: Vec<String> = crate::app::lib::extractor::extract_hashtags(&account.note)
        .into_iter()
        .map(|tag| tag.hashtag)
        .collect();

    account
        .set_tags_as_strings_indexed(pool, redis, &names)
        .await
}

async fn process_attribution_domains(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    account: &AccountRow,
) -> AppResult<()> {
    let cards: Vec<(i64, String)> = sqlx::query_as(
        "SELECT id, url FROM preview_cards WHERE unverified_author_account_id = $1 \
         ORDER BY id DESC LIMIT $2",
    )
    .bind(account.id)
    .bind(PREVIEW_CARD_REATTRIBUTION_LIMIT)
    .fetch_all(pool)
    .await?;

    let should_queue_worker = cards.len() as i64 == PREVIEW_CARD_REATTRIBUTION_LIMIT;

    let reattributed: Vec<i64> = cards
        .into_iter()
        .filter(|(_, url)| {
            crate::vendor::addressable_uri::Uri::parse_str(url)
                .ok()
                .and_then(|uri| uri.host().map(str::to_owned))
                .is_some_and(|host| account.decision(false).can_be_attributed_from(&host))
        })
        .map(|(id, _)| id)
        .collect();

    if !reattributed.is_empty() {
        sqlx::query(
            "UPDATE preview_cards SET author_account_id = $1, unverified_author_account_id = NULL \
             WHERE id = ANY($2) AND unverified_author_account_id = $1",
        )
        .bind(account.id)
        .bind(&reattributed)
        .execute(pool)
        .await?;
    }

    if should_queue_worker {
        workers::perform_async(
            redis,
            workers::update_link_card_attribution(),
            vec![serde_json::json!(account.id)],
        )
        .await?;
    }

    Ok(())
}
