use crate::vendor::ruby_string::is_blank;
use std::time::Duration;

use crate::app::lib::webfinger::{self, FetchError};
use crate::app::services::activitypub_fetch_remote_account_service as fetch_remote_account_service;
use crate::app::services::activitypub_process_account_service::Context;
use crate::app::workers;
use crate::error::{AppError, AppResult};
use crate::models::account::{self, AccountRow, SuspensionOrigin};
use crate::models::concerns::attachmentable::Storage;

const LOCK_AUTORELEASE: Duration = Duration::from_secs(15 * 60);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    pub skip_webfinger: bool,
    pub skip_cache: bool,
    pub check_delivery_availability: bool,
    pub suppress_errors: bool,
    pub request_id: Option<String>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            skip_webfinger: false,
            skip_cache: false,
            check_delivery_availability: false,
            suppress_errors: true,
            request_id: None,
        }
    }
}

pub enum Subject<'a> {
    Uri(&'a str),
    Account(Box<AccountRow>),
}

impl<'a> From<&'a str> for Subject<'a> {
    fn from(uri: &'a str) -> Self {
        Self::Uri(uri)
    }
}

impl From<AccountRow> for Subject<'_> {
    fn from(account: AccountRow) -> Self {
        Self::Account(Box::new(account))
    }
}

struct State {
    account: Option<AccountRow>,
    username: Option<String>,
    domain: Option<String>,
    uri: String,
    gone: bool,
    self_link_href: Option<String>,
}

pub async fn call<'a>(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    subject: impl Into<Subject<'a>>,
    options: &Options,
) -> AppResult<Result<Option<AccountRow>, FetchError>> {
    let subject = subject.into();

    if let Subject::Uri(uri) = &subject {
        if is_blank(uri) {
            return Ok(Ok(None));
        }
    }

    let mut state = process_options(context, subject)?;

    match resolve(context, storage, &mut state, options).await? {
        Ok(account) => Ok(Ok(account)),
        Err(failure) => {
            tracing::debug!("Webfinger query for {} failed: {failure:?}", state.uri);
            if options.suppress_errors {
                Ok(Ok(None))
            } else {
                Ok(Err(failure))
            }
        }
    }
}

fn process_options(context: &Context<'_>, subject: Subject<'_>) -> AppResult<State> {
    let (account, username, domain) = match subject {
        Subject::Account(account) => {
            let username = Some(account.username.clone());
            let domain = account.domain.clone();
            (Some(*account), username, domain)
        }
        Subject::Uri(uri) => {
            let trimmed = uri.trim_matches(|c: char| c.is_whitespace() || c == '\0');
            let without_at = trimmed.strip_prefix('@').unwrap_or(trimmed);
            let mut parts: Vec<&str> = without_at.split('@').collect();
            while parts.last() == Some(&"") {
                parts.pop();
            }
            let username = parts.first().map(|part| (*part).to_owned());
            let domain = parts.get(1).map(|part| (*part).to_owned());
            (None, username, domain)
        }
    };

    let domain = if context.tag_manager.local_domain(domain.as_deref()) {
        None
    } else {
        crate::vendor::addressable_host::normalize_domain(domain.as_deref())
            .map_err(|error| AppError::Internal(format!("{error:?}")))?
    };

    let uri = [username.as_deref(), domain.as_deref()]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join("@");

    Ok(State {
        account,
        username,
        domain,
        uri,
        gone: false,
        self_link_href: None,
    })
}

async fn resolve(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    state: &mut State,
    options: &Options,
) -> AppResult<Result<Option<AccountRow>, FetchError>> {
    if state.domain.as_deref() == Some("handle.invalid") {
        let id = state
            .username
            .as_deref()
            .and_then(|username| username.parse::<i64>().ok());
        let found = match id {
            Some(id) => account::find_by_id(context.pool, id).await?,
            None => None,
        };
        return Ok(Ok(found.filter(|account| {
            account.domain.is_some() && account.decision(false).invalidated_username()
        })));
    }

    if domain_not_allowed(context, state.domain.as_deref()).await? {
        return Ok(Ok(None));
    }

    find_remote(context, state).await?;

    if state.account.as_ref().is_some_and(AccountRow::is_local)
        || state.domain.is_none()
        || !webfinger_update_due(context, state, options).await?
    {
        return Ok(Ok(state.account.take()));
    }

    if let Err(failure) = process_webfinger(context, state).await {
        return Ok(Err(failure));
    }

    if context.tag_manager.local_domain(state.domain.as_deref()) {
        state.domain = None;
    }

    if domain_not_allowed(context, state.domain.as_deref()).await? {
        return Ok(Ok(None));
    }

    find_remote(context, state).await?;

    if state.gone
        && state
            .account
            .as_ref()
            .is_some_and(|found| !found.is_local())
    {
        queue_deletion(context, state).await?;
        return Ok(Ok(None));
    }

    if state.account.as_ref().is_some_and(AccountRow::is_local)
        || state.gone
        || !webfinger_update_due(context, state, options).await?
    {
        return Ok(Ok(state.account.take()));
    }

    fetch_account(context, storage, state, options).await
}

async fn domain_not_allowed(context: &Context<'_>, domain: Option<&str>) -> AppResult<bool> {
    match domain {
        None => Ok(false),
        Some(domain) => {
            crate::app::helpers::domain_control_helper::domain_not_allowed_db(
                context.pool,
                context.config,
                domain,
            )
            .await
        }
    }
}

async fn find_remote(context: &Context<'_>, state: &mut State) -> AppResult<()> {
    if state.account.is_some() {
        return Ok(());
    }

    state.account = account::find_remote(
        context.pool,
        state.username.as_deref().unwrap_or_default(),
        state.domain.as_deref(),
    )
    .await?;

    Ok(())
}

async fn webfinger_update_due(
    context: &Context<'_>,
    state: &State,
    options: &Options,
) -> AppResult<bool> {
    if options.check_delivery_availability {
        let host = state.domain.as_deref().unwrap_or_default();
        if !crate::app::lib::delivery_failure_tracker::available(context.pool, host)
            .await
            .map_err(|error| AppError::Internal(error.to_string()))?
        {
            return Ok(false);
        }
    }

    if options.skip_webfinger {
        return Ok(false);
    }

    Ok(options.skip_cache
        || match &state.account {
            None => true,
            Some(account) => account
                .decision(false)
                .is_possibly_stale(context.now.timestamp()),
        })
}

async fn process_webfinger(context: &Context<'_>, state: &mut State) -> Result<(), FetchError> {
    let username = state.username.clone().unwrap_or_default();
    let domain = state.domain.clone().unwrap_or_default();

    let response = match webfinger::fetch(&format!("acct:{}", state.uri), context.environment).await
    {
        Ok(response) => response,
        Err(FetchError::Gone(_)) => {
            state.gone = true;
            return Ok(());
        }
        Err(failure) => return Err(failure),
    };

    let subject = response.subject().as_str().unwrap_or_default().to_owned();
    let (confirmed_username, confirmed_domain) = split_acct(&subject)?;

    if eq_ignore_case(&confirmed_username, &username) && eq_ignore_case(&confirmed_domain, &domain)
    {
        state.username = Some(confirmed_username);
        state.domain = Some(confirmed_domain);
        state.self_link_href = response.self_link_href().as_str().map(str::to_owned);
        return Ok(());
    }

    let response = match webfinger::fetch(
        &format!("acct:{confirmed_username}@{confirmed_domain}"),
        context.environment,
    )
    .await
    {
        Ok(response) => response,
        Err(FetchError::Gone(_)) => {
            state.gone = true;
            return Ok(());
        }
        Err(failure) => return Err(failure),
    };

    let subject = response.subject().as_str().unwrap_or_default().to_owned();
    let (next_username, next_domain) = split_acct(&subject)?;
    state.username = Some(next_username.clone());
    state.domain = Some(next_domain.clone());
    state.self_link_href = response.self_link_href().as_str().map(str::to_owned);

    if !eq_ignore_case(&confirmed_username, &next_username)
        || !eq_ignore_case(&confirmed_domain, &next_domain)
    {
        return Err(FetchError::Error(format!(
            "Too many webfinger redirects for URI {} (stopped at {next_username}@{next_domain})",
            state.uri
        )));
    }

    Ok(())
}

fn split_acct(acct: &str) -> Result<(String, String), FetchError> {
    let without_prefix = acct.strip_prefix("acct:").unwrap_or(acct);
    let parts: Vec<&str> = without_prefix.split('@').collect();

    if parts.len() != 2 {
        return Err(FetchError::Error(
            "Webfinger response is missing user or host value".to_owned(),
        ));
    }

    Ok((parts[0].to_owned(), parts[1].to_owned()))
}

fn eq_ignore_case(left: &str, right: &str) -> bool {
    left.eq_ignore_ascii_case(right)
}

async fn queue_deletion(context: &mut Context<'_>, state: &mut State) -> AppResult<()> {
    let Some(account) = state.account.as_mut() else {
        return Ok(());
    };

    account
        .suspend(
            context.pool,
            context.redis,
            context.now.naive_utc(),
            SuspensionOrigin::Remote,
            true,
        )
        .await?;

    workers::perform_async(
        context.redis,
        workers::account_deletion(),
        vec![
            serde_json::json!(account.id),
            serde_json::json!({ "reserve_username": false, "skip_activitypub": true }),
        ],
    )
    .await?;

    Ok(())
}

async fn fetch_account(
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    state: &mut State,
    options: &Options,
) -> AppResult<Result<Option<AccountRow>, FetchError>> {
    let actor_url = state.self_link_href.clone().unwrap_or_default();

    let lock_name = format!(
        "resolve:{}@{}",
        state.username.as_deref().unwrap_or_default(),
        state.domain.as_deref().unwrap_or_default()
    );
    let mut locked_redis = context.redis.clone();
    let fetch_options = fetch_remote_account_service::Options {
        suppress_errors: options.suppress_errors,
        request_id: options.request_id.clone(),
        ..fetch_remote_account_service::Options::default()
    };

    let fetched = crate::models::concerns::lockable::with_redis_lock(
        &mut locked_redis,
        &lock_name,
        LOCK_AUTORELEASE,
        true,
        crate::vendor::secure_random::uuid(),
        || fetch_remote_account_service::call(context, storage, &actor_url, &fetch_options),
    )
    .await
    .map_err(|error| match error {
        crate::models::concerns::lockable::Error::Redis(error) => AppError::Redis(error),
        other => AppError::Internal(other.to_string()),
    })?;

    match fetched.transpose()? {
        None => Ok(Ok(None)),
        Some(Ok(account)) => Ok(Ok(account)),
        Some(Err(failure)) => Err(AppError::Internal(failure.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_acct_needs_exactly_one_separator() {
        assert_eq!(
            split_acct("acct:alice@example.com"),
            Ok(("alice".to_owned(), "example.com".to_owned()))
        );
        assert!(split_acct("acct:alice").is_err());
        assert!(split_acct("acct:alice@a@b").is_err());
    }

    #[test]
    fn comparison_folds_ascii_only_like_casecmp() {
        assert!(eq_ignore_case("Alice", "aLICE"));
        assert!(!eq_ignore_case("ÉCOLE", "école"));
        assert!(!eq_ignore_case("alice", "bob"));
    }
}
