use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::lib::inline_renderer::Renderer;
use crate::app::serializers::ap_hydrate::{self, PayloadContext};
use crate::app::workers;
use crate::error::AppResult;
use crate::models::quote::Quote;

/// `RevokeQuoteService.new.call(quote) if quote.quoted_account&.local? && quote.accepted?`, as
/// upstream runs it where a status goes or quotes another post, its stamp deletion signed ahead.
pub struct Revocation {
    quote: Quote,
    payload: Option<String>,
}

impl Revocation {
    pub async fn of_status(
        pool: &PgPool,
        renderer: &Renderer,
        payloads: &PayloadContext<'_>,
        status_id: i64,
    ) -> AppResult<Option<Self>> {
        match Quote::find_by_status(pool, status_id).await? {
            Some(quote) => Self::of(pool, renderer, payloads, quote).await,
            None => Ok(None),
        }
    }

    /// For a status an inbound activity removes or changes.
    pub async fn of_status_inbound(
        context: &crate::app::services::activitypub_context::Context<'_>,
        status_id: i64,
    ) -> AppResult<Option<Self>> {
        match Quote::find_by_status(context.pool, status_id).await? {
            Some(quote) => Self::of_inbound(context, quote).await,
            None => Ok(None),
        }
    }

    pub async fn of_inbound(
        context: &crate::app::services::activitypub_context::Context<'_>,
        quote: Quote,
    ) -> AppResult<Option<Self>> {
        let created = crate::app::services::activitypub_context::signature_created(context.now);
        // The stamp is always signed: the authorized fetch mode goes unread.
        let payloads = PayloadContext {
            loader: context.loader,
            authorized_fetch_mode: false,
            created: &created,
        };
        Self::of(context.pool, Renderer::shared(), &payloads, quote).await
    }

    pub async fn of(
        pool: &PgPool,
        renderer: &Renderer,
        payloads: &PayloadContext<'_>,
        quote: Quote,
    ) -> AppResult<Option<Self>> {
        let Some(quoted_account_id) = quote.quoted_account_id.filter(|_| quote.is_accepted())
        else {
            return Ok(None);
        };
        if !crate::models::account::find_by_id(pool, quoted_account_id)
            .await?
            .is_some_and(|account| account.is_local())
        {
            return Ok(None);
        }
        let payload = signed_activity_json(pool, renderer, payloads, &quote).await?;
        Ok(Some(Self { quote, payload }))
    }

    /// Revokes, and hands back the quote as it now stands.
    pub async fn apply(self, pool: &PgPool, redis: &mut ConnectionManager) -> AppResult<Quote> {
        let Self { mut quote, payload } = self;
        call(pool, redis, &mut quote, payload).await?;
        Ok(quote)
    }
}

/// `signed_activity_json`: the stamp deletion, always signed, built before the quote moves on.
pub async fn signed_activity_json(
    pool: &PgPool,
    renderer: &Renderer,
    payloads: &PayloadContext<'_>,
    quote: &Quote,
) -> AppResult<Option<String>> {
    match ap_hydrate::delete_quote_authorization(pool, renderer, quote).await? {
        Some((doc, signer)) => Ok(Some(
            ap_hydrate::sign_always(pool, renderer, payloads, &doc, &signer, true).await?,
        )),
        None => Ok(None),
    }
}

pub async fn call(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    quote: &mut Quote,
    payload: Option<String>,
) -> AppResult<()> {
    let quoted_account_id = quote.quoted_account_id;
    quote.reject(pool).await?;

    workers::perform_async(
        redis,
        workers::distribution(),
        vec![
            serde_json::json!(quote.status_id),
            serde_json::json!({ "update": true }),
        ],
    )
    .await?;

    let Some(quoted_status_id) = quote.quoted_status_id else {
        return Ok(());
    };
    let Some(account_id) = quoted_account_id else {
        return Ok(());
    };
    let Some(body) = payload else {
        return Ok(());
    };

    let mut inboxes =
        crate::app::lib::status_reach_finder::find_inboxes(pool, quote.status_id, true).await?;
    for inbox in
        crate::app::lib::status_reach_finder::find_inboxes(pool, quoted_status_id, true).await?
    {
        if !inboxes.contains(&inbox) {
            inboxes.push(inbox);
        }
    }

    let args: Vec<Vec<serde_json::Value>> = inboxes
        .into_iter()
        .map(|inbox_url| {
            vec![
                serde_json::json!(body),
                serde_json::json!(account_id),
                serde_json::json!(inbox_url),
            ]
        })
        .collect();
    workers::perform_bulk(redis, workers::activitypub_delivery(), args).await?;

    Ok(())
}
