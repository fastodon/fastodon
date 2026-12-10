use crate::app::services::delete_account_service::{self, Context};
use crate::error::AppResult;
use crate::models::account;
use crate::models::concerns::attachmentable::Storage;
use crate::models::relationship_severance_event::EventType;

pub async fn call(context: &mut Context<'_>, storage: &Storage<'_>, domain: &str) -> AppResult<()> {
    purge_relationship_severance_events(context, domain).await?;
    purge_accounts(context, storage, domain).await?;
    purge_emojis(context, storage, domain).await?;

    crate::models::instance::Instance::refresh(context.pool).await
}

async fn purge_relationship_severance_events(context: &Context<'_>, domain: &str) -> AppResult<()> {
    sqlx::query(
        "UPDATE relationship_severance_events SET purged = TRUE \
         WHERE type = ANY($1) AND target_name = $2",
    )
    .bind(vec![
        EventType::DomainBlock as i32,
        EventType::UserDomainBlock as i32,
    ])
    .bind(domain)
    .execute(context.pool)
    .await?;
    Ok(())
}

async fn purge_accounts(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    domain: &str,
) -> AppResult<()> {
    let ids: Vec<i64> = sqlx::query_scalar(
        "SELECT id FROM accounts WHERE domain IS NOT NULL AND domain = $1 ORDER BY id ASC",
    )
    .bind(domain)
    .fetch_all(context.pool)
    .await?;

    for batch in ids.chunks(1_000) {
        for mut found in account::find_by_ids(context.pool, batch).await? {
            delete_account_service::call(
                context,
                storage,
                &mut found,
                &delete_account_service::Options {
                    reserve_username: false,
                    skip_side_effects: true,
                    ..delete_account_service::Options::default()
                },
            )
            .await?;
        }
    }

    Ok(())
}

async fn purge_emojis(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    domain: &str,
) -> AppResult<()> {
    let emojis = sqlx::query_as::<_, crate::models::custom_emoji::CustomEmojiRow>(
        sqlx::AssertSqlSafe(format!(
            "SELECT {} FROM custom_emojis WHERE domain IS NOT NULL AND domain = $1 ORDER BY id ASC",
            crate::models::custom_emoji::COLUMNS
        )),
    )
    .bind(domain)
    .fetch_all(context.pool)
    .await?;

    for emoji in emojis {
        emoji
            .destroy(context.pool, context.redis, storage)
            .await
            .map_err(|error| crate::error::AppError::Internal(format!("{error:?}")))?;
    }

    Ok(())
}
