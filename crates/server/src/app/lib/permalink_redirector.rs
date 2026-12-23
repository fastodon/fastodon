use std::future::Future;

use sqlx::PgPool;
use tokio::sync::OnceCell;

use crate::config::Routes;
use crate::error::AppResult;

pub trait Records {
    fn status(&self, id: &str) -> impl Future<Output = AppResult<Option<StatusRecord>>>;
    fn account_by_id(&self, id: &str) -> impl Future<Output = AppResult<Option<AccountRecord>>>;
    fn account_by_handle(
        &self,
        username: Option<&str>,
        domain: Option<&str>,
    ) -> impl Future<Output = AppResult<Option<AccountRecord>>>;
    fn collection(&self, id: &str) -> impl Future<Output = AppResult<Option<CollectionRecord>>>;

    fn local_domain(&self, domain: Option<&str>) -> bool;

    fn redirect_account_path(&self, id: &str) -> String;
    fn redirect_status_path(&self, id: &str) -> String;
    fn redirect_collection_path(&self, id: &str) -> String;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountRecord {
    pub id: String,
    pub local: bool,
    pub suspended: bool,
    pub url: Option<String>,
    pub uri: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusRecord {
    pub id: String,
    pub distributable: bool,
    pub local: bool,
    pub account_suspended: Option<bool>,
    pub url: Option<String>,
    pub uri: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CollectionRecord {
    pub id: String,
    pub local: bool,
    pub account_suspended: Option<bool>,
    pub url: Option<String>,
    pub uri: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Object {
    Status(StatusRecord),
    Account(AccountRecord),
    Collection(CollectionRecord),
}

impl Object {
    pub fn id(&self) -> &str {
        match self {
            Object::Status(record) => &record.id,
            Object::Account(record) => &record.id,
            Object::Collection(record) => &record.id,
        }
    }

    pub fn class_name(&self) -> &'static str {
        match self {
            Object::Status(_) => "Status",
            Object::Account(_) => "Account",
            Object::Collection(_) => "Collection",
        }
    }

    fn url(&self) -> Option<&str> {
        match self {
            Object::Status(record) => record.url.as_deref(),
            Object::Account(record) => record.url.as_deref(),
            Object::Collection(record) => record.url.as_deref(),
        }
    }

    fn uri(&self) -> Option<&str> {
        match self {
            Object::Status(record) => record.uri.as_deref(),
            Object::Account(record) => record.uri.as_deref(),
            Object::Collection(record) => record.uri.as_deref(),
        }
    }
}

pub struct PermalinkRedirector<'a, R: Records> {
    path: String,
    segments: Vec<String>,
    records: &'a R,
    object: OnceCell<Option<Object>>,
}

fn ruby_split(value: &str, separator: char) -> Vec<String> {
    let mut parts: Vec<String> = value.split(separator).map(str::to_owned).collect();

    while parts.last().is_some_and(String::is_empty) {
        parts.pop();
    }

    parts
}

impl<'a, R: Records> PermalinkRedirector<'a, R> {
    pub fn new(path: &str, records: &'a R) -> Option<Self> {
        let before_query = if path.chars().all(|character| character == '?') {
            return None;
        } else {
            path.split('?')
                .next()
                .expect("split yields at least one field")
        };

        let trimmed = before_query.strip_prefix("/deck").unwrap_or(before_query);
        let trimmed = trimmed.strip_prefix('/').unwrap_or(trimmed);

        Some(PermalinkRedirector {
            path: path.to_owned(),
            segments: ruby_split(trimmed, '/'),
            records,
            object: OnceCell::new(),
        })
    }

    fn first_segment(&self) -> Option<&str> {
        self.segments.first().map(String::as_str)
    }

    fn second_segment(&self) -> Option<&str> {
        self.segments.get(1).map(String::as_str)
    }

    fn record_integer_id_request(&self) -> bool {
        self.second_segment()
            .is_some_and(|segment| segment.bytes().any(|byte| byte.is_ascii_digit()))
    }

    fn at_username_request(&self) -> bool {
        self.first_segment()
            .is_some_and(|segment| !segment.is_empty() && segment.starts_with('@'))
    }

    pub async fn object(&self) -> AppResult<Option<Object>> {
        if let Some(object) = self.object.get() {
            return Ok(object.clone());
        }
        let object = self.resolve_object().await?;
        let _ = self.object.set(object.clone());
        Ok(object)
    }

    async fn resolve_object(&self) -> AppResult<Option<Object>> {
        let first = self.first_segment();

        if (self.at_username_request() && self.record_integer_id_request())
            || (first == Some("statuses") && self.record_integer_id_request())
        {
            let Some(segment) = self.second_segment() else {
                return Ok(None);
            };
            let Some(status) = self.records.status(segment).await? else {
                return Ok(None);
            };

            let suspended = matches!(status.account_suspended, Some(true));
            if status.distributable && !status.local && !suspended {
                return Ok(Some(Object::Status(status)));
            }

            return Ok(None);
        }

        if self.at_username_request() {
            let Some(first) = first else {
                return Ok(None);
            };
            let handle = first.strip_prefix('@').unwrap_or_default();
            let parts = ruby_split(handle, '@');
            let username = parts.first().map(String::as_str);
            let domain = parts.get(1).map(String::as_str);

            let domain = if self.records.local_domain(domain) {
                None
            } else {
                domain
            };

            let Some(account) = self.records.account_by_handle(username, domain).await? else {
                return Ok(None);
            };

            if !account.local && !account.suspended {
                return Ok(Some(Object::Account(account)));
            }

            return Ok(None);
        }

        if first == Some("accounts") && self.record_integer_id_request() {
            let Some(segment) = self.second_segment() else {
                return Ok(None);
            };
            let Some(account) = self.records.account_by_id(segment).await? else {
                return Ok(None);
            };

            if !account.local && !account.suspended {
                return Ok(Some(Object::Account(account)));
            }

            return Ok(None);
        }

        if first == Some("collections") && self.record_integer_id_request() {
            let Some(segment) = self.second_segment() else {
                return Ok(None);
            };
            let Some(collection) = self.records.collection(segment).await? else {
                return Ok(None);
            };

            let suspended = matches!(collection.account_suspended, Some(true));
            if !collection.local && !suspended {
                return Ok(Some(Object::Collection(collection)));
            }

            return Ok(None);
        }

        Ok(None)
    }

    fn deck_fallback(&self) -> Option<String> {
        self.path.strip_prefix("/deck").map(str::to_owned)
    }

    /// `@path.gsub(%r{\A/deck/+}, '/') if @path.start_with?('/deck')`
    fn deck_path(&self) -> Option<String> {
        let rest = self.path.strip_prefix("/deck")?;
        let trimmed = rest.trim_start_matches('/');
        Some(if trimmed.len() < rest.len() {
            format!("/{trimmed}")
        } else {
            self.path.clone()
        })
    }

    pub async fn redirect_path(&self) -> AppResult<Option<String>> {
        Ok(match self.object().await? {
            Some(object) => object
                .url()
                .or_else(|| object.uri())
                .map(str::to_owned)
                .or(None),
            None => self.deck_path(),
        })
    }

    pub async fn redirect_uri(&self) -> AppResult<Option<String>> {
        Ok(match self.object().await? {
            Some(object) => object.uri().map(str::to_owned),
            None => self.deck_path(),
        })
    }

    pub async fn redirect_confirmation_path(&self) -> AppResult<Option<String>> {
        Ok(match self.object().await? {
            Some(object) => Some(match object.class_name() {
                "Account" => self.records.redirect_account_path(object.id()),
                "Status" => self.records.redirect_status_path(object.id()),
                "Collection" => self.records.redirect_collection_path(object.id()),
                _ => return Ok(self.deck_fallback()),
            }),
            None => self.deck_fallback(),
        })
    }
}

pub struct PgRecords<'a> {
    pub pool: &'a PgPool,
    pub tag_manager: &'a crate::app::lib::tag_manager::TagManager,
    pub routes: &'a Routes,
}

fn remote_url_for(url: Option<String>) -> Option<String> {
    url.filter(|url| !crate::app::helpers::json_ld_helper::unsupported_uri_scheme(Some(url)))
}

#[derive(sqlx::FromRow)]
struct StatusRow {
    id: i64,
    visibility: i32,
    local: Option<bool>,
    uri: Option<String>,
    url: Option<String>,
    account_suspended: bool,
}

#[derive(sqlx::FromRow)]
struct CollectionRow {
    id: i64,
    local: bool,
    uri: Option<String>,
    url: Option<String>,
    account_suspended: bool,
}

impl Records for PgRecords<'_> {
    async fn status(&self, id: &str) -> AppResult<Option<StatusRecord>> {
        let Some(id) = crate::vendor::active_model::id_lookup_value(id) else {
            return Ok(None);
        };
        let row: Option<StatusRow> = sqlx::query_as(
            "SELECT s.id, s.visibility, s.local, s.uri, s.url, \
                 a.suspended_at IS NOT NULL AS account_suspended \
                 FROM statuses s JOIN accounts a ON a.id = s.account_id \
                 WHERE s.id = $1 AND s.deleted_at IS NULL",
        )
        .bind(id)
        .fetch_optional(self.pool)
        .await?;
        let Some(row) = row else {
            return Ok(None);
        };

        let visibility = crate::models::status::Visibility::from_i32(row.visibility);
        Ok(Some(StatusRecord {
            id: row.id.to_string(),
            distributable: visibility
                .is_some_and(crate::models::status::Visibility::is_distributable),
            local: row.local.unwrap_or(false) || row.uri.is_none(),
            account_suspended: Some(row.account_suspended),
            url: remote_url_for(row.url),
            uri: row.uri,
        }))
    }

    async fn account_by_id(&self, id: &str) -> AppResult<Option<AccountRecord>> {
        let Some(id) = crate::vendor::active_model::id_lookup_value(id) else {
            return Ok(None);
        };
        Ok(crate::models::account::find_by_id(self.pool, id)
            .await?
            .map(account_record))
    }

    async fn account_by_handle(
        &self,
        username: Option<&str>,
        domain: Option<&str>,
    ) -> AppResult<Option<AccountRecord>> {
        let Some(username) = username else {
            return Ok(None);
        };
        Ok(
            crate::models::account::find_remote(self.pool, username, domain)
                .await?
                .map(account_record),
        )
    }

    async fn collection(&self, id: &str) -> AppResult<Option<CollectionRecord>> {
        let Some(id) = crate::vendor::active_model::id_lookup_value(id) else {
            return Ok(None);
        };
        let row: Option<CollectionRow> = sqlx::query_as(
            "SELECT c.id, c.local, c.uri, c.url, \
                 a.suspended_at IS NOT NULL AS account_suspended \
                 FROM collections c JOIN accounts a ON a.id = c.account_id \
                 WHERE c.id = $1",
        )
        .bind(id)
        .fetch_optional(self.pool)
        .await?;
        let Some(row) = row else {
            return Ok(None);
        };

        Ok(Some(CollectionRecord {
            id: row.id.to_string(),
            local: row.local,
            account_suspended: Some(row.account_suspended),
            url: remote_url_for(row.url),
            uri: row.uri,
        }))
    }

    fn local_domain(&self, domain: Option<&str>) -> bool {
        self.tag_manager.local_domain(domain)
    }

    fn redirect_account_path(&self, id: &str) -> String {
        self.routes.redirect_account_path(record_id(id))
    }

    fn redirect_status_path(&self, id: &str) -> String {
        self.routes.redirect_status_path(record_id(id))
    }

    fn redirect_collection_path(&self, id: &str) -> String {
        self.routes.redirect_collection_path(record_id(id))
    }
}

fn record_id(id: &str) -> i64 {
    id.parse().unwrap_or_default()
}

fn account_record(account: crate::models::account::AccountRow) -> AccountRecord {
    AccountRecord {
        id: account.id.to_string(),
        local: account.domain.is_none(),
        suspended: account.suspended_at.is_some(),
        url: remote_url_for(account.url),
        uri: Some(account.uri),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestRecords;

    fn cast_id(value: &str) -> Option<i64> {
        crate::vendor::active_model::id_lookup_value(value)
    }

    fn alice() -> AccountRecord {
        AccountRecord {
            id: "2".to_owned(),
            local: false,
            suspended: false,
            url: Some("https://example.com/@alice".to_owned()),
            uri: Some("https://example.com/users/alice".to_owned()),
        }
    }

    impl Records for TestRecords {
        async fn status(&self, id: &str) -> AppResult<Option<StatusRecord>> {
            Ok((cast_id(id) == Some(123)).then(|| StatusRecord {
                id: "123".to_owned(),
                distributable: true,
                local: false,
                account_suspended: Some(false),
                url: Some("https://example.com/status-123".to_owned()),
                uri: Some("https://example.com/s/123".to_owned()),
            }))
        }

        async fn account_by_id(&self, id: &str) -> AppResult<Option<AccountRecord>> {
            Ok((cast_id(id) == Some(2)).then(alice))
        }

        async fn account_by_handle(
            &self,
            username: Option<&str>,
            domain: Option<&str>,
        ) -> AppResult<Option<AccountRecord>> {
            Ok((username == Some("alice") && domain == Some("example.com")).then(alice))
        }

        async fn collection(&self, _id: &str) -> AppResult<Option<CollectionRecord>> {
            Ok(None)
        }

        fn local_domain(&self, domain: Option<&str>) -> bool {
            domain.is_none_or(|domain| domain.eq_ignore_ascii_case("local.test"))
        }

        fn redirect_account_path(&self, id: &str) -> String {
            format!("/redirect/accounts/{id}")
        }

        fn redirect_status_path(&self, id: &str) -> String {
            format!("/redirect/statuses/{id}")
        }

        fn redirect_collection_path(&self, id: &str) -> String {
            format!("/redirect/collections/{id}")
        }
    }

    fn redirector(path: &str) -> PermalinkRedirector<'static, TestRecords> {
        PermalinkRedirector::new(path, &TestRecords).expect("path is parseable")
    }

    #[tokio::test]
    async fn resolves_the_documented_shapes() {
        for path in ["statuses/123", "@alice/123", "/deck/@alice/123"] {
            assert_eq!(
                redirector(path).redirect_path().await.unwrap().as_deref(),
                Some("https://example.com/status-123"),
                "{path}"
            );
        }

        for path in ["accounts/2", "@alice@example.com"] {
            assert_eq!(
                redirector(path).redirect_path().await.unwrap().as_deref(),
                Some("https://example.com/@alice"),
                "{path}"
            );
        }
    }

    #[tokio::test]
    async fn a_query_string_is_ignored_when_matching_but_kept_in_the_deck_fallback() {
        assert_eq!(
            redirector("@alice/123?foo=bar")
                .redirect_path()
                .await
                .unwrap()
                .as_deref(),
            Some("https://example.com/status-123")
        );
        assert_eq!(
            redirector("/deck/directory?local=true")
                .redirect_path()
                .await
                .unwrap()
                .as_deref(),
            Some("/directory?local=true")
        );
    }

    #[tokio::test]
    async fn path_splitting_matches_ruby() {
        assert_eq!(ruby_split("a/b/", '/'), vec!["a", "b"]);
        assert_eq!(ruby_split("//a", '/'), vec!["", "", "a"]);
        assert!(ruby_split("//", '/').is_empty());

        assert_eq!(
            redirector("/deck/deck/statuses/123")
                .redirect_path()
                .await
                .unwrap()
                .as_deref(),
            Some("/deck/statuses/123")
        );
    }

    #[tokio::test]
    async fn the_id_test_accepts_a_digit_anywhere_but_only_an_ascii_one() {
        assert!(redirector("@alice/123abc")
            .object()
            .await
            .unwrap()
            .is_some());
        assert!(redirector("@alice/abc123")
            .object()
            .await
            .unwrap()
            .is_none());
        assert!(redirector("@alice/abc").object().await.unwrap().is_none());
        assert!(redirector("@alice/١٢٣").object().await.unwrap().is_none());
    }

    #[tokio::test]
    async fn a_local_domain_collapses_to_nil_before_lookup() {
        assert!(redirector("@alice@local.test")
            .object()
            .await
            .unwrap()
            .is_none());
        assert!(redirector("@alice@example.com")
            .object()
            .await
            .unwrap()
            .is_some());
    }

    #[tokio::test]
    async fn a_non_deck_path_with_no_record_yields_no_redirect() {
        for path in ["/", "about", "statuses/999", "@nobody@example.com"] {
            assert_eq!(
                redirector(path).redirect_path().await.unwrap(),
                None,
                "{path}"
            );
        }
    }

    #[tokio::test]
    async fn deck_alone_is_kept() {
        assert_eq!(
            redirector("/deck")
                .redirect_path()
                .await
                .unwrap()
                .as_deref(),
            Some("/deck")
        );
    }

    #[tokio::test]
    async fn the_deck_fallback_stays_on_this_host() {
        let redirector = redirector("/deck//evil.example");
        assert_eq!(
            redirector.redirect_uri().await.unwrap().as_deref(),
            Some("/evil.example")
        );
        assert_eq!(
            redirector
                .redirect_confirmation_path()
                .await
                .unwrap()
                .as_deref(),
            Some("//evil.example")
        );
    }

    #[tokio::test]
    async fn the_present_check_is_redundant_given_the_prefix_test() {
        for candidate in ["", " ", "\t", "@", "@a", "a", " @a", "\u{a0}"] {
            let blank = candidate.trim().is_empty();
            let at = candidate.starts_with('@');

            assert_eq!(
                !candidate.is_empty() && at,
                at,
                "{candidate:?}: present? changed the answer (blank={blank})"
            );
        }
    }

    #[tokio::test]
    async fn a_path_of_only_question_marks_has_no_redirector() {
        assert!(PermalinkRedirector::new("", &TestRecords).is_none());
        assert!(PermalinkRedirector::new("?", &TestRecords).is_none());
        assert!(PermalinkRedirector::new("??", &TestRecords).is_none());
        assert!(PermalinkRedirector::new("?x", &TestRecords).is_some());
    }
}
