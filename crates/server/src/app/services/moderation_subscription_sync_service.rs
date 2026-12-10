//! `ModerationSubscriptionSyncService`: fetches a subscription's list and stores its advisories.

use chrono::Utc;
use serde_json::Value;
use sqlx::PgPool;

use crate::app::lib::request::{self, Environment, PreparedRequest, DEFAULT_BODY_LIMIT};
use crate::error::{AppError, AppResult};
use crate::models::admin_import::{self, ROWS_PROCESSING_LIMIT};
use crate::models::moderation_subscription::ModerationSubscription;
use crate::models::moderation_subscription_advisory::{
    self as advisory, NewAdvisory, TARGET_TYPES,
};
use crate::vendor::ruby_csv;

/// `call(subscription)`: whether the list was fetched and stored.
pub async fn call(
    pool: &PgPool,
    subscription: &ModerationSubscription,
    environment: &Environment,
) -> AppResult<bool> {
    let (accept, parse): (
        &str,
        fn(&ModerationSubscription, &[u8]) -> AppResult<Option<Vec<NewAdvisory>>>,
    ) = match subscription.type_name() {
        Some("csv_list") => ("text/csv", csv_advisories),
        Some("json") => ("application/json", json_advisories),
        _ => return Ok(false),
    };

    let body = match fetch(&subscription.url, accept, environment).await {
        Ok(Some(body)) => body,
        Ok(None) => return Ok(false),
        // `rescue *Mastodon::HTTP_CONNECTION_ERRORS`
        Err(error) if error.is_http_error() => {
            tracing::warn!(
                "Failed syncing moderation subscription {}: {}",
                subscription.url,
                error.message()
            );
            return Ok(false);
        }
        Err(error) => return Err(AppError::Internal(error.message())),
    };

    match parse(subscription, &body)? {
        Some(advisories) => {
            synchronize_advisories(pool, subscription, &advisories).await?;
            Ok(true)
        }
        None => Ok(false),
    }
}

/// `Request.new(:get, url).add_headers('Accept' => accept).perform`: the body, with
/// `body_with_limit`, of a 200 response.
async fn fetch(
    url: &str,
    accept: &str,
    environment: &Environment,
) -> Result<Option<Vec<u8>>, request::Error> {
    let url = url.to_owned();
    let accept = accept.to_owned();
    let environment = environment.clone();
    request::detached(move || {
        let date = Utc::now().to_rfc2822();
        let mut prepared = PreparedRequest::new("get", &url, &date, None, &environment)?;
        prepared.add_headers("Accept", &accept);
        let mut response = prepared.perform(None)?;
        if response.code != 200 {
            return Ok(None);
        }
        response.body_with_limit(DEFAULT_BODY_LIMIT).map(Some)
    })
    .await
}

/// The CSV list's advisories, read as `Admin::Import` reads a domain block list.
fn csv_advisories(
    subscription: &ModerationSubscription,
    body: &[u8],
) -> AppResult<Option<Vec<NewAdvisory>>> {
    let source = String::from_utf8_lossy(body);
    let table = admin_import::read(&source).map_err(|error| {
        AppError::Internal(format!("CSV::MalformedCSVError: {}", error.message))
    })?;
    let headers = table.headers.clone().unwrap_or_default();

    let mut advisories = Vec::new();
    for row in table.rows.iter().take(ROWS_PROCESSING_LIMIT + 1) {
        let pairs = ruby_csv::row_to_pairs(&headers, row);
        let field = |name: &str| {
            pairs
                .iter()
                .find(|(header, _)| header.as_deref() == Some(name))
                .and_then(|(_, value)| value.as_deref())
                .map(|value| crate::vendor::ruby_string::strip(&value.to_lowercase()).to_owned())
        };
        let Some(action) = action_from_severity(subscription, field("#severity").as_deref()) else {
            continue;
        };
        advisories.push(NewAdvisory {
            target_key: normalize_domain(field("#domain").as_deref())?,
            target_type: "domain",
            moderation_subscription_id: subscription.id,
            action,
        });
    }
    Ok(Some(advisories))
}

/// The JSON list's advisories: an array of `{ domain, severity }` objects.
fn json_advisories(
    subscription: &ModerationSubscription,
    body: &[u8],
) -> AppResult<Option<Vec<NewAdvisory>>> {
    let data: Value = match serde_json::from_slice(body) {
        Ok(data) => data,
        // `rescue JSON::ParserError`
        Err(error) => {
            tracing::warn!(
                "Failed syncing moderation subscription {}: {error}",
                subscription.url
            );
            return Ok(None);
        }
    };
    let Value::Array(blocks) = data else {
        return Ok(None);
    };

    let mut advisories = Vec::new();
    for block in &blocks {
        // Upstream indexes each entry with `[]`; an entry that is not an object ends in an
        // exception for all but contrived strings, so it fails the sync here.
        let Value::Object(block) = block else {
            return Err(AppError::Internal(format!(
                "moderation list entry is not an object: {block}"
            )));
        };
        let domain = match block.get("domain") {
            None | Some(Value::Null) => None,
            Some(Value::String(domain)) => Some(domain.as_str()),
            Some(other) => {
                return Err(AppError::Internal(format!(
                    "NoMethodError: undefined method 'include?' for {other}"
                )))
            }
        };
        if domain.is_some_and(|domain| domain.contains('*')) {
            continue;
        }
        let severity = match block.get("severity") {
            None | Some(Value::Null) => Some(None),
            Some(Value::String(severity)) => Some(Some(severity.as_str())),
            // No `when` matches another type.
            Some(_) => None,
        };
        let Some(action) =
            severity.and_then(|severity| action_from_severity(subscription, severity))
        else {
            continue;
        };
        advisories.push(NewAdvisory {
            target_key: normalize_domain(domain)?,
            target_type: "domain",
            moderation_subscription_id: subscription.id,
            action,
        });
    }
    Ok(Some(advisories))
}

/// `TagManager.instance.normalize_domain(domain)`; a nil key fails the insert upstream.
fn normalize_domain(domain: Option<&str>) -> AppResult<String> {
    crate::vendor::addressable_host::normalize_domain(domain)
        .map_err(|error| {
            AppError::Internal(format!("Addressable::URI::InvalidURIError: {error:?}"))
        })?
        .ok_or_else(|| {
            AppError::Internal(
                "PG::NotNullViolation: moderation_subscription_advisories.target_key".to_owned(),
            )
        })
}

/// `synchronize_advisories`.
async fn synchronize_advisories(
    pool: &PgPool,
    subscription: &ModerationSubscription,
    advisories: &[NewAdvisory],
) -> AppResult<()> {
    advisory::upsert_all(pool, advisories).await?;
    for target_type in TARGET_TYPES {
        let keep: Vec<String> = advisories
            .iter()
            .filter(|advisory| advisory.target_type == target_type)
            .map(|advisory| advisory.target_key.clone())
            .collect();
        advisory::delete_others(pool, subscription.id, target_type, &keep).await?;
    }
    subscription.touch_last_synced_at(pool).await
}

/// `action_from_severity(subscription, severity)`.
pub fn action_from_severity(
    subscription: &ModerationSubscription,
    severity: Option<&str>,
) -> Option<&'static str> {
    let list_action = subscription.list_action_name();
    match severity {
        None | Some("") => Some(match list_action {
            Some("accept") => "accept",
            _ => "reject",
        }),
        Some("accept" | "allow") => (list_action != Some("reject")).then_some("accept"),
        Some("limit" | "silence") => (list_action != Some("accept")).then_some("limit"),
        Some("block" | "reject" | "suspend") => (list_action != Some("accept")).then_some("reject"),
        Some(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn subscription(list_action: Option<i32>) -> ModerationSubscription {
        let now = Utc::now().naive_utc();
        ModerationSubscription {
            id: 7,
            name: Some("List".to_owned()),
            kind: 0,
            url: "https://example.com/list.csv".to_owned(),
            list_action,
            priority: Some(1),
            override_unattributed: false,
            apply_automatically: false,
            retract_automatically: true,
            preserve_relationships: true,
            last_synced_at: None,
            created_at: now,
            updated_at: now,
        }
    }

    #[test]
    fn severities_map_to_actions_by_list_action() {
        let mixed = subscription(None);
        let allow = subscription(Some(0));
        let block = subscription(Some(1));
        assert_eq!(action_from_severity(&mixed, None), Some("reject"));
        assert_eq!(action_from_severity(&allow, Some("")), Some("accept"));
        assert_eq!(action_from_severity(&block, None), Some("reject"));
        assert_eq!(action_from_severity(&mixed, Some("allow")), Some("accept"));
        assert_eq!(action_from_severity(&block, Some("accept")), None);
        assert_eq!(action_from_severity(&mixed, Some("silence")), Some("limit"));
        assert_eq!(action_from_severity(&allow, Some("silence")), None);
        assert_eq!(
            action_from_severity(&block, Some("suspend")),
            Some("reject")
        );
        assert_eq!(action_from_severity(&mixed, Some("noop")), None);
    }

    #[test]
    fn csv_lists_read_with_or_without_headers() {
        let mixed = subscription(None);
        let advisories = csv_advisories(
            &mixed,
            b"#domain,#severity\nExample.COM ,silence\nbad.example,noop\nother.example,\n",
        )
        .unwrap()
        .unwrap();
        assert_eq!(
            advisories
                .iter()
                .map(|advisory| (advisory.target_key.as_str(), advisory.action))
                .collect::<Vec<_>>(),
            [("example.com", "limit"), ("other.example", "reject")]
        );

        let advisories = csv_advisories(&mixed, b"one.example\ntwo.example\n")
            .unwrap()
            .unwrap();
        assert_eq!(
            advisories
                .iter()
                .map(|advisory| advisory.target_key.as_str())
                .collect::<Vec<_>>(),
            ["one.example", "two.example"]
        );
    }

    #[test]
    fn json_lists_skip_wildcards_and_reject_other_documents() {
        let mixed = subscription(None);
        let advisories = json_advisories(
            &mixed,
            br#"[{"domain":"*.example","severity":"suspend"},{"domain":"a.example","severity":"allow"},{"domain":"b.example","severity":5}]"#,
        )
        .unwrap()
        .unwrap();
        assert_eq!(advisories.len(), 1);
        assert_eq!(advisories[0].target_key, "a.example");
        assert_eq!(advisories[0].action, "accept");
        assert_eq!(json_advisories(&mixed, b"{}").unwrap(), None);
        assert_eq!(json_advisories(&mixed, b"not json").unwrap(), None);
    }
}
