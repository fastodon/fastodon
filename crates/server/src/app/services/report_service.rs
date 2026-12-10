use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::lib::account_statuses_filter::{self, Audience, Params, Scope};
use crate::app::serializers::ap_serializer::{self, Ctx, Flag};
use crate::app::workers;
use crate::error::{AppError, AppResult};
use crate::models::account::{self, AccountRow};
use crate::models::collection::Collection;
use crate::models::collection_report::CollectionReport;
use crate::models::report::{Category, NewReport, Report};
use crate::models::status::StatusRow;
use crate::models::user_role::Privilege;

#[derive(Debug, Clone, Default)]
pub struct Options {
    pub status_ids: Vec<i64>,
    pub collection_ids: Vec<i64>,
    pub comment: String,
    pub category: Option<String>,
    pub rule_ids: Option<Vec<i64>>,
    pub application_id: Option<i64>,
    pub uri: Option<String>,
    pub forward: Option<String>,
    pub forward_to_domains: Option<Vec<String>>,
}

pub async fn call(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    context: &Ctx,
    source: &AccountRow,
    target: &AccountRow,
    options: &Options,
) -> AppResult<Report> {
    if target.decision(false).is_unavailable() {
        return Err(AppError::NotFound);
    }

    let rule_ids = options
        .rule_ids
        .as_ref()
        .filter(|ids| !ids.is_empty())
        .cloned();
    let category = if rule_ids.is_some() {
        Category::Violation
    } else {
        options
            .category
            .as_deref()
            .filter(|name| !name.is_empty())
            .and_then(Category::from_name)
            .unwrap_or(Category::Other)
    };

    let forward_to_domains = forward_to_domains(options, target);
    let forward =
        !target.is_local() && crate::vendor::active_model::truthy(options.forward.as_deref());
    let forward_to_origin = forward
        && target
            .domain
            .as_deref()
            .is_some_and(|domain| forward_to_domains.iter().any(|entry| entry == domain));

    let status_ids = reported_status_ids(pool, source, target, &options.status_ids).await?;
    let collection_ids = reported_collection_ids(pool, target, &options.collection_ids).await?;

    let report = Report::create(
        pool,
        redis,
        NewReport {
            account_id: source.id,
            target_account_id: target.id,
            application_id: options.application_id,
            category,
            comment: options.comment.clone(),
            is_local: source.is_local(),
            rule_ids,
            status_ids: status_ids.clone(),
            forwarded: Some(forward_to_origin),
            uri: options.uri.clone(),
        },
        &context.routes.root_url(),
    )
    .await?;

    for collection_id in &collection_ids {
        CollectionReport::create(pool, *collection_id, report.id).await?;
    }

    notify_staff(pool, redis, &report).await?;

    if forward {
        let payload = payload(pool, context, &report, source, target, &collection_ids).await?;
        let representative = account::representative(pool).await?;

        if forward_to_origin {
            workers::perform_async(
                redis,
                workers::activitypub_delivery(),
                vec![
                    serde_json::json!(payload),
                    serde_json::json!(representative.id),
                    serde_json::json!(target.inbox_url),
                ],
            )
            .await?;
        }

        for inbox_url in
            replied_to_inboxes(pool, target, &forward_to_domains, &report.status_ids).await?
        {
            workers::perform_async(
                redis,
                workers::activitypub_delivery(),
                vec![
                    serde_json::json!(payload),
                    serde_json::json!(representative.id),
                    serde_json::json!(inbox_url),
                ],
            )
            .await?;
        }
    }

    Ok(report)
}

fn forward_to_domains(options: &Options, target: &AccountRow) -> Vec<String> {
    let requested = match &options.forward_to_domains {
        Some(domains) => domains.clone(),
        None => target.domain.clone().into_iter().collect(),
    };

    let mut normalized = Vec::with_capacity(requested.len());
    for domain in requested {
        if let Ok(Some(domain)) = crate::vendor::addressable_host::normalize_domain(Some(&domain)) {
            if !normalized.contains(&domain) {
                normalized.push(domain);
            }
        }
    }
    normalized
}

async fn reported_status_ids(
    pool: &PgPool,
    source: &AccountRow,
    target: &AccountRow,
    requested: &[i64],
) -> AppResult<Vec<i64>> {
    if source.is_local() {
        let visible = account_statuses_filter::results_scoped(
            pool,
            target.id,
            Some(source.id),
            Params::default(),
            Audience::Public,
            Scope {
                with_discarded: true,
                ids: Some(requested),
            },
        )
        .await?;
        if visible.len() != requested.len() {
            return Err(AppError::NotFound);
        }
        return Ok(visible);
    }

    let domain = source.domain.clone().unwrap_or_default().to_lowercase();
    let has_followers = sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS (SELECT 1 FROM follows \
         INNER JOIN accounts ON accounts.id = follows.account_id \
         WHERE follows.target_account_id = $1 AND lower(accounts.domain) = $2)",
    )
    .bind(target.id)
    .bind(&domain)
    .fetch_one(pool)
    .await?;

    let visibilities: &[i32] = if has_followers { &[0, 1, 2] } else { &[0, 1] };

    Ok(sqlx::query_scalar::<_, i64>(
        "SELECT statuses.id FROM statuses \
         WHERE statuses.account_id = $1 AND statuses.id = ANY($2) \
           AND (statuses.visibility = ANY($3) OR EXISTS ( \
                 SELECT 1 FROM mentions \
                 INNER JOIN accounts ON accounts.id = mentions.account_id \
                 WHERE mentions.status_id = statuses.id AND lower(accounts.domain) = $4)) \
         ORDER BY statuses.id",
    )
    .bind(target.id)
    .bind(requested)
    .bind(visibilities)
    .bind(&domain)
    .fetch_all(pool)
    .await?)
}

async fn reported_collection_ids(
    pool: &PgPool,
    target: &AccountRow,
    requested: &[i64],
) -> AppResult<Vec<i64>> {
    let found = sqlx::query_scalar::<_, i64>(
        "SELECT id FROM collections WHERE account_id = $1 AND id = ANY($2) ORDER BY id",
    )
    .bind(target.id)
    .bind(requested)
    .fetch_all(pool)
    .await?;
    if found.len() != requested.len() {
        return Err(AppError::NotFound);
    }
    Ok(found)
}

async fn notify_staff(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    report: &Report,
) -> AppResult<()> {
    if report.unresolved_siblings(pool).await? {
        return Ok(());
    }

    let user_ids =
        crate::models::user::PersistedUser::those_who_can(pool, &[Privilege::ManageReports])
            .await?;

    for user_id in user_ids {
        let (account_id,): (i64,) = sqlx::query_as("SELECT account_id FROM users WHERE id = $1")
            .bind(user_id)
            .fetch_one(pool)
            .await?;

        workers::perform_async(
            redis,
            workers::local_notification(),
            vec![
                serde_json::json!(account_id),
                serde_json::json!(report.id),
                serde_json::json!("Report"),
                serde_json::json!("admin.report"),
            ],
        )
        .await?;

        let settings = crate::models::concerns::user::has_settings::HasSettings::load(
            pool,
            user_id,
            &crate::models::user::mailer_locale(),
        )
        .await
        .map_err(|error| AppError::Internal(error.to_string()))?;

        if settings.allows_report_emails() {
            workers::admin_mail_delivery::enqueue(
                redis,
                account_id,
                workers::admin_mail_delivery::Action::NewReport {
                    report_id: report.id,
                },
                &crate::models::user::mailer_locale(),
            )
            .await?;
        }
    }

    Ok(())
}

async fn replied_to_inboxes(
    pool: &PgPool,
    target: &AccountRow,
    forward_to_domains: &[String],
    status_ids: &[i64],
) -> AppResult<Vec<String>> {
    let urls = sqlx::query_scalar::<_, String>(
        "SELECT coalesce(nullif(accounts.shared_inbox_url, ''), accounts.inbox_url) \
                AS preferred_inbox_url \
         FROM accounts \
         WHERE accounts.domain IS NOT NULL AND accounts.domain = ANY($1) \
           AND accounts.protocol = 1 \
           AND accounts.id IN ( \
                 SELECT statuses.in_reply_to_account_id FROM statuses \
                 WHERE statuses.id = ANY($2) AND statuses.in_reply_to_account_id IS NOT NULL) \
         GROUP BY preferred_inbox_url",
    )
    .bind(forward_to_domains)
    .bind(status_ids)
    .fetch_all(pool)
    .await?;

    let available = account::keep_available_inboxes(pool, urls).await?;
    Ok(available
        .into_iter()
        .filter(|url| *url != target.inbox_url && *url != target.shared_inbox_url)
        .collect())
}

async fn payload(
    pool: &PgPool,
    context: &Ctx,
    report: &Report,
    source: &AccountRow,
    target: &AccountRow,
    collection_ids: &[i64],
) -> AppResult<String> {
    let representative = account::representative(pool).await?;

    let reported = StatusRow::find_many(pool, &report.status_ids).await?;
    let author_ids: Vec<i64> = reported.iter().map(|status| status.account_id).collect();
    let authors = account::find_many(pool, &author_ids).await?;
    let statuses: Vec<_> = reported
        .iter()
        .zip(&authors)
        .map(|(status, author)| crate::app::lib::inline_renderer::status_ref(status, author, None))
        .collect();

    let mut collections = Vec::with_capacity(collection_ids.len());
    for collection_id in collection_ids {
        let collection = Collection::find(pool, *collection_id).await?;
        let owner = account::find(pool, collection.account_id).await?;
        collections.push(ap_serializer::CollectionRef {
            id: collection.id,
            local: collection.local,
            uri: collection.uri.clone(),
            url: collection.url.clone(),
            account: crate::app::lib::inline_renderer::account_ref(&owner),
            account_id: collection.account_id,
        });
    }

    let record = Flag {
        uri: report.uri.clone(),
        actor_override: Some(crate::app::lib::inline_renderer::account_ref(
            &representative,
        )),
        account: crate::app::lib::inline_renderer::account_ref(source),
        target_account: crate::app::lib::inline_renderer::account_ref(target),
        comment: Some(report.comment.clone()),
        statuses,
        collections,
    };

    Ok(crate::vendor::active_support_json::encode(
        &ap_serializer::render(&ap_serializer::flag(context, &record)),
    ))
}
