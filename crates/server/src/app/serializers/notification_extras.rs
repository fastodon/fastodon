use redis::aio::ConnectionManager;
use serde_json::Value;
use sqlx::PgPool;

use crate::app::lib::inline_renderer::Renderer;
use crate::app::serializers::ap_serializer::Doc;
use crate::app::serializers::notification_fallback::{NotificationFallback, Translations};
use crate::app::serializers::rest_serializer as rest;
use crate::error::{AppError, AppResult};
use crate::models::account;
use crate::models::notification::NotificationRow;

#[derive(Debug, Clone, Default)]
pub struct Extras {
    pub report: Option<Doc>,
    pub event: Option<Doc>,
    pub moderation_warning: Option<Doc>,
    pub annual_report: Option<Doc>,
    pub collection: Option<Doc>,
    pub collection_present: bool,
    pub fallback: Value,
}

#[derive(sqlx::FromRow)]
struct SeveranceRow {
    id: i64,
    kind: i32,
    target_name: Option<String>,
    purged: bool,
    followers_count: i32,
    following_count: i32,
    created_at: chrono::NaiveDateTime,
}

pub async fn load(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    row: &NotificationRow,
    kind: &str,
    supported_notification_types: Option<Vec<String>>,
    sample_accounts_count: usize,
) -> AppResult<Extras> {
    let mut extras = Extras::default();

    let mut event_target_name = String::new();
    let mut account_warning_id = None;
    let mut target_account_mention = String::new();

    match kind {
        "admin.report" => match crate::models::report::Report::find(pool, row.activity_id).await {
            Ok(report) => {
                let target = account::find(pool, report.target_account_id).await?;
                target_account_mention = mention_of(renderer, &target);
                extras.report = Some(
                    crate::app::serializers::rest_hydrate::report(pool, redis, renderer, &report)
                        .await?,
                );
            }
            Err(AppError::NotFound) => {}
            Err(error) => return Err(error),
        },
        "severed_relationships" => {
            let row_event: Option<SeveranceRow> = sqlx::query_as(
                "SELECT joined.id, event.type AS kind, event.target_name, event.purged, \
                 joined.followers_count, joined.following_count, joined.created_at \
                 FROM account_relationship_severance_events joined \
                 JOIN relationship_severance_events event \
                   ON event.id = joined.relationship_severance_event_id \
                 WHERE joined.id = $1",
            )
            .bind(row.activity_id)
            .fetch_optional(pool)
            .await?;
            if let Some(event) = row_event {
                event_target_name = event.target_name.clone().unwrap_or_default();
                extras.event = Some(rest::severance_event(&rest::SeveranceEvent {
                    id: event.id,
                    kind: crate::models::relationship_severance_event::EventType::from_i32(
                        event.kind,
                    )
                    .map(|kind| kind.name().to_owned()),
                    purged: event.purged,
                    target_name: event.target_name,
                    followers_count: i64::from(event.followers_count),
                    following_count: i64::from(event.following_count),
                    created_at: event.created_at.and_utc(),
                }));
            }
        }
        "moderation_warning" => {
            let warning =
                crate::models::account_warning::AccountWarning::find(pool, row.activity_id).await?;
            if let Some(warning) = warning {
                account_warning_id = Some(warning.id);
                extras.moderation_warning = Some(rest::account_warning(&rest::AccountWarning {
                    id: warning.id,
                    action: crate::models::account_warning::Action::from_i32(warning.action)
                        .map(|action| action.name().to_owned()),
                    text: Some(warning.text.clone()),
                    status_ids: warning.status_ids.clone(),
                    created_at: warning.created_at.and_utc(),
                    target_account: None,
                    appeal: None,
                }));
            }
        }
        _ => {}
    }

    if crate::app::serializers::rest_serializer::notification_collection_type(kind) {
        if let Some(collection_id) = row.target_collection_id(pool).await? {
            match crate::models::collection::Collection::find(pool, collection_id).await {
                Ok(_) => extras.collection_present = true,
                Err(AppError::NotFound) => {}
                Err(error) => return Err(error),
            }
        }
    }

    if !crate::app::serializers::notification_fallback::needs_fallback(
        kind,
        supported_notification_types.as_deref(),
        extras.event.is_some(),
        extras.report.is_some(),
        extras.collection_present,
    ) {
        return Ok(extras);
    }

    let from_account = account::find(pool, row.from_account_id).await?;
    let account_mention = mention_of(renderer, &from_account);
    let account_remote_domain = from_account.domain.clone();

    let fallback = NotificationFallback {
        kind: kind.to_owned(),
        supported_notification_types,
        event_present: extras.event.is_some(),
        report_present: extras.report.is_some(),
        collection_present: extras.collection_present,
        account_mention,
        account_remote_domain,
        target_account_mention,
        event_target_name,
        sample_accounts_count,
        account_warning_id,
    };

    let locale = crate::app::controllers::concerns::localized::current_locale_from_process();
    let translations = Translations::load_detached(&renderer.rails_root, &locale).await?;
    extras.fallback = fallback.as_json(
        &translations,
        &renderer.ctx.routes,
        &renderer.tag_manager.local_domain,
    )?;

    Ok(extras)
}

fn mention_of(renderer: &Renderer, row: &crate::models::account::AccountRow) -> String {
    let reference = crate::app::lib::inline_renderer::account_ref(row);
    let target = crate::app::lib::activitypub::tag_manager::Target::Account(reference.clone());
    let url = renderer
        .ctx
        .uris
        .url_for(&target)
        .or_else(|| renderer.ctx.uri_for(&target))
        .unwrap_or_default();
    crate::app::lib::text_formatter::link_to_mention(
        &crate::app::lib::text_formatter::Account {
            username: row.username.clone(),
            domain: row.domain.clone(),
            pretty_acct: row.decision(false).acct(),
            url,
        },
        row.domain.is_some(),
    )
}
