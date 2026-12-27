use crate::vendor::ruby_string::is_blank;
use sqlx::PgPool;

use crate::app::lib::validation_error_formatter::ToEntry;
use crate::app::services::activitypub_context::Context;
use crate::app::services::activitypub_process_activity_service::ActorVerifier;
use crate::app::services::{update_collection_service, update_status_service};
use crate::error::{AppError, AppResult};
use crate::models::account;
use crate::models::account_warning::Action;
use crate::models::collection::Collection;
use crate::models::concerns::attachmentable::Storage;
use crate::models::report::Report;
use crate::models::status::StatusRow;

pub const TYPES: [&str; 2] = ["delete", "mark_as_sensitive"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    TypeBlank,
    TypeNotIncluded,
    CurrentAccountBlank,
    ReportBlank,
}

pub const MODEL_NAME: &str = "admin/moderation_action";

impl crate::app::lib::validation_error_formatter::ToEntry for Error {
    fn entry(self) -> crate::app::lib::validation_error_formatter::Entry {
        match self {
            Self::TypeBlank => {
                crate::app::lib::validation_error_formatter::Entry::new(MODEL_NAME, "type", "blank")
            }
            Self::TypeNotIncluded => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME,
                "type",
                "inclusion",
            ),
            Self::CurrentAccountBlank => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME,
                "current_account",
                "blank",
            ),
            Self::ReportBlank => crate::app::lib::validation_error_formatter::Entry::new(
                MODEL_NAME, "report", "blank",
            ),
        }
    }
}

pub fn validate(
    action_type: Option<&str>,
    current_account_id: Option<i64>,
    report_id: Option<i64>,
) -> Vec<Error> {
    let mut errors = Vec::new();
    if action_type.is_none_or(is_blank) {
        errors.push(Error::TypeBlank);
    }
    if current_account_id.is_none() {
        errors.push(Error::CurrentAccountBlank);
    }
    if !action_type.is_some_and(|value| TYPES.contains(&value)) {
        errors.push(Error::TypeNotIncluded);
    }
    if report_id.is_none() {
        errors.push(Error::ReportBlank);
    }
    errors
}

pub fn warning_action(action_type: &str) -> Action {
    match action_type {
        "delete" => Action::DeleteStatuses,
        _ => Action::MarkStatusesAsSensitive,
    }
}

pub async fn statuses(pool: &PgPool, report: &Report) -> AppResult<Vec<StatusRow>> {
    StatusRow::find_by_ids(pool, &report.status_ids).await
}

pub async fn collections(pool: &PgPool, report_id: i64) -> AppResult<Vec<Collection>> {
    let ids: Vec<i64> = sqlx::query_scalar(
        "SELECT collection_id FROM collection_reports WHERE report_id = $1 ORDER BY collection_id",
    )
    .bind(report_id)
    .fetch_all(pool)
    .await?;
    let mut rows = Vec::with_capacity(ids.len());
    for id in ids {
        rows.push(Collection::find(pool, id).await?);
    }
    Ok(rows)
}

pub struct Attributes {
    pub action_type: String,
    pub text: Option<String>,
    pub report_id: Option<i64>,
    pub send_email_notification: bool,
    pub warning_preset_id: Option<i64>,
    /// Whether the strike lists the report's statuses.
    pub include_statuses: bool,
    pub include_rule_violations: bool,
}

pub async fn save<V: ActorVerifier + Sync>(
    verifier: &V,
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    actor: &crate::policies::Actor<'_>,
    attributes: &Attributes,
    current_account_id: i64,
    locale: &str,
) -> AppResult<()> {
    let errors = validate(
        Some(&attributes.action_type),
        Some(current_account_id),
        attributes.report_id,
    );
    if !errors.is_empty() {
        return Err(crate::app::lib::validation_error_formatter::validation(
            &errors.iter().map(|error| error.entry()).collect::<Vec<_>>(),
        ));
    }

    let report_id = attributes.report_id.expect("validated report id");
    let report = Report::find(context.pool, report_id).await?;
    let target_account = account::find(context.pool, report.target_account_id).await?;
    let target_local = target_account.is_local();
    let target_role =
        crate::models::admin_base_action::target_role(context.pool, target_account.id).await?;
    if !crate::policies::account::warn(
        actor,
        &crate::policies::Record {
            role: target_role.as_ref(),
            account_id: Some(target_account.id),
            ..Default::default()
        },
    ) {
        return Err(AppError::Forbidden(
            crate::app::controllers::admin::base_controller::FORBIDDEN.to_owned(),
        ));
    }

    // `text_for_warning`, looked up before any change: upstream raises `RecordNotFound` for a
    // missing preset inside the transaction that deletes the statuses.
    let preset_text = crate::models::admin_account_action::warning_preset_text(
        context.pool,
        attributes.warning_preset_id,
    )
    .await?;
    let warning_text = crate::models::admin_account_action::text_for_warning(
        preset_text.as_deref(),
        attributes.text.as_deref(),
    );
    let moderation = Moderation {
        actor,
        report: &report,
        current_account_id,
        attributes,
        warning_text: &warning_text,
        target_local,
        locale,
    };
    match attributes.action_type.as_str() {
        "delete" => handle_delete(context, &moderation).await,
        _ => handle_mark_as_sensitive(verifier, context, storage, &moderation).await,
    }
}

#[derive(Clone, Copy)]
struct Moderation<'a> {
    actor: &'a crate::policies::Actor<'a>,
    report: &'a Report,
    current_account_id: i64,
    attributes: &'a Attributes,
    warning_text: &'a str,
    target_local: bool,
    locale: &'a str,
}

async fn handle_delete(context: &mut Context<'_>, moderation: &Moderation<'_>) -> AppResult<()> {
    let Moderation {
        actor,
        report,
        current_account_id,
        attributes,
        target_local,
        locale,
        ..
    } = *moderation;
    if !crate::policies::admin_status::destroy(actor)
        || !crate::policies::admin_collection::destroy(actor)
    {
        return Err(AppError::Forbidden(
            crate::app::controllers::admin::base_controller::FORBIDDEN.to_owned(),
        ));
    }

    let rows = statuses(context.pool, report).await?;
    let records = collections(context.pool, report.id).await?;

    for mut status in rows.iter().cloned() {
        status
            .discard_with_reblogs(context.pool, context.redis)
            .await?;
        log_status(context, current_account_id, "destroy", &status).await?;
    }

    for collection in &records {
        collection.destroy(context.pool).await?;
        log_collection(context, current_account_id, "destroy", collection).await?;
    }

    let warning = resolve_and_strike(
        context,
        report,
        current_account_id,
        attributes,
        moderation.warning_text,
        Action::DeleteStatuses,
    )
    .await?;

    if !target_local {
        for status in &rows {
            if let Some(uri) = status.uri.as_deref() {
                crate::models::tombstone::Tombstone::find_or_create(
                    context.pool,
                    report.target_account_id,
                    uri,
                    Some(true),
                )
                .await?;
            }
        }
        for collection in &records {
            if let Some(uri) = collection.uri.as_deref() {
                crate::models::tombstone::Tombstone::find_or_create(
                    context.pool,
                    report.target_account_id,
                    uri,
                    Some(true),
                )
                .await?;
            }
        }
    }

    notify(context, attributes, report, target_local, warning, locale).await?;

    for id in &report.status_ids {
        crate::app::workers::perform_async(
            context.redis,
            crate::app::workers::removal(),
            vec![
                serde_json::Value::from(*id),
                serde_json::json!({ "preserve": target_local, "immediate": !target_local }),
            ],
        )
        .await?;
    }

    Ok(())
}

async fn handle_mark_as_sensitive<V: ActorVerifier + Sync>(
    verifier: &V,
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    moderation: &Moderation<'_>,
) -> AppResult<()> {
    let Moderation {
        actor,
        report,
        current_account_id,
        attributes,
        target_local,
        locale,
        ..
    } = *moderation;
    if !crate::policies::admin_collection::update(actor) {
        return Err(AppError::Forbidden(
            crate::app::controllers::admin::base_controller::FORBIDDEN.to_owned(),
        ));
    }

    let representative = account::representative(context.pool).await?;
    let rows = statuses(context.pool, report).await?;

    for status in &rows {
        if status.deleted_at.is_some() {
            continue;
        }
        let has_media: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM media_attachments WHERE status_id = $1)",
        )
        .bind(status.id)
        .fetch_one(context.pool)
        .await?;
        let has_card: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM preview_cards_statuses WHERE status_id = $1)",
        )
        .bind(status.id)
        .fetch_one(context.pool)
        .await?;
        if !has_media && !has_card {
            continue;
        }
        if !crate::policies::admin_status::update(actor) {
            return Err(AppError::Forbidden(
                crate::app::controllers::admin::base_controller::FORBIDDEN.to_owned(),
            ));
        }

        if target_local {
            update_status_service::call(
                verifier,
                context,
                storage,
                status,
                representative.id,
                &update_status_service::Options {
                    sensitive: Some(true),
                    ..update_status_service::Options::default()
                },
                None,
            )
            .await?;
        } else {
            sqlx::query("UPDATE statuses SET sensitive = TRUE, updated_at = NOW() WHERE id = $1")
                .bind(status.id)
                .execute(context.pool)
                .await?;
            // `update_index('statuses', :proper)`: `sensitive` is searchable.
            crate::models::concerns::status::search_concern::queue_indexes(
                context.redis,
                status.proper_id(),
            )
            .await?;
        }

        log_status(context, current_account_id, "update", status).await?;
    }

    let records = collections(context.pool, report.id).await?;
    for collection in &records {
        let mut record = collection.clone();
        update_collection_service::call(
            context.pool,
            context.redis,
            &mut record,
            &update_collection_service::Params {
                sensitive: Some(true),
                ..Default::default()
            },
            &[],
            context.ap_ctx,
        )
        .await?;
        log_collection(context, current_account_id, "update", collection).await?;
    }

    let warning = resolve_and_strike(
        context,
        report,
        current_account_id,
        attributes,
        moderation.warning_text,
        Action::MarkStatusesAsSensitive,
    )
    .await?;

    notify(context, attributes, report, target_local, warning, locale).await
}

async fn resolve_and_strike(
    context: &mut Context<'_>,
    report: &Report,
    current_account_id: i64,
    attributes: &Attributes,
    warning_text: &str,
    action: Action,
) -> AppResult<crate::models::account_warning::AccountWarning> {
    report
        .resolve(context.pool, context.redis, current_account_id)
        .await?;
    crate::app::controllers::concerns::accountable_concern::log_action(
        context.pool,
        current_account_id,
        "resolve",
        crate::models::admin_action_log::LogTarget::from(report),
    )
    .await?;

    let status_ids: Vec<String> = if attributes.include_statuses {
        report.status_ids.iter().map(i64::to_string).collect()
    } else {
        Vec::new()
    };
    crate::models::admin_base_action::process_strike(
        context.pool,
        Some(current_account_id),
        report.target_account_id,
        Some(report.id),
        action,
        Some(warning_text),
        &status_ids,
        attributes.include_rule_violations,
    )
    .await
}

async fn notify(
    context: &mut Context<'_>,
    attributes: &Attributes,
    report: &Report,
    target_local: bool,
    warning: crate::models::account_warning::AccountWarning,
    locale: &str,
) -> AppResult<()> {
    let target_user_id: Option<i64> =
        crate::models::user::id_for_account(context.pool, report.target_account_id).await?;

    crate::models::admin_base_action::process_notification(
        context.redis,
        attributes.send_email_notification,
        target_local,
        report.target_account_id,
        target_user_id,
        warning.id,
        locale,
    )
    .await
}

/// `log_action` on a status or collection: `ActionLog#set_human_identifier` and
/// `#set_permalink` record its author's `acct` and its ActivityPub URI.
async fn log_authored(
    context: &Context<'_>,
    current_account_id: i64,
    action: &str,
    (target_type, target_id, account_id): (&str, i64, i64),
    target: impl FnOnce(&account::AccountRow) -> crate::app::lib::activitypub_tag_manager::Target,
) -> AppResult<()> {
    let author = account::find(context.pool, account_id).await?;
    let permalink = context.uris.uri_for(&target(&author));
    crate::app::controllers::concerns::accountable_concern::log_action(
        context.pool,
        current_account_id,
        action,
        crate::models::admin_action_log::LogTarget {
            permalink,
            ..crate::models::admin_action_log::LogTarget::new(target_type, target_id, author.acct())
        },
    )
    .await
    .map(|_| ())
}

async fn log_status(
    context: &Context<'_>,
    current_account_id: i64,
    action: &str,
    status: &StatusRow,
) -> AppResult<()> {
    log_authored(
        context,
        current_account_id,
        action,
        ("Status", status.id, status.account_id),
        |author| {
            crate::app::lib::activitypub_tag_manager::Target::Status(
                crate::app::lib::inline_renderer::status_ref(status, author, None),
            )
        },
    )
    .await
}

async fn log_collection(
    context: &Context<'_>,
    current_account_id: i64,
    action: &str,
    collection: &Collection,
) -> AppResult<()> {
    log_authored(
        context,
        current_account_id,
        action,
        ("Collection", collection.id, collection.account_id),
        |_| crate::app::lib::activitypub_tag_manager::Target::FeaturedCollection {
            id: collection.id,
            account_id: collection.account_id,
            local: collection.local,
            uri: collection.uri.clone(),
            url: collection.url.clone(),
        },
    )
    .await
}
