use std::collections::BTreeMap;

use redis::aio::ConnectionManager;
use serde_json::Value;
use sqlx::PgPool;

use crate::app::services::{
    block_service, follow_service, mute_service, unblock_service, unfollow_service, unmute_service,
};
use crate::app::workers;
use crate::config::MastodonConfig;
use crate::error::AppResult;
use crate::models::account::{self, AccountRow};
use crate::models::bulk_import::{BulkImport, ImportType, State};
use crate::models::bulk_import_row::BulkImportRow;
use crate::models::list::{List, RepliesPolicy};

pub struct Context<'a> {
    pub pool: &'a PgPool,
    pub redis: &'a mut ConnectionManager,
    pub config: &'a MastodonConfig,
    pub local_domain: &'a str,
    pub root_url: Option<&'a str>,
    pub renderer: &'a crate::app::lib::inline_renderer::Renderer,
    pub payload_context: &'a crate::app::serializers::ap_hydrate::PayloadContext<'a>,
}

pub async fn call(context: &mut Context<'_>, import: &BulkImport) -> AppResult<BulkImport> {
    let account = account::find(context.pool, import.account_id).await?;

    let outcome = perform(context, import, &account).await;

    match outcome {
        Ok(()) => {
            let refreshed = BulkImport::find(context.pool, import.id).await?;
            if refreshed.is_processing_complete() {
                return finish(context.pool, import.id).await;
            }
            Ok(refreshed)
        }
        Err(error) => {
            finish(context.pool, import.id).await?;
            Err(error)
        }
    }
}

async fn finish(pool: &PgPool, import_id: i64) -> AppResult<BulkImport> {
    sqlx::query(
        "UPDATE bulk_imports SET state = $2, finished_at = (now() AT TIME ZONE 'UTC'), \
         updated_at = (now() AT TIME ZONE 'UTC') WHERE id = $1",
    )
    .bind(import_id)
    .bind(State::Finished.as_i32())
    .execute(pool)
    .await?;

    BulkImport::find(pool, import_id).await
}

async fn perform(
    context: &mut Context<'_>,
    import: &BulkImport,
    account: &AccountRow,
) -> AppResult<()> {
    match import.import_type() {
        Some(ImportType::Following) => import_follows(context, import, account).await,
        Some(ImportType::Blocking) => import_blocks(context, import, account).await,
        Some(ImportType::Muting) => import_mutes(context, import, account).await,
        Some(ImportType::DomainBlocking) => import_domain_blocks(context, import, account).await,
        Some(ImportType::Bookmarks) => import_bookmarks(context, import, account).await,
        Some(ImportType::Lists) => import_lists(context, import, account).await,
        Some(ImportType::CustomFilters) => import_custom_filters(context, import, account).await,
        None => Ok(()),
    }
}

fn rows_by_acct(rows: Vec<BulkImportRow>, local_domain: &str) -> BTreeMap<String, BulkImportRow> {
    let suffix = format!("@{local_domain}");
    let mut map = BTreeMap::new();
    for row in rows {
        let acct = row
            .data
            .as_ref()
            .and_then(|data| data.get("acct"))
            .and_then(Value::as_str)
            .unwrap_or_default();
        let key = acct.strip_suffix(&suffix).unwrap_or(acct).to_owned();
        map.insert(key, row);
    }
    map
}

async fn push_rows(redis: &mut ConnectionManager, rows: &[BulkImportRow]) -> AppResult<()> {
    if rows.is_empty() {
        return Ok(());
    }
    let args = rows
        .iter()
        .map(|row| vec![serde_json::json!(row.id)])
        .collect();
    workers::perform_bulk(redis, workers::import_row(), args).await?;
    Ok(())
}

async fn count_row(pool: &PgPool, import_id: i64) -> AppResult<()> {
    sqlx::query(
        "UPDATE bulk_imports SET processed_items = processed_items + 1, \
         imported_items = imported_items + 1, updated_at = (now() AT TIME ZONE 'UTC') \
         WHERE id = $1",
    )
    .bind(import_id)
    .execute(pool)
    .await?;
    Ok(())
}

async fn import_follows(
    context: &mut Context<'_>,
    import: &BulkImport,
    account: &AccountRow,
) -> AppResult<()> {
    let mut rows = rows_by_acct(
        BulkImportRow::for_import(context.pool, import.id).await?,
        context.local_domain,
    );

    if import.overwrite {
        let followee_ids: Vec<i64> = sqlx::query_scalar(
            "SELECT target_account_id FROM follows WHERE account_id = $1 ORDER BY id ASC",
        )
        .bind(account.id)
        .fetch_all(context.pool)
        .await?;

        for batch in followee_ids.chunks(1_000) {
            for followee in account::find_many(context.pool, batch).await? {
                match rows.remove(&followee.acct()) {
                    None => {
                        let undo = |id| {
                            crate::app::serializers::ap_hydrate::relation_payload(
                                &context.renderer.ctx,
                                account,
                                &followee,
                                id,
                                None,
                                crate::app::serializers::ap_serializer::undo_follow,
                            )
                        };
                        let reject = |id| {
                            crate::app::serializers::ap_hydrate::relation_payload(
                                &context.renderer.ctx,
                                account,
                                &followee,
                                id,
                                None,
                                crate::app::serializers::ap_serializer::reject_follow,
                            )
                        };
                        unfollow_service::call(
                            context.pool,
                            context.redis,
                            account,
                            &followee,
                            false,
                            undo,
                            reject,
                        )
                        .await?;
                    }
                    Some(row) => {
                        row.destroy(context.pool).await?;
                        count_row(context.pool, import.id).await?;

                        let data = row.data.clone().unwrap_or(Value::Null);
                        follow_service::call(
                            context.pool,
                            context.redis,
                            context.config,
                            account,
                            Some(&followee),
                            &follow_service::Options {
                                root_url: context.root_url.map(str::to_owned),
                                reblogs: data.get("show_reblogs").and_then(Value::as_bool),
                                notify: data.get("notify").and_then(Value::as_bool),
                                languages: data.get("languages").and_then(|value| {
                                    value.as_array().map(|items| {
                                        items
                                            .iter()
                                            .filter_map(|item| item.as_str().map(str::to_owned))
                                            .collect()
                                    })
                                }),
                                ..follow_service::Options::default()
                            },
                            &|request| {
                                crate::app::serializers::ap_hydrate::relation_payload(
                                    &context.renderer.ctx,
                                    account,
                                    &followee,
                                    request.id,
                                    request.uri.clone(),
                                    crate::app::serializers::ap_serializer::follow,
                                )
                            },
                        )
                        .await?;
                    }
                }
            }
        }
    }

    let remaining: Vec<BulkImportRow> = rows.into_values().collect();
    push_rows(context.redis, &remaining).await
}

async fn import_blocks(
    context: &mut Context<'_>,
    import: &BulkImport,
    account: &AccountRow,
) -> AppResult<()> {
    let mut rows = rows_by_acct(
        BulkImportRow::for_import(context.pool, import.id).await?,
        context.local_domain,
    );

    if import.overwrite {
        let blocked_ids: Vec<i64> = sqlx::query_scalar(
            "SELECT target_account_id FROM blocks WHERE account_id = $1 ORDER BY id ASC",
        )
        .bind(account.id)
        .fetch_all(context.pool)
        .await?;

        for batch in blocked_ids.chunks(1_000) {
            for blocked in account::find_many(context.pool, batch).await? {
                match rows.remove(&blocked.acct()) {
                    None => {
                        let block = crate::models::block::Block::find_by_pair(
                            context.pool,
                            account.id,
                            blocked.id,
                        )
                        .await?;
                        let payload = block
                            .map(|block| {
                                crate::app::serializers::ap_hydrate::relation_payload(
                                    &context.renderer.ctx,
                                    account,
                                    &blocked,
                                    block.id,
                                    block.uri,
                                    crate::app::serializers::ap_serializer::undo_block,
                                )
                            })
                            .unwrap_or_default();
                        unblock_service::call(
                            context.pool,
                            context.redis,
                            account,
                            &blocked,
                            |_| payload,
                        )
                        .await?;
                    }
                    Some(row) => {
                        row.destroy(context.pool).await?;
                        count_row(context.pool, import.id).await?;
                        block_service::call(
                            context.pool,
                            context.redis,
                            account,
                            &blocked,
                            context.renderer,
                            context.payload_context,
                            context.root_url,
                        )
                        .await?;
                    }
                }
            }
        }
    }

    let remaining: Vec<BulkImportRow> = rows.into_values().collect();
    push_rows(context.redis, &remaining).await
}

async fn import_mutes(
    context: &mut Context<'_>,
    import: &BulkImport,
    account: &AccountRow,
) -> AppResult<()> {
    let mut rows = rows_by_acct(
        BulkImportRow::for_import(context.pool, import.id).await?,
        context.local_domain,
    );

    if import.overwrite {
        let muted_ids: Vec<i64> = sqlx::query_scalar(
            "SELECT target_account_id FROM mutes WHERE account_id = $1 ORDER BY id ASC",
        )
        .bind(account.id)
        .fetch_all(context.pool)
        .await?;

        for batch in muted_ids.chunks(1_000) {
            for muted in account::find_many(context.pool, batch).await? {
                match rows.remove(&muted.acct()) {
                    None => {
                        unmute_service::call(context.pool, context.redis, account, muted.id)
                            .await?;
                    }
                    Some(row) => {
                        let data = row.data.clone().unwrap_or(Value::Null);
                        row.destroy(context.pool).await?;
                        count_row(context.pool, import.id).await?;
                        mute_service::call(
                            context.pool,
                            context.redis,
                            account,
                            muted.id,
                            data.get("hide_notifications").and_then(Value::as_bool),
                            0,
                        )
                        .await?;
                    }
                }
            }
        }
    }

    let remaining: Vec<BulkImportRow> = rows.into_values().collect();
    push_rows(context.redis, &remaining).await
}

async fn import_domain_blocks(
    context: &mut Context<'_>,
    import: &BulkImport,
    account: &AccountRow,
) -> AppResult<()> {
    let rows = BulkImportRow::for_import(context.pool, import.id).await?;
    let mut domains: Vec<String> = rows
        .iter()
        .map(|row| {
            row.data
                .as_ref()
                .and_then(|data| data.get("domain"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        })
        .collect();

    if import.overwrite {
        let existing: Vec<String> = sqlx::query_scalar(
            "SELECT domain FROM account_domain_blocks WHERE account_id = $1 ORDER BY id ASC",
        )
        .bind(account.id)
        .fetch_all(context.pool)
        .await?;

        for blocked_domain in existing {
            match domains.iter().position(|domain| *domain == blocked_domain) {
                Some(index) => {
                    domains.remove(index);
                }
                None => {
                    sqlx::query(
                        "DELETE FROM account_domain_blocks WHERE account_id = $1 AND domain = $2",
                    )
                    .bind(account.id)
                    .bind(&blocked_domain)
                    .execute(context.pool)
                    .await?;
                }
            }
        }
    }

    sqlx::query("DELETE FROM bulk_import_rows WHERE bulk_import_id = $1")
        .bind(import.id)
        .execute(context.pool)
        .await?;

    for domain in &domains {
        account
            .block_domain(context.pool, context.redis, domain)
            .await?;
    }

    sqlx::query(
        "UPDATE bulk_imports SET processed_items = total_items, imported_items = total_items, \
         updated_at = (now() AT TIME ZONE 'UTC') WHERE id = $1",
    )
    .bind(import.id)
    .execute(context.pool)
    .await?;

    if !domains.is_empty() {
        let args = domains
            .iter()
            .map(|domain| vec![serde_json::json!(account.id), serde_json::json!(domain)])
            .collect();
        workers::perform_bulk(context.redis, workers::after_account_domain_block(), args).await?;
    }

    Ok(())
}

async fn import_bookmarks(
    context: &mut Context<'_>,
    import: &BulkImport,
    account: &AccountRow,
) -> AppResult<()> {
    let mut rows: BTreeMap<String, BulkImportRow> = BTreeMap::new();
    for row in BulkImportRow::for_import(context.pool, import.id).await? {
        let uri = row
            .data
            .as_ref()
            .and_then(|data| data.get("uri"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        rows.insert(uri, row);
    }

    if import.overwrite {
        let bookmarks: Vec<(i64, Option<String>)> = sqlx::query_as(
            "SELECT bookmarks.id, statuses.uri FROM bookmarks \
             INNER JOIN statuses ON statuses.id = bookmarks.status_id \
             WHERE bookmarks.account_id = $1 ORDER BY bookmarks.id ASC",
        )
        .bind(account.id)
        .fetch_all(context.pool)
        .await?;

        for (bookmark_id, uri) in bookmarks {
            match uri.and_then(|uri| rows.remove(&uri)) {
                None => {
                    sqlx::query("DELETE FROM bookmarks WHERE id = $1")
                        .bind(bookmark_id)
                        .execute(context.pool)
                        .await?;
                }
                Some(row) => {
                    row.destroy(context.pool).await?;
                    count_row(context.pool, import.id).await?;
                }
            }
        }
    }

    let remaining: Vec<BulkImportRow> = rows.into_values().collect();
    push_rows(context.redis, &remaining).await
}

async fn import_lists(
    context: &mut Context<'_>,
    import: &BulkImport,
    account: &AccountRow,
) -> AppResult<()> {
    let rows = BulkImportRow::for_import(context.pool, import.id).await?;
    let mut included: Vec<String> = Vec::new();
    for row in &rows {
        let title = row
            .data
            .as_ref()
            .and_then(|data| data.get("list_name"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        if !included.contains(&title) {
            included.push(title);
        }
    }

    if import.overwrite {
        let doomed: Vec<i64> = sqlx::query_scalar(
            "SELECT id FROM lists WHERE account_id = $1 AND NOT (title = ANY($2))",
        )
        .bind(account.id)
        .bind(&included)
        .fetch_all(context.pool)
        .await?;
        for list_id in doomed {
            if let Some(list) = List::find(context.pool, list_id).await? {
                list.destroy(context.pool, context.redis).await?;
            }
        }

        sqlx::query(
            "DELETE FROM list_accounts WHERE list_id IN \
             (SELECT id FROM lists WHERE account_id = $1)",
        )
        .bind(account.id)
        .execute(context.pool)
        .await?;
    }

    for title in &included {
        let existing: Option<i64> = sqlx::query_scalar(
            "SELECT id FROM lists WHERE account_id = $1 AND title = $2 ORDER BY id ASC LIMIT 1",
        )
        .bind(account.id)
        .bind(title)
        .fetch_optional(context.pool)
        .await?;

        if existing.is_none() {
            List::create(
                context.pool,
                account.id,
                title,
                RepliesPolicy::DEFAULT,
                false,
            )
            .await?;
        }
    }

    push_rows(context.redis, &rows).await
}

async fn import_custom_filters(
    context: &mut Context<'_>,
    import: &BulkImport,
    account: &AccountRow,
) -> AppResult<()> {
    let rows = BulkImportRow::for_import(context.pool, import.id).await?;

    if import.overwrite {
        let filter_ids: Vec<i64> =
            sqlx::query_scalar("SELECT id FROM custom_filters WHERE account_id = $1")
                .bind(account.id)
                .fetch_all(context.pool)
                .await?;
        for filter_id in filter_ids {
            crate::models::custom_filter::FilterRecord::find_for_account(
                context.pool,
                account.id,
                filter_id,
            )
            .await?
            .destroy(context.pool, context.redis)
            .await?;
        }
    }

    push_rows(context.redis, &rows).await
}
