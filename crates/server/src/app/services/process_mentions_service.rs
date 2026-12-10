use std::collections::HashSet;

use crate::app::services::activitypub_context::Context;
use crate::app::services::resolve_account_service;
use crate::error::AppResult;
use crate::models::account::{self, AccountRow};
use crate::models::concerns::attachmentable::Storage;
use crate::models::mention::Mention;

pub struct Draft<'a> {
    pub id: Option<i64>,
    pub account_id: i64,
    pub local: bool,
    pub text: &'a mut String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedMention {
    pub account_id: i64,
    pub silent: bool,
}

struct Pending {
    id: Option<i64>,
    account: AccountRow,
    stored_silent: Option<bool>,
}

pub async fn call(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    draft: &mut Draft<'_>,
) -> AppResult<Vec<ResolvedMention>> {
    if !draft.local {
        return Ok(Vec::new());
    }

    let previous = match draft.id {
        Some(id) => Mention::for_status(context.pool, id).await?,
        None => Vec::new(),
    };
    let mut current: Vec<Pending> = Vec::new();

    scan_text(context, storage, draft, &previous, &mut current).await?;
    assign_mentions(context, draft, &previous, &mut current).await?;

    Ok(current
        .into_iter()
        .map(|pending| ResolvedMention {
            account_id: pending.account.id,
            silent: false,
        })
        .collect())
}

async fn scan_text(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    draft: &mut Draft<'_>,
    previous: &[Mention],
    current: &mut Vec<Pending>,
) -> AppResult<()> {
    let source = draft.text.clone();
    let mut rewritten = String::with_capacity(source.len());
    let mut cursor = 0;

    for (start, end, handle) in account::mention_captures(&source) {
        rewritten.push_str(&source[cursor..start]);
        cursor = end;

        match resolve_mention(context, storage, &handle).await? {
            Some(account) => {
                if !current
                    .iter()
                    .any(|pending| pending.account.id == account.id)
                {
                    let stored = previous
                        .iter()
                        .find(|mention| mention.account_id == account.id);
                    current.push(Pending {
                        id: stored.map(|mention| mention.id),
                        account: account.clone(),
                        stored_silent: stored.map(|mention| mention.silent),
                    });
                }

                rewritten.push('@');
                rewritten.push_str(&account.acct());
            }
            None => rewritten.push_str(&source[start..end]),
        }
    }

    rewritten.push_str(&source[cursor..]);
    *draft.text = rewritten;

    if let Some(id) = draft.id {
        sqlx::query(
            "UPDATE statuses SET text = $2, updated_at = (now() AT TIME ZONE 'UTC') \
             WHERE id = $1 AND text IS DISTINCT FROM $2",
        )
        .bind(id)
        .bind(&*draft.text)
        .execute(context.pool)
        .await?;
    }

    Ok(())
}

async fn resolve_mention(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    handle: &str,
) -> AppResult<Option<AccountRow>> {
    let mut parts = handle.split('@');
    let username = parts.next().unwrap_or_default().to_owned();
    let domain = parts.next().map(str::to_owned);

    let domain = if context.tag_manager.local_domain(domain.as_deref()) {
        None
    } else {
        crate::vendor::addressable_host::normalize_domain(domain.as_deref())?
    };

    let mut mentioned = account::find_remote(context.pool, &username, domain.as_deref()).await?;

    if let Some(found) = &mentioned {
        if found.is_local() && !is_mentionable_local(context, found).await? {
            return Ok(None);
        }
    }

    if undeliverable(mentioned.as_ref()) {
        mentioned = resolve_account_service::call(
            context,
            storage,
            handle,
            &resolve_account_service::Options::default(),
        )
        .await?
        .unwrap_or(None);
    }

    if undeliverable(mentioned.as_ref())
        || mentioned
            .as_ref()
            .is_some_and(|found| found.decision(false).is_unavailable())
    {
        return Ok(None);
    }

    Ok(mentioned)
}

fn undeliverable(mentioned: Option<&AccountRow>) -> bool {
    match mentioned {
        None => true,
        Some(account) => !account.is_local() && !account.is_activitypub(),
    }
}

async fn is_mentionable_local(context: &Context<'_>, account: &AccountRow) -> AppResult<bool> {
    let row: Option<(Option<chrono::NaiveDateTime>, bool)> =
        sqlx::query_as("SELECT confirmed_at, approved FROM users WHERE account_id = $1")
            .bind(account.id)
            .fetch_optional(context.pool)
            .await?;

    Ok(match row {
        None => false,
        Some((confirmed_at, approved)) => confirmed_at.is_some() && approved,
    })
}

async fn assign_mentions(
    context: &mut Context<'_>,
    draft: &Draft<'_>,
    previous: &[Mention],
    current: &mut Vec<Pending>,
) -> AppResult<()> {
    if !current.is_empty() {
        let mentioned_domains: Vec<String> = current
            .iter()
            .filter_map(|pending| pending.account.domain.clone())
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();

        let blocked_domains: HashSet<String> = if mentioned_domains.is_empty() {
            HashSet::new()
        } else {
            sqlx::query_scalar::<_, String>(
                "SELECT domain FROM account_domain_blocks \
                 WHERE account_id = $1 AND domain = ANY($2)",
            )
            .bind(draft.account_id)
            .bind(&mentioned_domains)
            .fetch_all(context.pool)
            .await?
            .into_iter()
            .collect()
        };

        let mentioned_account_ids: Vec<i64> =
            current.iter().map(|pending| pending.account.id).collect();
        let blocked_account_ids: HashSet<i64> = sqlx::query_scalar::<_, i64>(
            "SELECT target_account_id FROM blocks \
             WHERE account_id = $1 AND target_account_id = ANY($2)",
        )
        .bind(draft.account_id)
        .bind(&mentioned_account_ids)
        .fetch_all(context.pool)
        .await?
        .into_iter()
        .collect();

        let mut kept = Vec::with_capacity(current.len());
        let mut dropped = Vec::new();
        for pending in current.drain(..) {
            let blocked = blocked_account_ids.contains(&pending.account.id)
                || pending
                    .account
                    .domain
                    .as_ref()
                    .is_some_and(|domain| blocked_domains.contains(domain));
            if blocked {
                dropped.push(pending);
            } else {
                kept.push(pending);
            }
        }
        *current = kept;

        for pending in dropped {
            let (Some(_), Some(status_id)) = (pending.id, draft.id) else {
                continue;
            };
            if let Some(mention) =
                Mention::find_by_pair(context.pool, pending.account.id, status_id).await?
            {
                mention.destroy(context.pool).await?;
            }
        }
    }

    let Some(status_id) = draft.id else {
        return Ok(());
    };

    for pending in current.iter() {
        match pending.stored_silent {
            None => {
                Mention::create(context.pool, pending.account.id, status_id, false).await?;
            }
            Some(true) => {
                sqlx::query(
                    "UPDATE mentions SET silent = FALSE, \
                     updated_at = (now() AT TIME ZONE 'UTC') WHERE id = $1",
                )
                .bind(pending.id.expect("a stored mention has an id"))
                .execute(context.pool)
                .await?;
            }
            Some(false) => {}
        }
    }

    let kept_ids: HashSet<i64> = current.iter().filter_map(|pending| pending.id).collect();
    let removed_ids: Vec<i64> = previous
        .iter()
        .filter(|mention| !kept_ids.contains(&mention.id))
        .map(|mention| mention.id)
        .collect();

    if !removed_ids.is_empty() {
        sqlx::query(
            "UPDATE mentions SET silent = TRUE, updated_at = (now() AT TIME ZONE 'UTC') \
             WHERE id = ANY($1) AND silent = FALSE",
        )
        .bind(&removed_ids)
        .execute(context.pool)
        .await?;
    }

    Ok(())
}
