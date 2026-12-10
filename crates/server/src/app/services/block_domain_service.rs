use chrono::NaiveDateTime;

use crate::app::services::delete_account_service::{self, Context};
use crate::app::workers;
use crate::error::AppResult;
use crate::models::account;
use crate::models::account_relationship_severance_event::AccountRelationshipSeveranceEvent;
use crate::models::concerns::attachmentable::Storage;
use crate::models::domain_block::{DomainBlock, Severity};
use crate::models::relationship_severance_event::{EventType, RelationshipSeveranceEvent};

const BATCH_SIZE: usize = 1_000;

pub struct Block {
    pub id: i64,
    pub rule: DomainBlock,
    pub created_at: NaiveDateTime,
}

pub async fn call(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    block: &Block,
    update: bool,
) -> AppResult<()> {
    let mut event: Option<RelationshipSeveranceEvent> = None;

    process_domain_block(context, storage, block, &mut event).await?;

    if update {
        process_retroactive_updates(context, block).await?;
    }

    notify_of_severed_relationships(context, event.as_ref()).await
}

fn pattern(domain: &str) -> String {
    format!("%.{domain}")
}

async fn process_retroactive_updates(context: &Context<'_>, block: &Block) -> AppResult<()> {
    if block.rule.severity != Severity::Silence {
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "UPDATE accounts SET silenced_at = NULL WHERE {} AND silenced_at = $2",
            account::BY_DOMAIN_AND_SUBDOMAINS_PREDICATE
        )))
        .bind(pattern(&block.rule.domain))
        .bind(block.created_at)
        .execute(context.pool)
        .await?;
    }

    if block.rule.severity != Severity::Suspend {
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "UPDATE accounts SET suspended_at = NULL, suspension_origin = NULL \
             WHERE {} AND suspended_at = $2",
            account::BY_DOMAIN_AND_SUBDOMAINS_PREDICATE
        )))
        .bind(pattern(&block.rule.domain))
        .bind(block.created_at)
        .execute(context.pool)
        .await?;
    }

    Ok(())
}

async fn process_domain_block(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    block: &Block,
    event: &mut Option<RelationshipSeveranceEvent>,
) -> AppResult<()> {
    match block.rule.severity {
        Severity::Silence => silence_accounts(context, block).await?,
        Severity::Suspend => suspend_accounts(context, storage, block, event).await?,
        Severity::Noop => {}
    }

    if block.rule.severity == Severity::Suspend {
        workers::perform_async(
            context.redis,
            workers::purge_custom_emoji(),
            vec![serde_json::json!(block.rule.domain)],
        )
        .await?;
    } else if block.rule.reject_media {
        workers::perform_async(
            context.redis,
            workers::domain_clear_media(),
            vec![serde_json::json!(block.id)],
        )
        .await?;
    }

    Ok(())
}

async fn silence_accounts(context: &Context<'_>, block: &Block) -> AppResult<()> {
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "UPDATE accounts SET silenced_at = $2 WHERE {} AND silenced_at IS NULL",
        account::BY_DOMAIN_AND_SUBDOMAINS_PREDICATE
    )))
    .bind(pattern(&block.rule.domain))
    .bind(block.created_at)
    .execute(context.pool)
    .await?;
    Ok(())
}

async fn suspend_accounts(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    block: &Block,
    event: &mut Option<RelationshipSeveranceEvent>,
) -> AppResult<()> {
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "UPDATE accounts SET suspended_at = $2, suspension_origin = $3 \
         WHERE {} AND suspended_at IS NULL AND requested_deletion_at IS NULL",
        account::BY_DOMAIN_AND_SUBDOMAINS_PREDICATE
    )))
    .bind(pattern(&block.rule.domain))
    .bind(block.created_at)
    .bind(account::SuspensionOrigin::Local.as_i32())
    .execute(context.pool)
    .await?;

    let ids: Vec<i64> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT id FROM accounts WHERE {} AND suspended_at = $2 ORDER BY id ASC",
        account::BY_DOMAIN_AND_SUBDOMAINS_PREDICATE
    )))
    .bind(pattern(&block.rule.domain))
    .bind(block.created_at)
    .fetch_all(context.pool)
    .await?;

    if ids.is_empty() {
        return Ok(());
    }

    let severance = RelationshipSeveranceEvent::create(
        context.pool,
        EventType::DomainBlock,
        &block.rule.domain,
    )
    .await?;
    let severance_id = severance.id;
    *event = Some(severance);

    for batch in ids.chunks(1_000) {
        for mut found in account::find_by_ids(context.pool, batch).await? {
            delete_account_service::call(
                context,
                storage,
                &mut found,
                &delete_account_service::Options {
                    reserve_username: true,
                    suspended_at: Some(block.created_at),
                    relationship_severance_event_id: Some(severance_id),
                    ..delete_account_service::Options::default()
                },
            )
            .await?;
        }
    }

    Ok(())
}

async fn notify_of_severed_relationships(
    context: &mut Context<'_>,
    event: Option<&RelationshipSeveranceEvent>,
) -> AppResult<()> {
    let Some(event) = event else {
        return Ok(());
    };

    let accounts = event.affected_local_accounts(context.pool).await?;

    for chunk in accounts.chunks(BATCH_SIZE) {
        let mut args = Vec::with_capacity(chunk.len());
        for account in chunk {
            let record =
                AccountRelationshipSeveranceEvent::create(context.pool, account.id, event.id)
                    .await?;
            args.push(vec![
                serde_json::json!(account.id),
                serde_json::json!(record.id),
                serde_json::json!("AccountRelationshipSeveranceEvent"),
                serde_json::json!("severed_relationships"),
            ]);
        }
        workers::perform_bulk(context.redis, workers::local_notification(), args).await?;
    }

    Ok(())
}
