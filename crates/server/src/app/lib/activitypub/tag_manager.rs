use crate::app::helpers::json_ld_helper::unsupported_uri_scheme;
use crate::config::Routes;
use crate::error::{AppError, AppResult};
use crate::models::status::Visibility;
use crate::vendor::ruby_string::is_blank;
use sqlx::PgPool;

pub const CONTEXT: &str = "https://www.w3.org/ns/activitystreams";

pub const PUBLIC_COLLECTION: &str = "https://www.w3.org/ns/activitystreams#Public";

pub fn public_collection(uri: Option<&str>) -> bool {
    matches!(
        uri,
        Some(PUBLIC_COLLECTION) | Some("as:Public") | Some("Public")
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Recipient {
    Public,

    Actor(i64),

    Followers(i64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AudienceAccount {
    pub id: i64,

    pub group: bool,
}

#[derive(Debug, Clone)]
pub struct StatusAudience<'a> {
    pub visibility: Visibility,
    pub account_id: i64,

    pub account_silenced: bool,
    pub reblog_account_id: Option<i64>,

    pub mentions: &'a [AudienceAccount],

    pub silenced_followers: &'a [AudienceAccount],

    pub follow_requesters: &'a [AudienceAccount],
}

#[derive(Debug, Clone)]
pub struct LoadedStatusAudience {
    pub visibility: Visibility,
    pub account_id: i64,
    pub account_silenced: bool,
    pub reblog_account_id: Option<i64>,
    pub mentions: Vec<AudienceAccount>,
    pub silenced_followers: Vec<AudienceAccount>,
    pub follow_requesters: Vec<AudienceAccount>,
}

impl LoadedStatusAudience {
    pub async fn load(pool: &PgPool, status_id: i64) -> AppResult<Self> {
        let (visibility, account_id, account_silenced, reblog_account_id): (
            i32,
            i64,
            bool,
            Option<i64>,
        ) = sqlx::query_as(
            "SELECT statuses.visibility, statuses.account_id, \
                    accounts.silenced_at IS NOT NULL, reblogs.account_id \
             FROM statuses \
             JOIN accounts ON accounts.id = statuses.account_id \
             LEFT JOIN statuses reblogs ON reblogs.id = statuses.reblog_of_id \
             WHERE statuses.id = $1",
        )
        .bind(status_id)
        .fetch_optional(pool)
        .await?
        .ok_or(AppError::NotFound)?;
        let visibility = Visibility::from_i32(visibility)
            .ok_or_else(|| AppError::Validation("Visibility is invalid".to_owned()))?;

        let mentions = sqlx::query_as::<_, (i64, bool)>(
            "SELECT accounts.id, COALESCE(accounts.actor_type = 'Group', FALSE) \
             FROM mentions JOIN accounts ON accounts.id = mentions.account_id \
             WHERE mentions.status_id = $1 AND mentions.silent = false \
             ORDER BY mentions.id",
        )
        .bind(status_id)
        .fetch_all(pool)
        .await?
        .into_iter()
        .map(|(id, group)| AudienceAccount { id, group })
        .collect::<Vec<_>>();
        let mentioned_ids = mentions
            .iter()
            .map(|account| account.id)
            .collect::<Vec<_>>();

        let silenced_followers = if mentioned_ids.is_empty() {
            Vec::new()
        } else {
            sqlx::query_as::<_, (i64, bool)>(
                "SELECT accounts.id, COALESCE(accounts.actor_type = 'Group', FALSE) \
                 FROM accounts JOIN follows ON follows.account_id = accounts.id \
                 WHERE follows.target_account_id = $1 AND accounts.id = ANY($2) \
                 ORDER BY accounts.id",
            )
            .bind(account_id)
            .bind(&mentioned_ids)
            .fetch_all(pool)
            .await?
            .into_iter()
            .map(|(id, group)| AudienceAccount { id, group })
            .collect()
        };
        let follow_requesters = if mentioned_ids.is_empty() {
            Vec::new()
        } else {
            sqlx::query_as::<_, (i64, bool)>(
                "SELECT accounts.id, COALESCE(accounts.actor_type = 'Group', FALSE) \
                 FROM follow_requests \
                 JOIN accounts ON accounts.id = follow_requests.account_id \
                 WHERE follow_requests.target_account_id = $1 \
                   AND follow_requests.account_id = ANY($2) \
                 ORDER BY follow_requests.id",
            )
            .bind(account_id)
            .bind(&mentioned_ids)
            .fetch_all(pool)
            .await?
            .into_iter()
            .map(|(id, group)| AudienceAccount { id, group })
            .collect()
        };

        Ok(Self {
            visibility,
            account_id,
            account_silenced,
            reblog_account_id,
            mentions,
            silenced_followers,
            follow_requesters,
        })
    }

    fn borrowed(&self) -> StatusAudience<'_> {
        StatusAudience {
            visibility: self.visibility,
            account_id: self.account_id,
            account_silenced: self.account_silenced,
            reblog_account_id: self.reblog_account_id,
            mentions: &self.mentions,
            silenced_followers: &self.silenced_followers,
            follow_requesters: &self.follow_requesters,
        }
    }

    pub fn to(&self) -> Vec<Addressed> {
        to(&self.borrowed())
    }

    pub fn cc(&self) -> Vec<Addressed> {
        cc(&self.borrowed())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Addressed {
    pub recipient: Recipient,
    pub compactable: bool,
}

impl Addressed {
    fn kept(recipient: Recipient) -> Self {
        Self {
            recipient,
            compactable: false,
        }
    }

    fn compactable(recipient: Recipient) -> Self {
        Self {
            recipient,
            compactable: true,
        }
    }
}

fn push_account(out: &mut Vec<Addressed>, account: &AudienceAccount) {
    out.push(Addressed::compactable(Recipient::Actor(account.id)));

    if account.group {
        out.push(Addressed::compactable(Recipient::Followers(account.id)));
    }
}

fn mentioned_audience(status: &StatusAudience) -> Vec<Addressed> {
    let mut out = Vec::new();

    if status.account_silenced {
        for account in status.silenced_followers {
            push_account(&mut out, account);
        }
        for account in status.follow_requesters {
            push_account(&mut out, account);
        }
    } else {
        for account in status.mentions {
            push_account(&mut out, account);
        }
    }

    out
}

pub fn to(status: &StatusAudience) -> Vec<Addressed> {
    match status.visibility {
        Visibility::Public => vec![Addressed::kept(Recipient::Public)],

        Visibility::Unlisted | Visibility::Private => {
            vec![Addressed::kept(Recipient::Followers(status.account_id))]
        }
        Visibility::Direct | Visibility::Limited => mentioned_audience(status),
    }
}

pub fn cc(status: &StatusAudience) -> Vec<Addressed> {
    let mut out = Vec::new();

    if let Some(reblog_account_id) = status.reblog_account_id {
        out.push(Addressed::kept(Recipient::Actor(reblog_account_id)));
    }

    match status.visibility {
        Visibility::Public => out.push(Addressed::kept(Recipient::Followers(status.account_id))),
        Visibility::Unlisted => out.push(Addressed::kept(Recipient::Public)),
        _ => {}
    }

    if !matches!(status.visibility, Visibility::Direct | Visibility::Limited) {
        out.extend(mentioned_audience(status));
    }

    out
}

pub fn local_uri(
    uri: Option<&str>,
    tag_manager: &crate::app::lib::tag_manager::TagManager,
) -> bool {
    let Some(uri) = uri else { return false };

    let Ok(parsed) = crate::vendor::addressable_uri::Uri::parse(uri.as_bytes()) else {
        return false;
    };

    let Some(host) = parsed.normalized_host() else {
        return false;
    };

    let host = match parsed.port() {
        Some(port) => format!("{host}:{port}"),
        None => host,
    };

    tag_manager.local_domain(Some(&host)) || tag_manager.web_domain(Some(&host))
}

fn local_account_param(
    uri: &str,
    tag_manager: &crate::app::lib::tag_manager::TagManager,
) -> Option<(&'static str, String)> {
    if !local_uri(Some(uri), tag_manager) {
        return None;
    }
    let params = crate::config::route_recognition::recognize_path(uri, "GET")?;
    match params.get("controller").map(String::as_str) {
        Some("accounts") => params
            .get("username")
            .map(|value| ("username", value.to_lowercase()))
            .or_else(|| params.get("id").map(|value| ("id", value.clone()))),
        Some("instance_actors") => {
            Some(("id", crate::models::account::INSTANCE_ACTOR_ID.to_string()))
        }
        _ => None,
    }
}

pub async fn uris_to_local_account_ids(
    pool: &PgPool,
    uris: &[String],
    tag_manager: &crate::app::lib::tag_manager::TagManager,
) -> AppResult<Vec<i64>> {
    let mut usernames = Vec::new();
    let mut ids: Vec<i64> = Vec::new();
    for uri in uris {
        match local_account_param(uri, tag_manager) {
            Some(("username", value)) => usernames.push(value),
            Some(("id", value)) => {
                if let Ok(id) = value.parse() {
                    ids.push(id);
                }
            }
            _ => {}
        }
    }
    Ok(sqlx::query_scalar(
        "SELECT id FROM accounts \
         WHERE domain IS NULL AND (lower(username) = ANY($1) OR id = ANY($2))",
    )
    .bind(&usernames)
    .bind(&ids)
    .fetch_all(pool)
    .await?)
}

fn legacy_local_id(uri: &str, expected_type: &str, local_domain: &str) -> Option<i64> {
    if !uri.starts_with(&format!("tag:{local_domain}")) {
        return None;
    }
    let marker = "objectId=";
    let start = uri.find(marker)? + marker.len();
    let rest = &uri[start..];
    let (id, kind) = rest.split_once(":objectType=")?;
    (kind == expected_type).then(|| id.parse().ok()).flatten()
}

pub async fn uri_to_actor_id(
    pool: &PgPool,
    uri: Option<&str>,
    tag_manager: &crate::app::lib::tag_manager::TagManager,
) -> AppResult<Option<i64>> {
    let Some(uri) = uri else { return Ok(None) };
    if local_uri(Some(uri), tag_manager) {
        return Ok(
            uris_to_local_account_ids(pool, &[uri.to_owned()], tag_manager)
                .await?
                .into_iter()
                .next(),
        );
    }
    if let Some(id) = legacy_local_id(uri, "Account", &tag_manager.local_domain) {
        return crate::models::account::find_id(pool, id).await;
    }
    Ok(sqlx::query_scalar("SELECT id FROM accounts WHERE uri = $1")
        .bind(uri.split('#').next().unwrap_or(uri))
        .fetch_optional(pool)
        .await?)
}

pub async fn uri_to_status_id(
    pool: &PgPool,
    uri: Option<&str>,
    tag_manager: &crate::app::lib::tag_manager::TagManager,
) -> AppResult<Option<i64>> {
    let Some(uri) = uri else { return Ok(None) };
    if tag_manager.local_url(uri) {
        let Some(params) = crate::config::route_recognition::recognize_path(uri, "GET") else {
            return Ok(None);
        };
        if params.get("action").map(String::as_str) != Some("show")
            || params.get("controller").map(String::as_str) != Some("statuses")
        {
            return Ok(None);
        }
        let Some(id) = params.get("id").and_then(|id| id.parse::<i64>().ok()) else {
            return Ok(None);
        };
        return Ok(sqlx::query_scalar(
            "SELECT id FROM statuses WHERE deleted_at IS NULL AND id = $1",
        )
        .bind(id)
        .fetch_optional(pool)
        .await?);
    }
    if let Some(id) = legacy_local_id(uri, "Status", &tag_manager.local_domain) {
        return Ok(sqlx::query_scalar(
            "SELECT id FROM statuses WHERE deleted_at IS NULL AND id = $1",
        )
        .bind(id)
        .fetch_optional(pool)
        .await?);
    }
    Ok(sqlx::query_scalar(
        "SELECT id FROM statuses WHERE deleted_at IS NULL AND uri = $1 ORDER BY id DESC LIMIT 1",
    )
    .bind(uri.split('#').next().unwrap_or(uri))
    .fetch_optional(pool)
    .await?)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ObjectType {
    Person,
    #[default]
    Note,
    Comment,
    Activity,
    Conversation,
    Emoji,
    Flag,
    FeaturedCollection,
    FeaturedItem,
}

impl ObjectType {
    fn is_status(self) -> bool {
        matches!(self, Self::Note | Self::Comment | Self::Activity)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AccountRef {
    pub id: i64,
    pub username: String,
    pub local: bool,
    pub instance_actor: bool,

    pub numeric_ap_id: bool,

    pub uri: Option<String>,

    pub url: Option<String>,

    pub followers_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ConversationRef {
    pub parent_account_id: Option<i64>,
    pub parent_status_id: Option<i64>,

    pub uri: Option<String>,
}

impl ConversationRef {
    fn to_param(&self) -> Option<String> {
        Some(format!(
            "{}-{}",
            self.parent_account_id?, self.parent_status_id?
        ))
    }

    fn local(&self) -> bool {
        self.uri.is_none()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusRef {
    pub id: i64,
    pub account: AccountRef,
    pub local: bool,
    pub reblog: bool,
    pub object_type: ObjectType,
    pub uri: Option<String>,
    pub url: Option<String>,
    pub conversation: Option<ConversationRef>,
}

impl Default for StatusRef {
    fn default() -> Self {
        Self {
            id: 0,
            account: AccountRef::default(),
            local: true,
            reblog: false,
            object_type: ObjectType::Note,
            uri: None,
            url: None,
            conversation: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuoteRef {
    pub id: i64,

    pub quoted_account: Option<AccountRef>,
    pub quoted_account_id: Option<i64>,
    pub approval_uri: Option<String>,
    pub accepted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Account(AccountRef),
    Status(StatusRef),
    Conversation(ConversationRef),

    Emoji {
        id: i64,
        local: bool,
        uri: Option<String>,
    },

    Flag {
        uri: Option<String>,
    },
    FeaturedCollection {
        id: i64,
        account_id: i64,
        local: bool,
        uri: Option<String>,
        url: Option<String>,
    },
    FeaturedItem {
        id: i64,
        collection_account_id: i64,
        local: bool,
        uri: Option<String>,
    },

    Unroutable {
        local: bool,
        uri: Option<String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepliesPage {
    None,

    MinId(i64),

    OnlyOtherAccounts,
}

impl RepliesPage {
    fn query(self) -> String {
        match self {
            RepliesPage::None => String::new(),
            RepliesPage::MinId(id) => format!("?min_id={id}&page=true"),
            RepliesPage::OnlyOtherAccounts => "?only_other_accounts=true&page=true".to_owned(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UriError {
    ArgumentError,

    UrlGenerationError,
}

#[derive(Debug, Clone)]
pub struct Uris {
    routes: Routes,
}

impl Uris {
    pub fn new(routes: Routes) -> Self {
        Self { routes }
    }

    pub fn uri_for(&self, target: &Target) -> Option<String> {
        match target {
            Target::Account(account) => {
                if !account.local {
                    return account.uri.clone();
                }
                if account.instance_actor {
                    Some(self.routes.instance_actor_url())
                } else if account.numeric_ap_id {
                    Some(self.routes.ap_account_url(account.id))
                } else {
                    Some(self.routes.account_url(&account.username))
                }
            }
            Target::Status(status) => {
                if !status.local {
                    return status.uri.clone();
                }
                Some(self.local_status_uri(status))
            }
            Target::Conversation(conversation) => {
                if !conversation.local() {
                    return conversation.uri.clone();
                }
                self.routes.context_url(&conversation.to_param()?)
            }
            Target::Emoji { id, local, uri } => {
                if !local {
                    return uri.clone();
                }
                Some(self.routes.emoji_url(*id))
            }
            Target::Flag { uri } => uri.clone(),
            Target::FeaturedCollection {
                id,
                account_id,
                local,
                uri,
                ..
            } => {
                if !local {
                    return uri.clone();
                }
                Some(self.routes.ap_account_collection_url(*account_id, *id))
            }
            Target::FeaturedItem {
                id,
                collection_account_id,
                local,
                uri,
            } => {
                if !local {
                    return uri.clone();
                }
                Some(
                    self.routes
                        .ap_account_collection_item_url(*collection_account_id, *id),
                )
            }
            Target::Unroutable { local, uri } => {
                if !local {
                    return uri.clone();
                }
                None
            }
        }
    }

    fn local_status_uri(&self, status: &StatusRef) -> String {
        if status.account.numeric_ap_id {
            if status.reblog {
                self.routes
                    .activity_ap_account_status_url(status.account.id, status.id)
            } else {
                self.routes
                    .ap_account_status_url(status.account.id, status.id)
            }
        } else if status.reblog {
            self.routes
                .activity_account_status_url(&status.account.username, status.id)
        } else {
            self.routes
                .account_status_url(&status.account.username, status.id)
        }
    }

    pub fn url_for(&self, target: &Target) -> Option<String> {
        if let Some((local, url)) = remote_url_short_circuit(target) {
            if !local {
                return if unsupported_uri_scheme(url.as_deref()) {
                    None
                } else {
                    url
                };
            }
        }

        match target {
            Target::Account(account) => {
                if account.instance_actor {
                    Some(self.routes.about_more_url_instance_actor())
                } else {
                    self.routes.short_account_url(&account.username)
                }
            }
            Target::Status(status) => {
                if status.reblog {
                    Some(
                        self.routes
                            .activity_account_status_url(&status.account.username, status.id),
                    )
                } else {
                    self.routes
                        .short_account_status_url(&status.account.username, status.id)
                }
            }
            Target::Flag { uri } => uri.clone(),
            Target::FeaturedCollection { id, .. } => Some(self.routes.collection_url(*id)),

            Target::Conversation(_)
            | Target::Emoji { .. }
            | Target::FeaturedItem { .. }
            | Target::Unroutable { .. } => None,
        }
    }

    pub fn key_uri_for(&self, target: &Target) -> String {
        format!("{}#main-key", self.uri_for(target).unwrap_or_default())
    }

    pub fn uri_for_username(&self, username: &str) -> String {
        self.routes.account_url(username)
    }

    pub fn uri_for_account_id(&self, id: i64) -> String {
        self.routes.ap_account_url(id)
    }

    pub fn activity_uri_for(&self, status: &StatusRef) -> Result<String, UriError> {
        self.require_local_status(status)?;
        Ok(if status.account.numeric_ap_id {
            self.routes
                .activity_ap_account_status_url(status.account.id, status.id)
        } else {
            self.routes
                .activity_account_status_url(&status.account.username, status.id)
        })
    }

    pub fn context_uri_for(&self, status: &StatusRef) -> Result<Option<String>, UriError> {
        self.require_local_status(status)?;
        let Some(conversation) = &status.conversation else {
            return Ok(None);
        };
        Ok(conversation
            .to_param()
            .and_then(|param| self.routes.items_context_url(&param)))
    }

    pub fn replies_uri_for(
        &self,
        status: &StatusRef,
        page: RepliesPage,
    ) -> Result<String, UriError> {
        self.require_local_status(status)?;
        let base = if status.account.numeric_ap_id {
            self.routes
                .ap_account_status_replies_url(status.account.id, status.id)
        } else {
            self.routes
                .account_status_replies_url(&status.account.username, status.id)
        };
        Ok(format!("{base}{}", page.query()))
    }

    pub fn likes_uri_for(&self, status: &StatusRef) -> Result<String, UriError> {
        self.require_local_status(status)?;
        Ok(if status.account.numeric_ap_id {
            self.routes
                .ap_account_status_likes_url(status.account.id, status.id)
        } else {
            self.routes
                .account_status_likes_url(&status.account.username, status.id)
        })
    }

    pub fn shares_uri_for(&self, status: &StatusRef) -> Result<String, UriError> {
        self.require_local_status(status)?;
        Ok(if status.account.numeric_ap_id {
            self.routes
                .ap_account_status_shares_url(status.account.id, status.id)
        } else {
            self.routes
                .account_status_shares_url(&status.account.username, status.id)
        })
    }

    pub fn following_uri_for(&self, account: &AccountRef) -> Result<String, UriError> {
        require_local(account)?;
        Ok(if account.numeric_ap_id {
            self.routes.ap_account_following_index_url(account.id)
        } else {
            self.routes.account_following_index_url(&account.username)
        })
    }

    pub fn followers_uri_for(&self, account: &AccountRef) -> Result<Option<String>, UriError> {
        if !account.local {
            return Ok(account.followers_url.clone().filter(|url| !is_blank(url)));
        }
        Ok(Some(if account.numeric_ap_id {
            self.routes.ap_account_followers_url(account.id)
        } else {
            self.routes.account_followers_url(&account.username)
        }))
    }

    pub fn collection_uri_for(&self, account: &AccountRef, id: &str) -> Result<String, UriError> {
        require_local(account)?;
        let built = if account.numeric_ap_id {
            self.routes.ap_account_actor_collection_url(account.id, id)
        } else {
            self.routes
                .account_actor_collection_url(&account.username, id)
        };
        built.ok_or(UriError::UrlGenerationError)
    }

    pub fn inbox_uri_for(&self, account: &AccountRef) -> Result<String, UriError> {
        require_local(account)?;
        Ok(if account.instance_actor {
            self.routes.instance_actor_inbox_url()
        } else if account.numeric_ap_id {
            self.routes.ap_account_inbox_url(account.id)
        } else {
            self.routes.account_inbox_url(&account.username)
        })
    }

    pub fn outbox_uri_for(&self, account: &AccountRef) -> Result<String, UriError> {
        require_local(account)?;
        Ok(if account.instance_actor {
            self.routes.instance_actor_outbox_url()
        } else if account.numeric_ap_id {
            self.routes.ap_account_outbox_url(account.id)
        } else {
            self.routes.account_outbox_url(&account.username)
        })
    }

    pub fn approval_uri_for(&self, quote: &QuoteRef, check_approval: bool) -> Option<String> {
        let Some(account) = &quote.quoted_account else {
            return quote.approval_uri.clone();
        };
        if !account.local {
            return quote.approval_uri.clone();
        }
        if check_approval && !quote.accepted {
            return None;
        }
        Some(if account.numeric_ap_id {
            self.routes
                .ap_account_quote_authorization_url(quote.quoted_account_id?, quote.id)
        } else {
            self.routes
                .account_quote_authorization_url(&account.username, quote.id)
        })
    }

    pub fn audience_uris(
        &self,
        addressed: &[Addressed],
        account: impl Fn(i64) -> Option<AccountRef>,
    ) -> Vec<Option<String>> {
        addressed
            .iter()
            .filter_map(|entry| {
                let uri = match entry.recipient {
                    Recipient::Public => Some(PUBLIC_COLLECTION.to_owned()),
                    Recipient::Actor(id) => {
                        account(id).and_then(|account| self.uri_for(&Target::Account(account)))
                    }
                    Recipient::Followers(id) => account(id)
                        .and_then(|account| self.followers_uri_for(&account).ok())
                        .flatten(),
                };

                if uri.is_none() && entry.compactable {
                    None
                } else {
                    Some(uri)
                }
            })
            .collect()
    }

    fn require_local_status(&self, status: &StatusRef) -> Result<(), UriError> {
        if status.object_type.is_status() && status.local {
            Ok(())
        } else {
            Err(UriError::ArgumentError)
        }
    }
}

fn require_local(account: &AccountRef) -> Result<(), UriError> {
    if account.local {
        Ok(())
    } else {
        Err(UriError::ArgumentError)
    }
}

fn remote_url_short_circuit(target: &Target) -> Option<(bool, Option<String>)> {
    match target {
        Target::Account(account) => Some((account.local, account.url.clone())),
        Target::Status(status) => Some((status.local, status.url.clone())),
        Target::FeaturedCollection { local, url, .. } => Some((*local, url.clone())),

        Target::Unroutable { .. } => None,
        _ => None,
    }
}

use crate::app::lib::ostatus::tag_manager::OStatusTagManager;
use crate::app::lib::status_finder;
use crate::config::route_recognition;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LocalAccountKey {
    Username(String),

    Id(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResourceKind {
    Account,
    Status,
    Conversation,
    Collection,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Resolved {
    pub kind: ResourceKind,
    pub id: i64,
}

pub fn local_account_key(
    uri: &str,
    tag_manager: &crate::app::lib::tag_manager::TagManager,
) -> Option<LocalAccountKey> {
    if !local_uri(Some(uri), tag_manager) {
        return None;
    }
    let params = route_recognition::recognize_path(uri, "GET")?;
    match params.get("controller").map(String::as_str) {
        Some("accounts") => match params.get("username") {
            Some(username) => Some(LocalAccountKey::Username(username.clone())),
            None => params.get("id").cloned().map(LocalAccountKey::Id),
        },
        Some("instance_actors") => Some(LocalAccountKey::Id("-99".to_owned())),
        _ => None,
    }
}

pub async fn uris_to_local_accounts(
    pool: &PgPool,
    uris: &[&str],
    tag_manager: &crate::app::lib::tag_manager::TagManager,
) -> AppResult<Vec<i64>> {
    let mut usernames: Vec<String> = Vec::new();
    let mut ids: Vec<i64> = Vec::new();

    for uri in uris {
        match local_account_key(uri, tag_manager) {
            Some(LocalAccountKey::Username(username)) => {
                usernames.push(crate::vendor::ruby_string::downcase(&username));
            }
            Some(LocalAccountKey::Id(id)) => {
                if let Ok(id) = id.parse::<i64>() {
                    ids.push(id);
                }
            }
            None => {}
        }
    }

    Ok(sqlx::query_scalar::<_, i64>(
        "SELECT id FROM accounts \
         WHERE domain IS NULL AND (lower(username) = ANY($1) OR id = ANY($2)) \
         ORDER BY id",
    )
    .bind(&usernames)
    .bind(&ids)
    .fetch_all(pool)
    .await?)
}

pub async fn uri_to_local_collection(pool: &PgPool, uri: &str) -> AppResult<Option<i64>> {
    let Some(params) = route_recognition::recognize_path(uri, "GET") else {
        return Ok(None);
    };
    if params.get("controller").map(String::as_str) != Some("collections") {
        return Ok(None);
    }
    let Some(id) = params.get("id").and_then(|id| id.parse::<i64>().ok()) else {
        return Ok(None);
    };
    Ok(
        sqlx::query_scalar::<_, i64>("SELECT id FROM collections WHERE id = $1")
            .bind(id)
            .fetch_optional(pool)
            .await?,
    )
}

pub async fn uri_to_local_conversation(pool: &PgPool, uri: &str) -> AppResult<Option<i64>> {
    let Some(params) = route_recognition::recognize_path(uri, "GET") else {
        return Ok(None);
    };
    if params.get("controller").map(String::as_str) != Some("activitypub/contexts") {
        return Ok(None);
    }
    let Some(id) = params.get("id") else {
        return Ok(None);
    };
    let mut fields = id.split('-');
    let account_id = fields.next().and_then(|field| field.parse::<i64>().ok());
    let conversation_id = fields.next().and_then(|field| field.parse::<i64>().ok());
    let (Some(account_id), Some(conversation_id)) = (account_id, conversation_id) else {
        return Ok(None);
    };
    Ok(sqlx::query_scalar::<_, i64>(
        "SELECT id FROM conversations WHERE parent_account_id = $1 AND id = $2",
    )
    .bind(account_id)
    .bind(conversation_id)
    .fetch_optional(pool)
    .await?)
}

pub async fn uri_to_resource(
    pool: &PgPool,
    uri: Option<&str>,
    kind: ResourceKind,
    tag_manager: &crate::app::lib::tag_manager::TagManager,
    ostatus: &OStatusTagManager,
) -> AppResult<Option<Resolved>> {
    let Some(uri) = uri else { return Ok(None) };
    let resolved = |id: Option<i64>| id.map(|id| Resolved { kind, id });

    if local_uri(Some(uri), tag_manager) {
        return match kind {
            ResourceKind::Account => Ok(resolved(
                uris_to_local_accounts(pool, &[uri], tag_manager)
                    .await?
                    .first()
                    .copied(),
            )),
            ResourceKind::Conversation => Ok(resolved(uri_to_local_conversation(pool, uri).await?)),
            ResourceKind::Collection => Ok(resolved(uri_to_local_collection(pool, uri).await?)),

            ResourceKind::Status => {
                let Ok(id) = status_finder::status_id(uri, tag_manager) else {
                    return Ok(None);
                };
                let Ok(id) = id.parse::<i64>() else {
                    return Ok(None);
                };
                Ok(resolved(
                    sqlx::query_scalar::<_, i64>(
                        "SELECT id FROM statuses WHERE deleted_at IS NULL AND id = $1",
                    )
                    .bind(id)
                    .fetch_optional(pool)
                    .await?,
                ))
            }
        };
    }

    if ostatus.is_local_id(uri) {
        let Some(id) = ostatus
            .unique_tag_to_local_id(uri, kind.class_name())
            .and_then(|id| id.parse::<i64>().ok())
        else {
            return Ok(None);
        };
        return Ok(resolved(find_by_id(pool, kind, id).await?));
    }

    let without_fragment = uri.split('#').next().unwrap_or_default();
    if without_fragment.is_empty() {
        return Ok(None);
    }
    Ok(resolved(find_by_uri(pool, kind, without_fragment).await?))
}

pub async fn uri_to_actor(
    pool: &PgPool,
    uri: Option<&str>,
    tag_manager: &crate::app::lib::tag_manager::TagManager,
    ostatus: &OStatusTagManager,
) -> AppResult<Option<Resolved>> {
    uri_to_resource(pool, uri, ResourceKind::Account, tag_manager, ostatus).await
}

impl ResourceKind {
    fn class_name(self) -> &'static str {
        match self {
            ResourceKind::Account => "Account",
            ResourceKind::Status => "Status",
            ResourceKind::Conversation => "Conversation",
            ResourceKind::Collection => "Collection",
        }
    }

    fn table(self) -> &'static str {
        match self {
            ResourceKind::Account => "accounts",
            ResourceKind::Status => "statuses",
            ResourceKind::Conversation => "conversations",
            ResourceKind::Collection => "collections",
        }
    }
}

async fn find_by_id(pool: &PgPool, kind: ResourceKind, id: i64) -> AppResult<Option<i64>> {
    Ok(sqlx::query_scalar::<_, i64>(sqlx::AssertSqlSafe(format!(
        "SELECT id FROM {} WHERE id = $1",
        kind.table()
    )))
    .bind(id)
    .fetch_optional(pool)
    .await?)
}

async fn find_by_uri(pool: &PgPool, kind: ResourceKind, uri: &str) -> AppResult<Option<i64>> {
    Ok(sqlx::query_scalar::<_, i64>(sqlx::AssertSqlSafe(format!(
        "SELECT id FROM {} WHERE uri = $1",
        kind.table()
    )))
    .bind(uri)
    .fetch_optional(pool)
    .await?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account(id: i64, group: bool) -> AudienceAccount {
        AudienceAccount { id, group }
    }

    fn recipients(addressed: &[Addressed]) -> Vec<Recipient> {
        addressed.iter().map(|entry| entry.recipient).collect()
    }

    fn status<'a>(
        visibility: Visibility,
        silenced: bool,
        mentions: &'a [AudienceAccount],
        followers: &'a [AudienceAccount],
        requesters: &'a [AudienceAccount],
    ) -> StatusAudience<'a> {
        StatusAudience {
            visibility,
            account_id: 1,
            account_silenced: silenced,
            reblog_account_id: None,
            mentions,
            silenced_followers: followers,
            follow_requesters: requesters,
        }
    }

    #[test]
    fn public_collection_accepts_three_spellings_only() {
        assert!(public_collection(Some(PUBLIC_COLLECTION)));
        assert!(public_collection(Some("as:Public")));
        assert!(public_collection(Some("Public")));

        assert!(!public_collection(Some("public")));
        assert!(!public_collection(Some("AS:PUBLIC")));
        assert!(!public_collection(None));
    }

    #[test]
    fn public_goes_to_the_collection_and_cc_the_followers() {
        let mentions = [account(11, false)];
        let subject = status(Visibility::Public, false, &mentions, &[], &[]);

        assert_eq!(recipients(&to(&subject)), [Recipient::Public]);
        assert_eq!(
            recipients(&cc(&subject)),
            [Recipient::Followers(1), Recipient::Actor(11)]
        );
    }

    #[test]
    fn unlisted_inverts_the_two_collections() {
        let subject = status(Visibility::Unlisted, false, &[], &[], &[]);

        assert_eq!(recipients(&to(&subject)), [Recipient::Followers(1)]);
        assert_eq!(recipients(&cc(&subject)), [Recipient::Public]);
    }

    #[test]
    fn private_reaches_only_followers_and_mentions() {
        let mentions = [account(11, false)];
        let subject = status(Visibility::Private, false, &mentions, &[], &[]);

        assert_eq!(recipients(&to(&subject)), [Recipient::Followers(1)]);
        assert_eq!(recipients(&cc(&subject)), [Recipient::Actor(11)]);
        assert!(!recipients(&cc(&subject)).contains(&Recipient::Public));
    }

    #[test]
    fn direct_has_no_cc() {
        let mentions = [account(11, false)];
        let subject = status(Visibility::Direct, false, &mentions, &[], &[]);

        assert_eq!(recipients(&to(&subject)), [Recipient::Actor(11)]);
        assert!(cc(&subject).is_empty());
    }

    #[test]
    fn silencing_narrows_the_mentioned_audience() {
        let mentions = [account(11, false), account(12, false)];
        let followers = [account(11, false)];

        let open = status(Visibility::Direct, false, &mentions, &followers, &[]);
        let silenced = status(Visibility::Direct, true, &mentions, &followers, &[]);

        assert_eq!(
            recipients(&to(&open)),
            [Recipient::Actor(11), Recipient::Actor(12)]
        );
        assert_eq!(recipients(&to(&silenced)), [Recipient::Actor(11)]);
    }

    #[test]
    fn follow_requesters_are_reached_by_a_silenced_author() {
        let mentions = [account(11, false), account(12, false)];
        let followers = [account(11, false)];
        let requesters = [account(12, false)];

        let silenced = status(Visibility::Direct, true, &mentions, &followers, &requesters);

        assert_eq!(
            recipients(&to(&silenced)),
            [Recipient::Actor(11), Recipient::Actor(12)]
        );
    }

    #[test]
    fn both_the_local_and_web_domains_are_recognised() {
        let split =
            crate::app::lib::tag_manager::TagManager::new("example.com", "social.example.com");

        assert!(local_uri(Some("https://example.com/users/a"), &split));
        assert!(local_uri(
            Some("https://social.example.com/users/a"),
            &split
        ));
        assert!(!local_uri(Some("https://other.example/users/a"), &split));
    }

    #[test]
    fn the_host_is_normalized_before_comparison() {
        let manager = crate::app::lib::tag_manager::TagManager::new("example.com", "example.com");

        assert!(local_uri(Some("https://EXAMPLE.COM/users/a"), &manager));
        assert!(local_uri(Some("https://example.com./users/a"), &manager));
        assert!(local_uri(Some("https://example%2Ecom/users/a"), &manager));

        assert!(!local_uri(
            Some("https://example.com:8080/users/a"),
            &manager
        ));
    }

    #[test]
    fn a_group_mention_adds_its_followers_collection() {
        let mentions = [account(12, true)];
        let subject = status(Visibility::Direct, false, &mentions, &[], &[]);

        assert_eq!(
            recipients(&to(&subject)),
            [Recipient::Actor(12), Recipient::Followers(12)]
        );
    }

    #[test]
    fn only_the_mention_derived_positions_are_compacted() {
        let mentions = [account(11, true)];

        let private = status(Visibility::Private, false, &mentions, &[], &[]);
        assert_eq!(
            to(&private),
            [Addressed::kept(Recipient::Followers(1))],
            "an unlisted/private `to` is a bare push, so a nil followers URI stays"
        );
        assert_eq!(
            cc(&private),
            [
                Addressed::compactable(Recipient::Actor(11)),
                Addressed::compactable(Recipient::Followers(11)),
            ]
        );

        let mut public = status(Visibility::Public, false, &mentions, &[], &[]);
        public.reblog_account_id = Some(2);
        assert_eq!(
            cc(&public),
            [
                Addressed::kept(Recipient::Actor(2)),
                Addressed::kept(Recipient::Followers(1)),
                Addressed::compactable(Recipient::Actor(11)),
                Addressed::compactable(Recipient::Followers(11)),
            ]
        );

        let direct = status(Visibility::Direct, false, &mentions, &[], &[]);
        assert_eq!(
            to(&direct),
            [
                Addressed::compactable(Recipient::Actor(11)),
                Addressed::compactable(Recipient::Followers(11)),
            ]
        );
    }

    #[test]
    fn audience_uris_drops_only_the_compactable_nils() {
        let uris = Uris::new(Routes::new("example.com", true));

        let unnamed = AccountRef {
            id: 11,
            username: "ghost".to_owned(),
            local: false,
            ..AccountRef::default()
        };
        let lookup = |id: i64| (id == 11).then(|| unnamed.clone());

        assert_eq!(
            uris.audience_uris(&[Addressed::compactable(Recipient::Actor(11))], lookup),
            Vec::<Option<String>>::new()
        );
        assert_eq!(
            uris.audience_uris(&[Addressed::kept(Recipient::Followers(11))], lookup),
            vec![None]
        );
        assert_eq!(
            uris.audience_uris(&[Addressed::kept(Recipient::Public)], lookup),
            vec![Some(PUBLIC_COLLECTION.to_owned())]
        );
    }

    #[test]
    fn a_reblog_credits_the_original_author_first() {
        let mut subject = status(Visibility::Public, false, &[], &[], &[]);
        subject.reblog_account_id = Some(2);

        assert_eq!(
            recipients(&cc(&subject)),
            [Recipient::Actor(2), Recipient::Followers(1)]
        );
    }
}
