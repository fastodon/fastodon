use crate::vendor::ruby_string::is_blank;
use serde_json::Value;

use crate::app::services::activitypub_context::Context;
use crate::app::services::activitypub_fetch_remote_status_service as fetch_remote_status_service;
use crate::app::services::activitypub_process_activity_service::ActorVerifier;
use crate::app::services::{block_service, follow_service, mute_service, resolve_account_service};
use crate::error::AppResult;
use crate::models::account::AccountRow;
use crate::models::bulk_import::ImportType;
use crate::models::concerns::attachmentable::Storage;
use crate::models::list::{List, RepliesPolicy};

pub const STOPLIGHT_COOL_OFF_TIME: i64 = 5 * 60;

pub const STOPLIGHT_THRESHOLD: f64 = 1.0;

pub fn light(domain: Option<&str>) -> crate::vendor::stoplight::Light {
    match domain.filter(|domain| !is_blank(domain)) {
        Some(domain) => crate::vendor::stoplight::Light::new(
            format!("source:{domain}"),
            STOPLIGHT_COOL_OFF_TIME,
            STOPLIGHT_THRESHOLD,
        ),
        None => crate::vendor::stoplight::Light::new("domain-blank", 60, 3.0),
    }
}

pub fn domain_of(
    tag_manager: &crate::app::lib::tag_manager::TagManager,
    acct: &str,
) -> AppResult<Option<String>> {
    let domain = acct.split('@').nth(1);
    if tag_manager.local_domain(domain) {
        return Ok(None);
    }
    Ok(crate::vendor::addressable_host::normalize_domain(domain)?)
}

pub struct ImportRow<'a> {
    pub account: &'a AccountRow,
    pub import_type: ImportType,
    pub data: &'a Value,
}

pub async fn call<V: ActorVerifier + Sync>(
    verifier: &V,
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    row: &ImportRow<'_>,
    renderer: &crate::app::lib::inline_renderer::Renderer,
    payload_context: &crate::app::serializers::ap_hydrate::PayloadContext<'_>,
) -> AppResult<bool> {
    let ImportRow {
        account,
        import_type,
        data,
    } = *row;
    let mut target_account: Option<AccountRow> = None;
    let mut target_status_id: Option<i64> = None;

    match import_type {
        ImportType::Following | ImportType::Blocking | ImportType::Muting | ImportType::Lists => {
            let Some(acct) = data.get("acct").and_then(Value::as_str) else {
                return Ok(false);
            };
            let domain = domain_of(context.tag_manager, acct)?;
            let light = light(domain.as_deref());
            let mut redis = context.redis.clone();
            let snapshot = light
                .state_store()
                .state_snapshot(&mut redis, context.now)
                .await?;
            if snapshot.color() == crate::vendor::stoplight::Color::Red {
                return Ok(false);
            }

            target_account = resolve_account_service::call(
                context,
                storage,
                acct,
                &resolve_account_service::Options {
                    check_delivery_availability: true,
                    ..resolve_account_service::Options::default()
                },
            )
            .await?
            .unwrap_or(None);

            if target_account.is_none() {
                return Ok(false);
            }
        }
        ImportType::Bookmarks => {
            let Some(uri) = data.get("uri").and_then(Value::as_str) else {
                return Ok(false);
            };

            target_status_id = crate::app::lib::activitypub_tag_manager::uri_to_resource(
                context.pool,
                Some(uri),
                crate::app::lib::activitypub_tag_manager::ResourceKind::Status,
                context.tag_manager,
                context.ostatus,
            )
            .await?
            .map(|resolved| resolved.id);

            if target_status_id.is_none()
                && crate::app::lib::activitypub_tag_manager::local_uri(
                    Some(uri),
                    context.tag_manager,
                )
            {
                return Ok(false);
            }

            if target_status_id.is_none() {
                let domain = crate::vendor::addressable_uri::Uri::parse_str(uri)
                    .ok()
                    .and_then(|parsed| parsed.normalized_host());
                let light = light(domain.as_deref());
                let mut redis = context.redis.clone();
                let snapshot = light
                    .state_store()
                    .state_snapshot(&mut redis, context.now)
                    .await?;
                if snapshot.color() == crate::vendor::stoplight::Color::Red {
                    return Ok(false);
                }

                let outcome = fetch_remote_status_service::call(
                    verifier,
                    context,
                    storage,
                    uri,
                    &fetch_remote_status_service::Options::default(),
                )
                .await?;
                target_status_id = outcome.status_id();
            }

            if target_status_id.is_none() {
                return Ok(false);
            }
        }
        _ => {}
    }

    let mut redis = context.redis.clone();

    match import_type {
        ImportType::Following => {
            let target = target_account.as_ref().ok_or_else(|| {
                crate::error::AppError::Internal("resolved import account is missing".to_owned())
            })?;
            follow_service::call(
                context.pool,
                &mut redis,
                context.config,
                account,
                target_account.as_ref(),
                &follow_service::Options {
                    root_url: Some(context.routes.base()),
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
                        &renderer.ctx,
                        account,
                        target,
                        request.id,
                        request.uri.clone(),
                        crate::app::serializers::ap_serializer::follow,
                    )
                },
            )
            .await?;
        }
        ImportType::Blocking => {
            let Some(target) = target_account.as_ref() else {
                return Ok(false);
            };
            block_service::call(
                context.pool,
                &mut redis,
                account,
                target,
                renderer,
                payload_context,
                Some(&context.routes.base()),
            )
            .await?;
        }
        ImportType::Muting => {
            let Some(target) = target_account.as_ref() else {
                return Ok(false);
            };
            mute_service::call(
                context.pool,
                &mut redis,
                account,
                target.id,
                data.get("hide_notifications").and_then(Value::as_bool),
                0,
            )
            .await?;
        }
        ImportType::Bookmarks => {
            let Some(status_id) = target_status_id else {
                return Ok(false);
            };
            if !crate::policies::status_policy::StatusPolicyFacts::load(
                context.pool,
                status_id,
                Some(account.id),
            )
            .await?
            .show()
            {
                return Ok(false);
            }
            if crate::models::bookmark::Bookmark::find_by_pair(context.pool, account.id, status_id)
                .await?
                .is_none()
            {
                crate::models::bookmark::Bookmark::create(
                    context.pool,
                    &mut redis,
                    account.id,
                    status_id,
                )
                .await?;
            }
        }
        ImportType::Lists => {
            let Some(target) = target_account.as_ref() else {
                return Ok(false);
            };
            let title = data
                .get("list_name")
                .and_then(Value::as_str)
                .unwrap_or_default();

            let existing: Option<i64> = sqlx::query_scalar(
                "SELECT id FROM lists WHERE account_id = $1 AND title = $2 ORDER BY id ASC LIMIT 1",
            )
            .bind(account.id)
            .bind(title)
            .fetch_optional(context.pool)
            .await?;

            let list = match existing {
                Some(id) => List::find(context.pool, id).await?.ok_or_else(|| {
                    crate::app::lib::validation_error_formatter::validation(&[
                        crate::app::lib::validation_error_formatter::Entry::new(
                            "list_account",
                            "list",
                            "required",
                        ),
                    ])
                })?,
                None => {
                    List::create(
                        context.pool,
                        account.id,
                        title,
                        RepliesPolicy::DEFAULT,
                        false,
                    )
                    .await?
                }
            };

            if account.id != target.id {
                follow_service::call(
                    context.pool,
                    &mut redis,
                    context.config,
                    account,
                    Some(target),
                    &follow_service::Options {
                        root_url: Some(context.routes.base()),
                        ..follow_service::Options::default()
                    },
                    &|request| {
                        crate::app::serializers::ap_hydrate::relation_payload(
                            &renderer.ctx,
                            account,
                            target,
                            request.id,
                            request.uri.clone(),
                            crate::app::serializers::ap_serializer::follow,
                        )
                    },
                )
                .await?;
            }

            let mut transaction = context.pool.begin().await?;
            crate::models::list_account::ListAccount::create_in(
                &mut transaction,
                list.id,
                target.id,
            )
            .await?;
            transaction.commit().await?;
        }
        ImportType::CustomFilters => {
            let filter = crate::models::custom_filter::FilterRecord::create(
                context.pool,
                &mut redis,
                account.id,
                data,
            )
            .await?;

            let uris: Vec<String> = data
                .get("statuses")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|item| item.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default();

            if !uris.is_empty() {
                let status_ids: Vec<i64> =
                    sqlx::query_scalar("SELECT id FROM statuses WHERE uri = ANY($1)")
                        .bind(&uris)
                        .fetch_all(context.pool)
                        .await?;
                for status_id in status_ids {
                    crate::models::custom_filter_status::CustomFilterStatus::create(
                        context.pool,
                        &mut redis,
                        filter.filter.id,
                        status_id,
                    )
                    .await?;
                }
            }
        }
        ImportType::DomainBlocking => {}
    }

    Ok(true)
}
