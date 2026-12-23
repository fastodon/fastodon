use crate::vendor::ruby_string::is_blank;
use serde_json::Value;

use crate::app::helpers::json_ld_helper::blank;

use crate::error::AppResult;
use crate::models::account::AccountRow;

pub const SUPPORTED_TYPES: [&str; 5] =
    ["Application", "Group", "Organization", "Person", "Service"];

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Message(String),
}

fn error(message: impl Into<String>) -> Error {
    Error::Message(message.into())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    pub prefetched_body: Option<String>,
    pub break_on_redirect: bool,
    pub only_key: bool,
    pub suppress_errors: bool,
    pub request_id: Option<String>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            prefetched_body: None,
            break_on_redirect: false,
            only_key: false,
            suppress_errors: true,
            request_id: None,
        }
    }
}

impl Options {
    pub fn suppressing() -> Self {
        Self {
            suppress_errors: true,
            ..Self::default()
        }
    }
}

pub async fn call(
    context: &mut crate::app::services::activitypub_process_account_service::Context<'_>,
    storage: &crate::models::concerns::attachmentable::Storage<'_>,
    uri: &str,
    options: &Options,
) -> AppResult<Result<Option<AccountRow>, Error>> {
    match resolve(context, storage, uri, options).await? {
        Ok(account) => Ok(Ok(account)),
        Err(failure) => {
            tracing::debug!("Fetching actor {uri} failed: {failure}");
            if options.suppress_errors {
                Ok(Ok(None))
            } else {
                Ok(Err(failure))
            }
        }
    }
}

async fn resolve(
    context: &mut crate::app::services::activitypub_process_account_service::Context<'_>,
    storage: &crate::models::concerns::attachmentable::Storage<'_>,
    uri: &str,
    options: &Options,
) -> AppResult<Result<Option<AccountRow>, Error>> {
    if crate::app::helpers::domain_control_helper::domain_not_allowed_db(
        context.pool,
        context.config,
        uri,
    )
    .await?
    {
        return Ok(Ok(None));
    }

    if crate::app::lib::activitypub_tag_manager::local_uri(Some(uri), context.tag_manager) {
        let resolved = crate::app::lib::activitypub_tag_manager::uri_to_actor_id(
            context.pool,
            Some(uri),
            context.tag_manager,
        )
        .await?;
        return Ok(Ok(match resolved {
            Some(id) => Some(crate::models::account::find(context.pool, id).await?),
            None => None,
        }));
    }

    let json = match &options.prefetched_body {
        Some(body) => crate::app::helpers::json_ld_helper::body_to_json(body, Some(uri)),
        None => {
            let draft = context.signer_for(None).await?;
            let signing = draft.map(
                crate::app::lib::http_signature_draft::HttpSignatureDraft::into_request_signer,
            );
            let signer = signing.as_ref();
            match crate::app::helpers::json_ld_helper::fetch_resource(
                uri,
                false,
                crate::app::helpers::json_ld_helper::RaiseOnError::All,
                context.date,
                context.environment,
                signer,
                crate::app::lib::request::DEFAULT_BODY_LIMIT,
            )
            .await
            {
                Ok(json) => json,
                Err(crate::app::helpers::json_ld_helper::FetchError::UnexpectedResponse(410)) => {
                    queue_deletion(context, uri).await?;
                    return Ok(Err(error(format!(
                        "Error fetching actor JSON at {uri} (HTTP 410)"
                    ))));
                }
                Err(crate::app::helpers::json_ld_helper::FetchError::UnexpectedResponse(code)) => {
                    return Ok(Err(error(format!(
                        "Error fetching actor JSON at {uri} (HTTP {code})"
                    ))));
                }
                Err(failure) => {
                    return Ok(Err(error(format!(
                        "Error fetching actor JSON at {uri}: {failure}"
                    ))));
                }
            }
        }
    };

    let Some(json) = json else {
        return Ok(Err(error(format!("Error fetching actor JSON at {uri}"))));
    };

    if !crate::app::helpers::json_ld_helper::supported_context(
        Some(&json),
        crate::app::lib::activitypub_tag_manager::CONTEXT,
    ) {
        return Ok(Err(error(format!(
            "Unsupported JSON-LD context for document {uri}"
        ))));
    }

    let expected_type = json.get("type").is_some_and(|declared| {
        SUPPORTED_TYPES.iter().any(|wanted| {
            crate::app::helpers::json_ld_helper::equals_or_includes(
                declared,
                &Value::String((*wanted).to_owned()),
            )
        })
    });
    if !expected_type {
        return Ok(Err(error(format!(
            "Unexpected object type for actor {uri} (expected any of: {SUPPORTED_TYPES:?})"
        ))));
    }

    if options.break_on_redirect && !json.get("movedTo").is_none_or(blank) {
        return Ok(Err(error(format!(
            "Actor {uri} has moved to {}",
            json.get("movedTo").unwrap_or(&Value::Null)
        ))));
    }

    if json.get("preferredUsername").is_none_or(blank) && json.get("webfinger").is_none_or(blank) {
        return Ok(Err(error(format!(
            "Actor {uri} has neither 'preferredUsername' nor `webfinger`, which is a requirement for Mastodon compatibility"
        ))));
    }

    let actor_uri = json
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();

    let mut username = None;
    let mut domain = None;
    if let Some(Value::String(handle)) = json.get("webfinger") {
        let (found_username, found_domain) = split_acct(handle);
        username = found_username;
        domain = found_domain;
    }

    if username.as_ref().is_none_or(|value| value.is_empty())
        || domain.as_ref().is_none_or(|value| value.is_empty())
    {
        if json.get("preferredUsername").is_none_or(blank) {
            return Ok(Err(error(format!(
                "Actor {uri} has no `preferredUsername`, and either a bogus or missing `webfinger`, which is a requirement for Mastodon compatibility"
            ))));
        }
        if !json.get("webfinger").is_none_or(blank) {
            tracing::debug!(
                "Actor {uri} has an invalid `webfinger` value, falling back to `preferredUsername`"
            );
        }
        username = json
            .get("preferredUsername")
            .and_then(Value::as_str)
            .map(str::to_owned);
        domain = crate::vendor::addressable_uri::Uri::parse_str(&actor_uri)
            .ok()
            .and_then(|parsed| parsed.normalized_host());
    }

    let mut username = username.unwrap_or_default();
    let mut domain = domain.unwrap_or_default();

    if !options.only_key {
        if let Err(failure) =
            check_webfinger(context, &actor_uri, &mut username, &mut domain).await?
        {
            return Ok(Err(failure));
        }
    }

    let account = crate::app::services::activitypub_process_account_service::call(
        context,
        storage,
        &username,
        &domain,
        &json,
        &crate::app::services::activitypub_process_account_service::Options {
            only_key: options.only_key,
            verified_webfinger: !options.only_key,
            signed_with_known_key: false,
            request_id: options.request_id.clone(),
        },
    )
    .await?;

    Ok(Ok(account))
}

async fn queue_deletion(
    context: &mut crate::app::services::activitypub_process_account_service::Context<'_>,
    uri: &str,
) -> AppResult<()> {
    let account = sqlx::query_as::<_, AccountRow>(sqlx::AssertSqlSafe(format!(
        "SELECT {} FROM accounts WHERE domain IS NOT NULL AND uri = $1 ORDER BY id ASC LIMIT 1",
        crate::models::account::COLUMNS
    )))
    .bind(uri)
    .fetch_optional(context.pool)
    .await?;
    let Some(mut account) = account else {
        return Ok(());
    };
    account
        .suspend(
            context.pool,
            context.redis,
            context.now.naive_utc(),
            crate::models::account::SuspensionOrigin::Remote,
            true,
        )
        .await?;
    crate::app::workers::perform_async(
        context.redis,
        crate::app::workers::account_deletion(),
        vec![
            serde_json::json!(account.id),
            serde_json::json!({ "reserve_username": false, "skip_activitypub": true }),
        ],
    )
    .await?;
    Ok(())
}

pub(crate) async fn check_webfinger(
    context: &crate::app::services::activitypub_process_account_service::Context<'_>,
    actor_uri: &str,
    username: &mut String,
    domain: &mut String,
) -> AppResult<Result<(), Error>> {
    let response = match crate::app::lib::webfinger::fetch(
        &format!("acct:{username}@{domain}"),
        context.environment,
    )
    .await
    {
        Ok(response) => response,
        Err(failure) => {
            return Ok(Err(error(format!(
                "Webfinger error when resolving {username}@{domain}: {failure:?}"
            ))));
        }
    };

    let subject = response.subject().as_str().unwrap_or_default().to_owned();
    let (confirmed_username, confirmed_domain) = split_acct(&subject);
    let confirmed_username = confirmed_username.unwrap_or_default();
    let confirmed_domain = confirmed_domain.unwrap_or_default();

    if !supported_username(&confirmed_username) {
        return Ok(Err(error(format!(
            "Unsupported username format in webfinger response for {username}@{domain}"
        ))));
    }
    if [&confirmed_username, &confirmed_domain]
        .iter()
        .any(|part| is_blank(part))
    {
        return Ok(Err(error(format!(
            "Malformed subject ({subject}) in webfinger response for {username}@{domain}"
        ))));
    }

    if username.eq_ignore_ascii_case(&confirmed_username)
        && domain.eq_ignore_ascii_case(&confirmed_domain)
    {
        if response.self_link_href().as_str() != Some(actor_uri) {
            return Ok(Err(error(format!(
                "Webfinger response for {username}@{domain} does not loop back to {actor_uri}"
            ))));
        }
        return Ok(Ok(()));
    }

    let response = match crate::app::lib::webfinger::fetch(
        &format!("acct:{confirmed_username}@{confirmed_domain}"),
        context.environment,
    )
    .await
    {
        Ok(response) => response,
        Err(failure) => {
            return Ok(Err(error(format!(
                "Webfinger error when resolving {confirmed_username}@{confirmed_domain}: {failure:?}"
            ))));
        }
    };

    let subject = response.subject().as_str().unwrap_or_default().to_owned();
    let (next_username, next_domain) = split_acct(&subject);
    *username = next_username.unwrap_or_default();
    *domain = next_domain.unwrap_or_default();

    if !confirmed_username.eq_ignore_ascii_case(username)
        || !confirmed_domain.eq_ignore_ascii_case(domain)
    {
        return Ok(Err(error(format!(
            "Too many webfinger redirects for URI {actor_uri} (stopped at {username}@{domain})"
        ))));
    }
    if response.self_link_href().as_str() != Some(actor_uri) {
        return Ok(Err(error(format!(
            "Webfinger response for {username}@{domain} does not loop back to {actor_uri}"
        ))));
    }
    if !supported_username(username) {
        return Ok(Err(error(format!(
            "Unsupported username format in webfinger response for {username}@{domain}"
        ))));
    }
    if [&*username, &*domain].iter().any(|part| is_blank(part)) {
        return Ok(Err(error(format!(
            "Malformed subject ({subject}) in webfinger response for {actor_uri}"
        ))));
    }

    Ok(Ok(()))
}

/// `Account::USERNAME_ONLY_RE`: a remote handle, which may have dots and dashes, as in the
/// `mastodon.internal` every Mastodon server signs its fetches with.
fn supported_username(username: &str) -> bool {
    crate::models::account::matches_lenient_username(username)
}

pub fn split_acct(acct: &str) -> (Option<String>, Option<String>) {
    let without_prefix = acct.strip_prefix("acct:").unwrap_or(acct);
    let mut parts = without_prefix.split('@');
    let username = parts.next().map(str::to_owned);
    let domain = parts.next().map(str::to_owned);
    (username, domain)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_acct_drops_the_scheme_and_splits_once() {
        assert_eq!(
            split_acct("acct:alice@example.com"),
            (Some("alice".into()), Some("example.com".into()))
        );
        assert_eq!(
            split_acct("alice@example.com"),
            (Some("alice".into()), Some("example.com".into()))
        );
        assert_eq!(
            split_acct("acct:alice@a@b"),
            (Some("alice".into()), Some("a".into()))
        );
        assert_eq!(split_acct("alice"), (Some("alice".into()), None));
        assert_eq!(split_acct(""), (Some(String::new()), None));
    }

    #[test]
    fn webfinger_accepts_the_remote_handles_upstream_does() {
        for username in ["alice", "mastodon.internal", "first-last", "a_b.c-d"] {
            assert!(supported_username(username), "{username}");
        }
        for username in ["", ".alice", "alice.", "a..", "a b", "a@b"] {
            assert!(!supported_username(username), "{username}");
        }
    }

    #[test]
    fn the_supported_actor_types_are_the_five_upstream_ones() {
        assert_eq!(
            SUPPORTED_TYPES,
            ["Application", "Group", "Organization", "Person", "Service"]
        );
    }
}
