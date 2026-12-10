//! `ProcessModerationListsService`: turns the subscriptions' advisories into applied policies
//! and suggestions, and handles what the lists no longer advise.

use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::error::{AppError, AppResult};
use crate::models::admin_action_log::{ActionLog, LogTarget, NewActionLog};
use crate::models::domain_block::{self, DomainBlock, Severity};
use crate::models::moderation_subscription::{
    domain_block_severity_to_action, ModerationSubscription,
};
use crate::models::moderation_subscription_advisory::{
    self as advisory, Advisory, ACTIONS, TARGET_TYPES,
};
use crate::models::moderation_suggestion::{self as suggestion, NewSuggestion, Suggestion};

/// `Retraction`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Retraction {
    target_type: &'static str,
    action: &'static str,
    moderation_subscription_id: i64,
    retract_automatically: bool,
}

pub async fn call(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    limited_federation_mode: bool,
) -> AppResult<()> {
    let applicable_actions: &[&str] = if limited_federation_mode {
        &["accept"]
    } else {
        &["reject", "limit"]
    };
    // `@retractions`, keyed by domain in insertion order.
    let mut retractions: Vec<(String, Retraction)> = Vec::new();

    for subscription in ModerationSubscription::by_priority(pool, true).await? {
        let mut advisories = Vec::new();
        for advisory in
            Advisory::for_subscription(pool, subscription.id, applicable_actions).await?
        {
            if !advisory.superseded(pool, subscription.priority).await? {
                advisories.push(advisory);
            }
        }

        // 1. apply automatic suggestions, if possible/needed
        if subscription.apply_automatically {
            let domains_with_follows = if subscription.preserve_relationships {
                let rejected: Vec<String> = advisories
                    .iter()
                    .filter(|advisory| {
                        advisory.target_type_name() == Some("domain")
                            && advisory.action_name() == Some("reject")
                    })
                    .map(|advisory| advisory.target_key.clone())
                    .collect();
                crate::models::instance::Instance::with_domain_follows(pool, &rejected)
                    .await?
                    .into_iter()
                    .map(|instance| instance.domain)
                    .collect()
            } else {
                Vec::new()
            };

            let mut remaining = Vec::new();
            for advisory in advisories {
                let kept = (subscription.preserve_relationships
                    && advisory.target_type_name() == Some("domain")
                    && domains_with_follows.contains(&advisory.target_key))
                    || advisory.conflicted(pool, subscription.priority).await?
                    || !apply_automatic_advisory(pool, redis, &subscription, &advisory).await?;
                if kept {
                    remaining.push(advisory);
                }
            }
            advisories = remaining;
        }

        // 2. upsert remaining suggestions
        let rows: Vec<NewSuggestion> = advisories
            .iter()
            .filter_map(|advisory| {
                Some(NewSuggestion {
                    target_type: advisory.target_type_name()?,
                    target_key: advisory.target_key.clone(),
                    action: advisory.action_name()?,
                    moderation_subscription_id: Some(subscription.id),
                })
            })
            .collect();
        suggestion::upsert_all(pool, &rows).await?;

        // 3. orphan suggestions
        for target_type in TARGET_TYPES {
            for action in ACTIONS {
                let keep: Vec<String> = advisories
                    .iter()
                    .filter(|advisory| {
                        advisory.target_type_name() == Some(target_type)
                            && advisory.action_name() == Some(action)
                    })
                    .map(|advisory| advisory.target_key.clone())
                    .collect();
                suggestion::orphan_others(pool, subscription.id, target_type, action, &keep)
                    .await?;
            }
        }

        // 4. retractions
        collect_retractions(pool, &subscription, &mut retractions).await?;
    }

    suggestion::delete_orphans(pool).await?;
    handle_retractions(pool, &retractions).await
}

fn insert_retraction(
    retractions: &mut Vec<(String, Retraction)>,
    domain: String,
    retraction: Retraction,
) {
    match retractions.iter_mut().find(|(key, _)| *key == domain) {
        Some((_, existing)) => *existing = retraction,
        None => retractions.push((domain, retraction)),
    }
}

/// `collect_retractions!(subscription)`.
async fn collect_retractions(
    pool: &PgPool,
    subscription: &ModerationSubscription,
    retractions: &mut Vec<(String, Retraction)>,
) -> AppResult<()> {
    let accepted = advisory::domain_keys(pool, subscription.id, &["accept"]).await?;
    let allows: Vec<String> = sqlx::query_scalar(
        "SELECT domain FROM domain_allows WHERE moderation_subscription_id = $1 \
         AND NOT (domain = ANY($2)) ORDER BY id",
    )
    .bind(subscription.id)
    .bind(&accepted)
    .fetch_all(pool)
    .await?;
    for domain in allows {
        insert_retraction(
            retractions,
            domain,
            Retraction {
                action: "accept",
                target_type: "domain",
                retract_automatically: subscription.retract_automatically,
                moderation_subscription_id: subscription.id,
            },
        );
    }

    let blocked = advisory::domain_keys(pool, subscription.id, &["limit", "reject"]).await?;
    let blocks: Vec<(String, i32)> = sqlx::query_as(
        "SELECT domain, severity FROM domain_blocks WHERE moderation_subscription_id = $1 \
         AND NOT (domain = ANY($2)) ORDER BY id",
    )
    .bind(subscription.id)
    .bind(&blocked)
    .fetch_all(pool)
    .await?;
    for (domain, severity) in blocks {
        let severity = Severity::from_i32(severity).unwrap_or(Severity::Silence);
        if severity == Severity::Noop {
            continue;
        }
        // `DOMAIN_BLOCK_SEVERITY_TO_ACTION[severity]`
        let Some(action) = domain_block_severity_to_action(severity.name()) else {
            continue;
        };
        insert_retraction(
            retractions,
            domain,
            Retraction {
                action,
                target_type: "domain",
                retract_automatically: subscription.retract_automatically,
                moderation_subscription_id: subscription.id,
            },
        );
    }
    Ok(())
}

/// `DomainBlock.find_by(domain:)`: its id and subscription.
async fn domain_block_by_domain(
    pool: &PgPool,
    domain: &str,
) -> AppResult<Option<(i64, Option<i64>)>> {
    Ok(sqlx::query_as(
        "SELECT id, moderation_subscription_id FROM domain_blocks WHERE domain = $1 LIMIT 1",
    )
    .bind(domain)
    .fetch_optional(pool)
    .await?)
}

fn domain_block_target(id: i64, domain: &str) -> LogTarget {
    LogTarget {
        target_type: Some("DomainBlock".to_owned()),
        target_id: Some(id),
        human_identifier: Some(domain.to_owned()),
        route_param: None,
        permalink: None,
    }
}

/// `handle_retractions!`.
async fn handle_retractions(pool: &PgPool, retractions: &[(String, Retraction)]) -> AppResult<()> {
    let representative = crate::models::account::representative(pool).await?;
    for (domain, attributes) in retractions {
        let found =
            Suggestion::find_by_target(pool, attributes.target_type, domain, attributes.action)
                .await?;
        if let Some(found) = found {
            if let Some((id, _)) = domain_block_by_domain(pool, domain).await? {
                sqlx::query(
                    "UPDATE domain_blocks SET moderation_subscription_id = $2, \
                     updated_at = (now() AT TIME ZONE 'UTC') \
                     WHERE id = $1 AND moderation_subscription_id IS DISTINCT FROM $2",
                )
                .bind(id)
                .bind(found.moderation_subscription_id)
                .execute(pool)
                .await?;
            }
            found.destroy(pool).await?;
        } else if attributes.retract_automatically {
            // Upstream reads the domain block of an allow retraction too, and raises
            // `NoMethodError` when there is none.
            let (id, subscription_id) =
                domain_block_by_domain(pool, domain).await?.ok_or_else(|| {
                    AppError::Internal(
                        "NoMethodError: undefined method 'moderation_subscription_id' for nil"
                            .to_owned(),
                    )
                })?;
            ActionLog::create_attributed(
                pool,
                NewActionLog {
                    account_id: representative.id,
                    action: "destroy".to_owned(),
                    target: domain_block_target(id, domain),
                },
                subscription_id,
            )
            .await?;
            crate::app::services::unblock_domain_service::call(pool, id).await?;
        } else {
            suggestion::upsert_all(
                pool,
                &[NewSuggestion {
                    target_type: attributes.target_type,
                    target_key: domain.clone(),
                    action: "retract",
                    moderation_subscription_id: Some(attributes.moderation_subscription_id),
                }],
            )
            .await?;
        }
    }
    Ok(())
}

/// `apply_automatic_advisory!(advisory)`: whether the advisory was applied.
async fn apply_automatic_advisory(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    subscription: &ModerationSubscription,
    advisory: &Advisory,
) -> AppResult<bool> {
    let representative = crate::models::account::representative(pool).await?;

    match (advisory.target_type_name(), advisory.action_name()) {
        (Some("domain"), Some("accept")) => {
            let allow = crate::models::domain_allow::create_attributed(
                pool,
                redis,
                &advisory.target_key,
                Some(advisory.moderation_subscription_id),
            )
            .await?
            .map_err(|error| {
                AppError::Internal(format!("ActiveRecord::RecordInvalid: {error:?}"))
            })?;
            ActionLog::create_attributed(
                pool,
                NewActionLog {
                    account_id: representative.id,
                    action: "create".to_owned(),
                    target: LogTarget {
                        target_type: Some("DomainAllow".to_owned()),
                        target_id: Some(allow.id),
                        human_identifier: Some(allow.domain.clone()),
                        route_param: None,
                        permalink: None,
                    },
                },
                Some(advisory.moderation_subscription_id),
            )
            .await?;
            Ok(true)
        }
        (Some("domain"), Some(action @ ("reject" | "limit"))) => {
            let severity = if action == "reject" {
                Severity::Suspend
            } else {
                Severity::Silence
            };
            let candidate = DomainBlock::new(advisory.target_key.clone(), severity);
            let existing = domain_block::rule_for_db(pool, Some(&advisory.target_key)).await?;

            let mut update = None;
            if let Some(existing) = existing {
                let normalized =
                    crate::vendor::addressable_host::normalize_domain(Some(&candidate.domain))
                        .ok()
                        .flatten();
                let same_domain = normalized.as_deref() == Some(existing.domain.as_str());

                // Skip if it would downgrade a wider existing block
                if !(same_domain || candidate.stricter_than(&existing)) {
                    return Ok(false);
                }

                if same_domain {
                    let (id, existing_subscription) =
                        domain_block_by_domain(pool, &existing.domain)
                            .await?
                            .ok_or(AppError::NotFound)?;
                    // Allow updating existing domain blocks if they are already managed by the
                    // current subscription, or if the subscription is configured to be able to
                    // override existing ones
                    if !(existing_subscription == Some(advisory.moderation_subscription_id)
                        || (existing_subscription.is_none() && subscription.override_unattributed))
                    {
                        return Ok(false);
                    }
                    // Only allow downgrades if retracting automatically
                    if !(candidate.stricter_than(&existing) || subscription.retract_automatically) {
                        return Ok(false);
                    }
                    update = Some((id, existing));
                }
            }

            let (id, domain, action) = match update {
                Some((id, existing)) => {
                    // Allow transparently upgrading a domain block
                    sqlx::query(
                        "UPDATE domain_blocks SET moderation_subscription_id = $2, severity = $3, \
                         updated_at = (now() AT TIME ZONE 'UTC') \
                         WHERE id = $1 AND (moderation_subscription_id IS DISTINCT FROM $2 \
                                            OR severity IS DISTINCT FROM $3)",
                    )
                    .bind(id)
                    .bind(advisory.moderation_subscription_id)
                    .bind(severity.as_i32())
                    .execute(pool)
                    .await?;
                    (id, existing.domain, "update")
                }
                None => {
                    let id = create_domain_block(
                        pool,
                        redis,
                        &advisory.target_key,
                        severity,
                        advisory.moderation_subscription_id,
                    )
                    .await?;
                    (id, advisory.target_key.clone(), "create")
                }
            };

            ActionLog::create_attributed(
                pool,
                NewActionLog {
                    account_id: representative.id,
                    action: action.to_owned(),
                    target: domain_block_target(id, &domain),
                },
                Some(advisory.moderation_subscription_id),
            )
            .await?;
            crate::app::workers::perform_async(
                redis,
                crate::app::workers::domain_block(),
                vec![serde_json::json!(id)],
            )
            .await
            .map_err(AppError::from)?;
            Ok(true)
        }
        _ => Ok(false),
    }
}

/// `DomainBlock.new(domain:, moderation_subscription_id:, obfuscate: false, severity:).save!`.
async fn create_domain_block(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    domain: &str,
    severity: Severity,
    moderation_subscription_id: i64,
) -> AppResult<i64> {
    let normalized = crate::vendor::addressable_host::normalize_domain(Some(domain))
        .ok()
        .flatten()
        .filter(|domain| !crate::vendor::ruby_string::is_blank(domain))
        .filter(|domain| crate::validators::domain_validator::is_compliant(domain))
        .ok_or_else(|| {
            AppError::Internal(format!(
                "ActiveRecord::RecordInvalid: Domain is invalid ({domain})"
            ))
        })?;
    let id: Option<i64> = sqlx::query_scalar(
        "INSERT INTO domain_blocks \
         (domain, severity, reject_media, reject_reports, obfuscate, moderation_subscription_id, \
          created_at, updated_at) \
         VALUES ($1, $2, FALSE, FALSE, FALSE, $3, (now() AT TIME ZONE 'UTC'), \
                 (now() AT TIME ZONE 'UTC')) \
         ON CONFLICT (domain) DO NOTHING RETURNING id",
    )
    .bind(&normalized)
    .bind(severity.as_i32())
    .bind(moderation_subscription_id)
    .fetch_optional(pool)
    .await?;
    let id = id.ok_or_else(|| {
        AppError::Internal("ActiveRecord::RecordInvalid: Domain has already been taken".to_owned())
    })?;
    crate::models::concerns::domain_materializable::after_create_commit(
        pool,
        redis,
        Some(&normalized),
    )
    .await?;
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn retraction(action: &'static str) -> Retraction {
        Retraction {
            target_type: "domain",
            action,
            moderation_subscription_id: 1,
            retract_automatically: true,
        }
    }

    #[test]
    fn a_later_retraction_for_a_domain_replaces_the_earlier_one_in_place() {
        let mut retractions = Vec::new();
        insert_retraction(
            &mut retractions,
            "a.example".to_owned(),
            retraction("accept"),
        );
        insert_retraction(
            &mut retractions,
            "b.example".to_owned(),
            retraction("limit"),
        );
        insert_retraction(
            &mut retractions,
            "a.example".to_owned(),
            retraction("reject"),
        );
        assert_eq!(
            retractions
                .iter()
                .map(|(domain, retraction)| (domain.as_str(), retraction.action))
                .collect::<Vec<_>>(),
            [("a.example", "reject"), ("b.example", "limit")]
        );
    }
}
