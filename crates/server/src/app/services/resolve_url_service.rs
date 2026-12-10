use std::sync::OnceLock;

use regex::Regex;
use serde_json::Value;

use crate::app::lib::request::Signer;
use crate::app::services::activitypub_context::Context;
use crate::app::services::activitypub_process_activity_service::ActorVerifier;
use crate::app::services::{
    activitypub_fetch_remote_actor_service as fetch_remote_actor_service,
    activitypub_fetch_remote_featured_collection_service as fetch_remote_featured_collection_service,
    activitypub_fetch_remote_status_service, fetch_remote_status_service, fetch_resource_service,
};
use crate::error::AppResult;
use crate::models::concerns::attachmentable::Storage;
use crate::policies::status_policy::{CollectionPolicy, StatusPolicyFacts};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resolved {
    Account(i64),
    Status(i64),
    Collection(i64),
}

fn username_status_regex() -> &'static Regex {
    static REGEX: OnceLock<Regex> = OnceLock::new();
    REGEX.get_or_init(|| {
        Regex::new(r"(?i)/@(?<username>[a-z0-9_]+([.-]+[a-z0-9_]+)*)/(statuses/)?(?<status_id>[0-9a-zA-Z]+)\z")
            .expect("USERNAME_STATUS_RE compiles")
    })
}

pub async fn call<V: ActorVerifier + Sync>(
    verifier: &V,
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    url: &str,
    on_behalf_of: Option<i64>,
    signer: Option<Signer<'_>>,
) -> AppResult<Option<Resolved>> {
    if context.tag_manager.local_url(url) {
        return process_local_url(context, url, on_behalf_of).await;
    }

    let outcome = fetch_resource_service::call(
        url,
        context.date,
        context.environment,
        signer,
        crate::app::lib::request::DEFAULT_BODY_LIMIT,
    )
    .await;

    match &outcome.resource {
        Some(resource) => {
            let resource_url = resource.url.clone();
            let body = resource.prefetched_body.clone();
            process_url(
                verifier,
                context,
                storage,
                &resource_url,
                &body,
                on_behalf_of,
            )
            .await
        }
        None => process_url_from_db(context, url, on_behalf_of, outcome.response_code).await,
    }
}

async fn process_url<V: ActorVerifier + Sync>(
    verifier: &V,
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    resource_url: &str,
    body: &str,
    on_behalf_of: Option<i64>,
) -> AppResult<Option<Resolved>> {
    let json = crate::app::helpers::json_ld_helper::body_to_json(body, None);
    let declared = json.as_ref().and_then(|json| json.get("type")).cloned();
    let Some(declared) = declared else {
        return Ok(None);
    };

    let matches = |candidates: &[&str]| {
        candidates.iter().any(|kind| {
            crate::app::helpers::json_ld_helper::equals_or_includes(
                &declared,
                &Value::String((*kind).to_owned()),
            )
        })
    };

    if matches(&fetch_remote_actor_service::SUPPORTED_TYPES) {
        let account = fetch_remote_actor_service::call(
            context,
            storage,
            resource_url,
            &fetch_remote_actor_service::Options {
                prefetched_body: Some(body.to_owned()),
                ..fetch_remote_actor_service::Options::default()
            },
        )
        .await?
        .unwrap_or(None);
        return Ok(account.map(|account| Resolved::Account(account.id)));
    }

    let status_types: Vec<&str> = crate::app::lib::activitypub_activity::SUPPORTED_TYPES
        .iter()
        .chain(crate::app::lib::activitypub_activity::CONVERTED_TYPES.iter())
        .copied()
        .collect();

    if matches(&status_types) {
        let outcome = fetch_remote_status_service::call(
            verifier,
            context,
            storage,
            resource_url,
            Some(body),
            None,
            None,
        )
        .await?;
        let status_id =
            outcome.and_then(activitypub_fetch_remote_status_service::Outcome::status_id);
        return match status_id {
            None => Ok(None),
            Some(id) => {
                if StatusPolicyFacts::load(context.pool, id, on_behalf_of)
                    .await?
                    .show()
                {
                    Ok(Some(Resolved::Status(id)))
                } else {
                    Err(crate::error::AppError::NotPermitted)
                }
            }
        };
    }

    if matches(&["FeaturedCollection"]) {
        let collection = fetch_remote_featured_collection_service::call(
            context,
            resource_url,
            Some(body),
            on_behalf_of,
            None,
        )
        .await?;
        return match collection {
            None => Ok(None),
            Some(collection) => {
                if CollectionPolicy::load(
                    context.pool,
                    collection.id,
                    on_behalf_of,
                    on_behalf_of.is_some(),
                )
                .await?
                .show()
                {
                    Ok(Some(Resolved::Collection(collection.id)))
                } else {
                    Err(crate::error::AppError::NotPermitted)
                }
            }
        };
    }

    Ok(None)
}

async fn process_url_from_db(
    context: &Context<'_>,
    url: &str,
    on_behalf_of: Option<i64>,
    response_code: Option<u16>,
) -> AppResult<Option<Resolved>> {
    if matches!(response_code, None | Some(500 | 502 | 503 | 504)) {
        let account_id: Option<i64> =
            sqlx::query_scalar("SELECT id FROM accounts WHERE uri = $1 ORDER BY id ASC LIMIT 1")
                .bind(url)
                .fetch_optional(context.pool)
                .await?;
        if let Some(id) = account_id {
            return Ok(Some(Resolved::Account(id)));
        }
    }

    let Some(viewer_id) = on_behalf_of else {
        return Ok(None);
    };
    if !matches!(response_code, Some(401 | 403 | 404)) {
        return Ok(None);
    }

    let guessed_uri = guessed_uri(url);
    let status_id: Option<i64> = sqlx::query_scalar(
        "SELECT id FROM statuses \
         WHERE deleted_at IS NULL \
           AND (uri = $1 OR ($2::text IS NOT NULL AND uri = $2 AND url = $1)) \
         ORDER BY id DESC LIMIT 1",
    )
    .bind(url)
    .bind(guessed_uri.as_deref())
    .fetch_optional(context.pool)
    .await?;

    let Some(status_id) = status_id else {
        return Ok(None);
    };

    if StatusPolicyFacts::load(context.pool, status_id, Some(viewer_id))
        .await?
        .show()
    {
        Ok(Some(Resolved::Status(status_id)))
    } else {
        Ok(None)
    }
}

pub fn guessed_uri(url: &str) -> Option<String> {
    let mut parsed = crate::vendor::addressable_uri::Uri::parse_str(url).ok()?;
    let captures = username_status_regex().captures(parsed.path())?;
    let username = captures.name("username")?.as_str();
    let status_id = captures.name("status_id")?.as_str();
    parsed.set_path(&format!("/users/{username}/statuses/{status_id}"));
    Some(parsed.to_s())
}

async fn process_local_url(
    context: &Context<'_>,
    url: &str,
    on_behalf_of: Option<i64>,
) -> AppResult<Option<Resolved>> {
    let Some(params) = crate::config::route_recognition::recognize_path(url, "GET") else {
        return Ok(None);
    };
    let param = |key: &str| params.get(key).map(String::as_str);

    match param("controller") {
        Some("statuses") => {
            if param("action") != Some("show") {
                return Ok(None);
            }
            let Some(id) = param("id").and_then(|id| id.parse::<i64>().ok()) else {
                return Ok(None);
            };
            check_local_status(context, id, on_behalf_of).await
        }
        Some("accounts") => {
            if param("action") != Some("show") {
                return Ok(None);
            }
            let Some(username) = param("username") else {
                return Ok(None);
            };
            Ok(crate::models::account::find_local(context.pool, username)
                .await?
                .map(|account| Resolved::Account(account.id)))
        }
        Some("home" | "remote_accounts") => {
            if param("action") != Some("index") {
                return Ok(None);
            }
            let Some(handle) = param("username_with_domain").filter(|value| !value.is_empty())
            else {
                return Ok(None);
            };
            let any = param("any").unwrap_or_default();

            if !any.is_empty() && any.chars().all(|c| c.is_ascii_digit()) {
                let Ok(id) = any.parse::<i64>() else {
                    return Ok(None);
                };
                return check_local_status(context, id, on_behalf_of).await;
            }

            if !any.is_empty() {
                return Ok(None);
            }

            let stripped = handle.strip_prefix('@').unwrap_or(handle);
            let mut parts = stripped.split('@');
            let username = parts.next().unwrap_or_default();
            let domain = parts.next().unwrap_or_default();
            if username.is_empty() || domain.is_empty() {
                return Ok(None);
            }
            Ok(
                crate::models::account::find_remote(context.pool, username, Some(domain))
                    .await?
                    .map(|account| Resolved::Account(account.id)),
            )
        }
        Some("collections") => {
            if param("action") != Some("show") {
                return Ok(None);
            }
            let Some(id) = param("id").and_then(|id| id.parse::<i64>().ok()) else {
                return Ok(None);
            };
            let exists: bool =
                sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM collections WHERE id = $1)")
                    .bind(id)
                    .fetch_one(context.pool)
                    .await?;
            if !exists {
                return Ok(None);
            }
            if CollectionPolicy::load(context.pool, id, on_behalf_of, on_behalf_of.is_some())
                .await?
                .show()
            {
                Ok(Some(Resolved::Collection(id)))
            } else {
                Ok(None)
            }
        }
        _ => Ok(None),
    }
}

async fn check_local_status(
    context: &Context<'_>,
    status_id: i64,
    on_behalf_of: Option<i64>,
) -> AppResult<Option<Resolved>> {
    let exists: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM statuses WHERE id = $1)")
        .bind(status_id)
        .fetch_one(context.pool)
        .await?;
    if !exists {
        return Ok(None);
    }

    if StatusPolicyFacts::load(context.pool, status_id, on_behalf_of)
        .await?
        .show()
    {
        Ok(Some(Resolved::Status(status_id)))
    } else {
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pretty_status_url_is_rewritten_to_its_actor_uri() {
        assert_eq!(
            guessed_uri("https://example.com/@alice/statuses/123").as_deref(),
            Some("https://example.com/users/alice/statuses/123")
        );
        assert_eq!(
            guessed_uri("https://example.com/@alice/123").as_deref(),
            Some("https://example.com/users/alice/statuses/123")
        );
    }

    #[test]
    fn any_other_path_is_left_alone() {
        assert_eq!(
            guessed_uri("https://example.com/users/alice/statuses/1"),
            None
        );
        assert_eq!(guessed_uri("https://example.com/@alice"), None);
    }
}
