use crate::vendor::ruby_string::is_blank;
use std::sync::OnceLock;

use regex::Regex;

use crate::app::lib::request::Signer;
use crate::app::services::activitypub_context::Context;
use crate::app::services::activitypub_process_activity_service::ActorVerifier;
use crate::app::services::{
    account_search_service, resolve_url_service, statuses_search_service, tag_search_service,
};
use crate::error::AppResult;
use crate::models::account::AccountRow;
use crate::models::concerns::attachmentable::Storage;

fn quote_equivalent_characters() -> &'static Regex {
    static REGEX: OnceLock<Regex> = OnceLock::new();
    REGEX.get_or_init(|| {
        Regex::new("[\u{201c}\u{201d}\u{201e}\u{ab}\u{bb}\u{300c}\u{300d}\u{300e}\u{300f}\u{300a}\u{300b}]")
            .expect("QUOTE_EQUIVALENT_CHARACTERS compiles")
    })
}

fn url_query_regex() -> &'static Regex {
    static REGEX: OnceLock<Regex> = OnceLock::new();
    REGEX.get_or_init(|| Regex::new(r"(?i)\Ahttps?://").expect("url query pattern compiles"))
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Options {
    pub kind: Option<String>,
    pub limit: i64,
    pub offset: i64,
    pub resolve: bool,
    pub following: bool,
    pub query_fasp: bool,
    pub account_id: Option<i64>,
    pub min_id: Option<i64>,
    pub max_id: Option<i64>,
    pub exclude_unreviewed: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Results {
    pub accounts: Vec<i64>,
    pub statuses: Vec<i64>,
    pub hashtags: Vec<i64>,
    pub collections: Vec<i64>,
}

pub fn normalize_query(query: Option<&str>) -> String {
    let trimmed = query
        .unwrap_or_default()
        .trim_matches(|c: char| c.is_ascii_whitespace() || c == '\0');
    quote_equivalent_characters()
        .replace_all(trimmed, "\"")
        .into_owned()
}

pub async fn call<V: ActorVerifier + Sync>(
    verifier: &V,
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    query: Option<&str>,
    account: Option<&AccountRow>,
    options: &Options,
    signer: Option<Signer<'_>>,
) -> AppResult<Results> {
    let limit = options.limit;
    let query = normalize_query(query);
    let offset = if options.kind.is_none() {
        0
    } else {
        options.offset
    };
    let mut results = Results::default();

    if is_blank(&query) || limit == 0 {
        return Ok(results);
    }

    if options.resolve && url_query_regex().is_match(&query) {
        let resolved = resolve_url_service::call(
            verifier,
            context,
            storage,
            &query,
            account.map(|account| account.id),
            signer,
        )
        .await?;

        let Some(resolved) = resolved else {
            return Ok(results);
        };

        if offset > 0 {
            return Ok(results);
        }

        let (kind, id) = match resolved {
            resolve_url_service::Resolved::Account(id) => ("accounts", id),
            resolve_url_service::Resolved::Status(id) => ("statuses", id),
            resolve_url_service::Resolved::Collection(id) => ("collections", id),
        };

        if options.kind.as_deref().is_some_and(|wanted| wanted != kind) {
            return Ok(results);
        }

        match kind {
            "accounts" => results.accounts = vec![id],
            "statuses" => results.statuses = vec![id],
            _ => results.collections = vec![id],
        }

        return Ok(results);
    }

    if searchable(options.kind.as_deref(), "accounts") {
        results.accounts = account_search_service::call(
            context,
            storage,
            &query,
            account,
            &account_search_service::Options {
                limit,
                offset,
                resolve: options.resolve,
                following: options.following,
                use_searchable_text: true,
                query_fasp: options.query_fasp,
            },
        )
        .await?;
    }

    if searchable(options.kind.as_deref(), "hashtags") {
        results.hashtags = tag_search_service::call(
            context.pool,
            &query,
            limit,
            offset,
            crate::models::tag::SearchOptions {
                exclude_unlistable: false,
                exclude_unreviewed: options.exclude_unreviewed,
            },
            crate::config::chewy::enabled_from_process(),
        )
        .await?
        .into_iter()
        .map(|tag| tag.id)
        .collect();
    }

    if status_searchable(
        options.kind.as_deref(),
        crate::config::chewy::enabled_from_process(),
        account.is_some(),
    ) {
        results.statuses = statuses_search_service::call(
            context.pool,
            context.tag_manager,
            Some(&query),
            account.unwrap().id,
            &statuses_search_service::Options {
                limit,
                offset,
                account_id: options.account_id,
                min_id: options.min_id,
                max_id: options.max_id,
            },
        )
        .await?;
    }

    Ok(results)
}

pub fn searchable(kind: Option<&str>, wanted: &str) -> bool {
    match kind.filter(|kind| !is_blank(kind)) {
        None => true,
        Some(kind) => kind == wanted,
    }
}

pub fn status_searchable(kind: Option<&str>, chewy_enabled: bool, signed_in: bool) -> bool {
    chewy_enabled && searchable(kind, "statuses") && signed_in
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curly_and_cjk_quotes_all_become_ascii_quotes() {
        assert_eq!(
            normalize_query(Some("  \u{201c}a\u{201d} \u{300c}b\u{300d}  ")),
            "\"a\" \"b\""
        );
    }

    #[test]
    fn a_blank_type_searches_everything() {
        assert!(searchable(None, "accounts"));
        assert!(searchable(Some(""), "statuses"));
        assert!(searchable(Some("hashtags"), "hashtags"));
        assert!(!searchable(Some("hashtags"), "accounts"));
    }

    #[test]
    fn statuses_need_elasticsearch_and_a_signed_in_account() {
        assert!(status_searchable(None, true, true));
        assert!(!status_searchable(None, false, true));
        assert!(!status_searchable(None, true, false));
        assert!(!status_searchable(Some("accounts"), true, true));
    }
}
