use sqlx::PgPool;

use crate::error::AppResult;
use crate::models::account;

const BATCH_SIZE: i64 = 1_000;

pub async fn perform(pool: &PgPool, account_id: i64) -> AppResult<()> {
    let Some(row) = account::find_by_id(pool, account_id).await? else {
        return Ok(());
    };
    let decision = row.decision(false);

    let mut after_id = 0_i64;
    loop {
        let batch: Vec<(i64, Option<String>)> = sqlx::query_as(
            "SELECT id, url FROM preview_cards \
             WHERE unverified_author_account_id = $1 AND id > $2 ORDER BY id ASC LIMIT $3",
        )
        .bind(account_id)
        .bind(after_id)
        .bind(BATCH_SIZE)
        .fetch_all(pool)
        .await?;

        if batch.is_empty() {
            return Ok(());
        }
        after_id = batch[batch.len() - 1].0;

        let attributable: Vec<i64> = batch
            .iter()
            .filter(|(_, url)| {
                url.as_deref()
                    .and_then(crate::models::preview_card::domain)
                    .is_some_and(|domain| decision.can_be_attributed_from(&domain))
            })
            .map(|(id, _)| *id)
            .collect();

        if attributable.is_empty() {
            continue;
        }

        sqlx::query(
            "UPDATE preview_cards \
             SET author_account_id = $2, unverified_author_account_id = NULL, \
                 updated_at = (now() AT TIME ZONE 'UTC') \
             WHERE id = ANY($1) AND unverified_author_account_id = $2",
        )
        .bind(&attributable)
        .bind(account_id)
        .execute(pool)
        .await?;
    }
}
