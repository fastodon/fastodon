pub const INSTANCE_ACTOR_ID: i64 = -99;

pub const USERNAME_LENGTH_LIMIT: usize = 30;
pub const DISPLAY_NAME_LENGTH_LIMIT: usize = 40;
pub const NOTE_LENGTH_LIMIT: usize = 500;

pub const USERNAME_LENGTH_HARD_LIMIT: usize = 2048;
pub const DISPLAY_NAME_LENGTH_HARD_LIMIT: usize = 2048;
pub const NOTE_LENGTH_HARD_LIMIT: usize = 20_480;

pub const DEFAULT_FIELDS_SIZE: usize = 4;
pub const ALSO_KNOWN_AS_HARD_LIMIT: usize = 256;
pub const ATTRIBUTION_DOMAINS_HARD_LIMIT: usize = 256;

pub const ATTRIBUTION_DOMAINS_LIMIT: usize = 100;

pub const STALE_THRESHOLD: i64 = 86_400;
pub const BACKGROUND_REFRESH_INTERVAL: i64 = 604_800;

pub const AUTOMATED_ACTOR_TYPES: [&str; 2] = ["Application", "Service"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SuspensionOrigin {
    Local,
    Remote,
}

impl SuspensionOrigin {
    pub fn as_i32(self) -> i32 {
        match self {
            Self::Local => 0,
            Self::Remote => 1,
        }
    }

    pub fn from_i32(value: i32) -> Option<Self> {
        match value {
            0 => Some(Self::Local),
            1 => Some(Self::Remote),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Account {
    pub id: Option<i64>,
    pub username: String,
    pub domain: Option<String>,
    pub actor_type: Option<String>,
    pub moved_to_account_id: Option<i64>,
    pub requested_deletion_at: Option<i64>,
    pub suspended_at: Option<i64>,
    pub suspension_origin: Option<SuspensionOrigin>,
    pub silenced_at: Option<i64>,
    pub sensitized_at: Option<i64>,
    pub last_webfingered_at: Option<i64>,
    pub has_deletion_request: bool,
    pub hide_collections: bool,
    pub trendable: Option<bool>,
    pub memorial: bool,
    pub discoverable: bool,
    pub note: String,
    pub attribution_domains: Vec<String>,
}

impl Account {
    pub fn new(username: impl Into<String>) -> Self {
        Self {
            username: username.into(),
            ..Self::default()
        }
    }

    pub fn is_local(&self) -> bool {
        self.domain.is_none()
    }

    pub fn is_remote(&self) -> bool {
        self.domain.is_some()
    }

    pub fn is_moved(&self) -> bool {
        self.moved_to_account_id.is_some()
    }

    pub fn is_bot(&self) -> bool {
        self.actor_type
            .as_deref()
            .is_some_and(|actor_type| AUTOMATED_ACTOR_TYPES.contains(&actor_type))
    }

    pub fn is_instance_actor(&self) -> bool {
        self.id == Some(INSTANCE_ACTOR_ID)
    }

    pub fn is_actor_type_application(&self) -> bool {
        self.actor_type.as_deref() == Some("Application")
    }

    pub fn is_group(&self) -> bool {
        self.actor_type.as_deref() == Some("Group")
    }

    pub fn acct(&self) -> String {
        match &self.domain {
            Some(domain) => format!("{}@{domain}", self.username),
            None => self.username.clone(),
        }
    }

    pub fn pretty_acct(&self) -> String {
        if self.invalidated_username() {
            return format!("{}@handle.invalid", self.id.unwrap_or_default());
        }
        match &self.domain {
            Some(domain) => format!(
                "{}@{}",
                self.username,
                crate::vendor::idna2003::to_unicode(domain)
            ),
            None => self.username.clone(),
        }
    }

    pub fn pretty_username(&self) -> String {
        if self.invalidated_username() {
            return self.id.unwrap_or_default().to_string();
        }
        self.username.clone()
    }

    pub fn local_username_and_domain(&self, local_domain: &str) -> String {
        format!("{}@{local_domain}", self.username)
    }

    pub fn to_webfinger_s(&self, local_domain: &str) -> String {
        format!("acct:{}", self.local_username_and_domain(local_domain))
    }

    pub fn is_suspended(&self) -> bool {
        self.suspended_at.is_some() && !self.is_instance_actor()
    }

    pub fn is_deleted(&self) -> bool {
        self.requested_deletion_at.is_some() && !self.is_instance_actor()
    }

    pub fn is_unavailable(&self) -> bool {
        self.is_deleted() || self.is_suspended()
    }

    pub fn suspension_origin_local(&self) -> bool {
        self.suspension_origin == Some(SuspensionOrigin::Local)
    }

    pub fn suspension_origin_remote(&self) -> bool {
        self.suspension_origin == Some(SuspensionOrigin::Remote)
    }

    pub fn is_suspended_locally(&self) -> bool {
        self.is_suspended() && self.suspension_origin_local()
    }

    pub fn is_suspended_permanently(&self) -> bool {
        self.is_suspended() && !self.has_deletion_request
    }

    pub fn is_suspended_temporarily(&self) -> bool {
        self.is_suspended() && self.has_deletion_request
    }

    pub fn is_permanently_unavailable(&self) -> bool {
        self.is_unavailable() && !self.has_deletion_request
    }

    pub fn is_silenced(&self) -> bool {
        self.silenced_at.is_some()
    }

    pub fn is_sensitized(&self) -> bool {
        self.sensitized_at.is_some()
    }

    pub fn is_trendable(&self, trendable_by_default: bool) -> bool {
        self.trendable.unwrap_or(trendable_by_default)
    }

    pub fn is_possibly_stale(&self, now: i64) -> bool {
        self.invalidated_username()
            || self
                .last_webfingered_at
                .is_none_or(|at| at <= now - STALE_THRESHOLD)
    }

    pub fn needs_background_refresh(&self, now: i64) -> Option<bool> {
        if self.is_local() {
            return Some(false);
        }

        if self.invalidated_username()
            || self
                .last_webfingered_at
                .is_none_or(|at| at <= now - BACKGROUND_REFRESH_INTERVAL)
        {
            return Some(true);
        }

        None
    }

    pub fn invalidated_username(&self) -> bool {
        self.username.starts_with("! ")
    }

    pub fn set_bot(&mut self, value: Option<&str>) {
        let truthy = crate::vendor::active_model::truthy(value);
        self.actor_type = Some(if truthy { "Service" } else { "Person" }.to_owned());
    }

    pub fn searchable_text(&self) -> Option<String> {
        self.discoverable.then(|| {
            crate::app::lib::plain_text_formatter::to_plain_text(&self.note, self.is_local())
        })
    }

    pub fn can_be_attributed_from(&self, domain: &str) -> bool {
        let variants = crate::models::domain_block::domain_variants(domain);
        self.attribution_domains
            .iter()
            .any(|d| variants.contains(d))
    }

    pub fn searchable_properties(&self, any_field_verified: bool) -> Vec<&'static str> {
        let mut properties = Vec::new();
        if self.is_bot() {
            properties.push("bot");
        }
        if any_field_verified {
            properties.push("verified");
        }
        if self.discoverable {
            properties.push("discoverable");
        }
        properties
    }
}

pub fn generate_query_for_search(terms: &str) -> String {
    let sanitized: String = terms
        .chars()
        .map(|character| match character {
            '\'' | '?' | '\\' | ':' | '‘' | '’' => ' ',
            other => other,
        })
        .collect();
    format!("' {sanitized} ':*")
}

const SEARCH_RANKS: &str = "(
  setweight(to_tsvector('simple', accounts.display_name), 'A') ||
  setweight(to_tsvector('simple', accounts.username), 'B') ||
  setweight(to_tsvector('simple', coalesce(accounts.domain, '')), 'C')
)";

const SEARCH_BOOST: &str = "(
  (
    (greatest(0, coalesce(s.followers_count, 0)) /
      (greatest(0, coalesce(s.following_count, 0)) + 1.0)) +
    log(greatest(0, coalesce(s.followers_count, 0)) + 2) +
    (case when s.last_status_at is null then 0 else exp(
      -1.0 * ((greatest(0, abs(extract(DAY FROM age(s.last_status_at))) - 30.0)^2) /
      (2.0 * ((-1.0 * 30^2) / (2.0 * ln(0.3)))))
    ) end)
  ) / 3.0
)";

pub async fn search_for(
    pool: &sqlx::PgPool,
    terms: &str,
    limit: i64,
    offset: i64,
) -> Result<Vec<i64>, sqlx::Error> {
    let tsquery = generate_query_for_search(terms);
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT accounts.id FROM accounts \
         LEFT JOIN users ON accounts.id=users.account_id \
         LEFT JOIN account_stats AS s ON accounts.id=s.account_id \
         WHERE to_tsquery('simple',$1) @@ {SEARCH_RANKS} \
           AND accounts.suspended_at IS NULL AND accounts.requested_deletion_at IS NULL \
           AND accounts.moved_to_account_id IS NULL \
           AND (accounts.domain IS NOT NULL OR \
                (users.approved=TRUE AND users.confirmed_at IS NOT NULL)) \
         ORDER BY {SEARCH_BOOST} * \
           ts_rank_cd({SEARCH_RANKS},to_tsquery('simple',$1),32) DESC \
         LIMIT $2 OFFSET $3"
    )))
    .bind(tsquery)
    .bind(limit)
    .bind(offset)
    .fetch_all(pool)
    .await
}

pub async fn advanced_search_for(
    pool: &sqlx::PgPool,
    terms: &str,
    account_id: i64,
    limit: i64,
    following: bool,
    offset: i64,
) -> Result<Vec<i64>, sqlx::Error> {
    let tsquery = generate_query_for_search(terms);
    let sql = if following {
        format!(
            "WITH first_degree AS (
               SELECT target_account_id FROM follows WHERE account_id=$2
               UNION ALL SELECT $2
             )
             SELECT accounts.id FROM accounts
             LEFT OUTER JOIN follows AS f
               ON accounts.id=f.account_id AND f.target_account_id=$2
             LEFT JOIN account_stats AS s ON accounts.id=s.account_id
             WHERE accounts.id IN (SELECT * FROM first_degree)
               AND to_tsquery('simple',$1) @@ {SEARCH_RANKS}
               AND accounts.suspended_at IS NULL AND accounts.requested_deletion_at IS NULL
               AND accounts.moved_to_account_id IS NULL
             GROUP BY accounts.id,s.id
             ORDER BY (count(f.id)+1) * {SEARCH_BOOST} *
               ts_rank_cd({SEARCH_RANKS},to_tsquery('simple',$1),32) DESC
             LIMIT $3 OFFSET $4"
        )
    } else {
        format!(
            "SELECT accounts.id FROM accounts
             LEFT OUTER JOIN follows AS f ON
               (accounts.id=f.account_id AND f.target_account_id=$2) OR
               (accounts.id=f.target_account_id AND f.account_id=$2)
             LEFT JOIN users ON accounts.id=users.account_id
             LEFT JOIN account_stats AS s ON accounts.id=s.account_id
             WHERE to_tsquery('simple',$1) @@ {SEARCH_RANKS}
               AND accounts.suspended_at IS NULL AND accounts.requested_deletion_at IS NULL
               AND accounts.moved_to_account_id IS NULL
               AND (accounts.domain IS NOT NULL OR
                    (users.approved=TRUE AND users.confirmed_at IS NOT NULL))
             GROUP BY accounts.id,s.id
             ORDER BY count(f.id) DESC, {SEARCH_BOOST} *
               ts_rank_cd({SEARCH_RANKS},to_tsquery('simple',$1),32) DESC
             LIMIT $3 OFFSET $4"
        )
    };
    sqlx::query_scalar(sqlx::AssertSqlSafe(&*sql))
        .bind(tsquery)
        .bind(account_id)
        .bind(limit)
        .bind(offset)
        .fetch_all(pool)
        .await
}

pub(crate) const MENTION_RE_SOURCE: &str = "(?<![=/[:word:]])@(((?i-mx:[a-z0-9_]+([.-]+[a-z0-9_]+)*))(?:@[[:word:]ßς۽۾་〇]+([.-]+[[:word:]ßς۽۾་〇]+)*)?)";

/// `MENTION_RE_SOURCE` with Onigmo's Unicode `[:word:]` spelled out, since the regex crate's
/// `[:word:]` is ASCII-only.
pub(crate) fn mention_re_pattern() -> &'static str {
    static PATTERN: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    PATTERN
        .get_or_init(|| MENTION_RE_SOURCE.replace("[:word:]", crate::vendor::posix::word_class()))
}

/// `Account::MENTION_RE`.
pub(crate) static ACCOUNT_MENTION_REGEX: std::sync::LazyLock<fancy_regex::Regex> =
    std::sync::LazyLock::new(|| {
        fancy_regex::Regex::new(mention_re_pattern()).expect("MENTION_RE compiles")
    });

pub mod field;

use crate::app::lib::interaction_policy::InteractionPolicy;
use crate::vendor::ruby_string::is_blank;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeaturePolicy {
    Automatic,
    Manual,
    Unknown,
    Missing,
    Denied,
}

impl FeaturePolicy {
    pub fn name(self) -> &'static str {
        match self {
            Self::Automatic => "automatic",
            Self::Manual => "manual",
            Self::Unknown => "unknown",
            Self::Missing => "missing",
            Self::Denied => "denied",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PolicyKind {
    Automatic,
    Manual,
}

#[derive(Debug, Clone, Copy)]
pub struct FeatureSettings {
    pub is_local: bool,
    pub discoverable: bool,
    pub locked: bool,
    pub feature_approval_policy: i64,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct FeatureRelationship {
    pub is_self: bool,
    pub other_follows_self: bool,
    pub self_follows_other: bool,
}

pub fn feature_policy_for_account(
    settings: FeatureSettings,
    other: Option<FeatureRelationship>,
) -> FeaturePolicy {
    let FeatureSettings {
        is_local,
        discoverable,
        locked,
        feature_approval_policy,
    } = settings;
    let Some(FeatureRelationship {
        is_self,
        other_follows_self,
        self_follows_other,
    }) = other
    else {
        return FeaturePolicy::Denied;
    };
    if is_local && !discoverable {
        return FeaturePolicy::Denied;
    }

    if is_local {
        return if locked && !other_follows_self && !is_self {
            FeaturePolicy::Denied
        } else {
            FeaturePolicy::Automatic
        };
    }

    if is_self {
        return FeaturePolicy::Automatic;
    }
    if feature_approval_policy == 0 {
        return FeaturePolicy::Missing;
    }

    let policy = InteractionPolicy::from_i64(feature_approval_policy);
    let automatic = policy.automatic();

    if automatic.public() {
        return FeaturePolicy::Automatic;
    }
    if automatic.followers() && other_follows_self {
        return FeaturePolicy::Automatic;
    }
    if automatic.following() && self_follows_other {
        return FeaturePolicy::Automatic;
    }

    let manual = policy.manual();

    if manual.public() {
        return FeaturePolicy::Manual;
    }
    if manual.followers() && other_follows_self {
        return FeaturePolicy::Manual;
    }
    if manual.following() && self_follows_other {
        return FeaturePolicy::Manual;
    }

    if automatic.unsupported_policy() || manual.unsupported_policy() {
        return FeaturePolicy::Unknown;
    }

    FeaturePolicy::Denied
}

pub fn feature_policy_as_keys(kind: PolicyKind, settings: FeatureSettings) -> Vec<&'static str> {
    if settings.is_local {
        return local_feature_policy(kind, settings.discoverable, settings.locked);
    }

    let policy = InteractionPolicy::from_i64(settings.feature_approval_policy);
    match kind {
        PolicyKind::Automatic => policy.automatic().as_keys(),
        PolicyKind::Manual => policy.manual().as_keys(),
    }
}

fn local_feature_policy(kind: PolicyKind, discoverable: bool, locked: bool) -> Vec<&'static str> {
    if matches!(kind, PolicyKind::Manual) || !discoverable {
        return Vec::new();
    }
    vec![if locked { "followers" } else { "public" }]
}

pub fn featureable_by(settings: FeatureSettings, other: Option<FeatureRelationship>) -> bool {
    if settings.is_local {
        let other = other.unwrap_or_default();
        return settings.discoverable
            && (!settings.locked || other.other_follows_self || other.is_self);
    }

    matches!(
        feature_policy_for_account(settings, other),
        FeaturePolicy::Automatic | FeaturePolicy::Manual
    )
}

pub fn normalize_attribution_domains(values: &[&str]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();

    for value in values {
        let stripped = crate::vendor::ruby_string::strip(value);
        let stripped = stripped.strip_prefix("http://").unwrap_or(stripped);
        let stripped = stripped.strip_prefix("https://").unwrap_or(stripped);
        let stripped = stripped.strip_prefix("*.").unwrap_or(stripped);

        if is_blank(stripped) {
            continue;
        }

        let candidate = stripped.to_owned();
        if !out.contains(&candidate) {
            out.push(candidate);
        }
    }

    out
}

pub fn matches_lenient_username(username: &str) -> bool {
    let bytes = username.as_bytes();

    if bytes.is_empty() {
        return false;
    }

    let is_word = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let is_separator = |b: u8| b == b'.' || b == b'-';

    let mut index = 0;

    let start = index;
    while index < bytes.len() && is_word(bytes[index]) {
        index += 1;
    }
    if index == start {
        return false;
    }

    while index < bytes.len() {
        let separators = index;
        while index < bytes.len() && is_separator(bytes[index]) {
            index += 1;
        }
        if index == separators {
            return false;
        }

        let words = index;
        while index < bytes.len() && is_word(bytes[index]) {
            index += 1;
        }
        if index == words {
            return false;
        }
    }

    true
}

pub fn matches_strict_username(username: &str) -> bool {
    !username.is_empty()
        && username
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

pub fn is_username_valid(account: &Account) -> bool {
    if is_blank(&account.username) {
        return false;
    }

    if account.is_remote() || account.is_actor_type_application() {
        matches_lenient_username(&account.username)
            && account.username.chars().count() <= USERNAME_LENGTH_HARD_LIMIT
    } else {
        matches_strict_username(&account.username)
            && account.username.chars().count() <= USERNAME_LENGTH_LIMIT
    }
}

use sqlx::PgPool;

use crate::error::{AppError, AppResult};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StatusInteractions {
    pub favourited: bool,
    pub reblogged: bool,
    pub bookmarked: bool,
    pub pinned: bool,
    pub muted: bool,
}

pub async fn status_interactions(
    pool: &PgPool,
    account_id: i64,
    proper_status_id: i64,
    status_id: i64,
    conversation_id: Option<i64>,
) -> AppResult<StatusInteractions> {
    let (favourited, reblogged, bookmarked, pinned, muted) =
        sqlx::query_as::<_, (bool, bool, bool, bool, bool)>(
            "SELECT \
             EXISTS(SELECT 1 FROM favourites WHERE account_id = $1 AND status_id = $2), \
             EXISTS(SELECT 1 FROM statuses \
              WHERE account_id = $1 AND reblog_of_id = $2 AND deleted_at IS NULL), \
             EXISTS(SELECT 1 FROM bookmarks WHERE account_id = $1 AND status_id = $2), \
             EXISTS(SELECT 1 FROM status_pins WHERE account_id = $1 AND status_id = $3), \
             EXISTS(SELECT 1 FROM conversation_mutes \
              WHERE account_id = $1 AND conversation_id = $4)",
        )
        .bind(account_id)
        .bind(proper_status_id)
        .bind(status_id)
        .bind(conversation_id)
        .fetch_one(pool)
        .await?;
    Ok(StatusInteractions {
        favourited,
        reblogged,
        bookmarked,
        pinned,
        muted,
    })
}

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct AccountRow {
    pub id: i64,
    pub username: String,
    pub domain: Option<String>,
    pub display_name: String,
    pub note: String,
    pub uri: String,
    pub url: Option<String>,
    pub actor_type: Option<String>,
    pub id_scheme: Option<i32>,
    pub protocol: i32,
    pub locked: bool,
    pub memorial: bool,
    pub discoverable: Option<bool>,
    pub indexable: bool,
    pub hide_collections: Option<bool>,
    pub trendable: Option<bool>,
    pub moved_to_account_id: Option<i64>,
    pub requested_deletion_at: Option<chrono::NaiveDateTime>,
    pub suspended_at: Option<chrono::NaiveDateTime>,
    pub suspension_origin: Option<i32>,
    pub silenced_at: Option<chrono::NaiveDateTime>,
    pub sensitized_at: Option<chrono::NaiveDateTime>,
    pub last_webfingered_at: Option<chrono::NaiveDateTime>,
    pub attribution_domains: Option<Vec<String>>,
    pub also_known_as: Option<Vec<String>>,
    pub inbox_url: String,
    pub shared_inbox_url: String,
    pub outbox_url: String,
    pub followers_url: String,
    pub following_url: String,
    pub featured_collection_url: Option<String>,
    pub collections_url: Option<String>,
    pub public_key: String,
    #[sqlx(default)]
    pub private_key: Option<String>,
    pub feature_approval_policy: i32,
    pub fields: Option<serde_json::Value>,
    pub created_at: chrono::NaiveDateTime,
    pub updated_at: chrono::NaiveDateTime,
    pub requested_review_at: Option<chrono::NaiveDateTime>,
    pub reviewed_at: Option<chrono::NaiveDateTime>,
    pub avatar_content_type: Option<String>,
    pub avatar_description: String,
    pub avatar_file_name: Option<String>,
    pub avatar_file_size: Option<i32>,
    pub avatar_remote_url: Option<String>,
    pub avatar_storage_schema_version: Option<i32>,
    pub avatar_updated_at: Option<chrono::NaiveDateTime>,
    pub header_content_type: Option<String>,
    pub header_description: String,
    pub header_file_name: Option<String>,
    pub header_file_size: Option<i32>,
    pub header_remote_url: String,
    pub header_storage_schema_version: Option<i32>,
    pub header_updated_at: Option<chrono::NaiveDateTime>,
    pub show_featured: bool,
    pub show_media: bool,
    pub show_media_replies: bool,
}

pub const COLUMNS: &str = "id, username, domain, display_name, note, COALESCE(uri, '') AS uri, url, actor_type, \
     id_scheme, protocol, locked, memorial, discoverable, indexable, hide_collections, trendable, \
     moved_to_account_id, requested_deletion_at, suspended_at, suspension_origin, silenced_at, sensitized_at, \
     last_webfingered_at, attribution_domains, also_known_as, inbox_url, shared_inbox_url, \
     outbox_url, followers_url, following_url, featured_collection_url, collections_url, \
     public_key, feature_approval_policy, fields, created_at, updated_at, \
     requested_review_at, reviewed_at, \
     avatar_content_type, avatar_description, avatar_file_name, avatar_file_size, \
     avatar_remote_url, avatar_storage_schema_version, avatar_updated_at, \
     header_content_type, header_description, header_file_name, header_file_size, \
     header_remote_url, header_storage_schema_version, header_updated_at, \
     show_featured, show_media, show_media_replies";

pub const ID_SCHEME_NUMERIC: i32 = 1;

pub const PROTOCOL_OSTATUS: i32 = 0;
pub const PROTOCOL_ACTIVITYPUB: i32 = 1;

pub const INSTANCE_ACTOR_USERNAME: &str = "mastodon.internal";

impl AccountRow {
    pub fn is_local(&self) -> bool {
        self.domain.is_none()
    }

    pub fn is_remote(&self) -> bool {
        self.domain.is_some()
    }

    pub fn is_moved(&self) -> bool {
        self.moved_to_account_id.is_some()
    }

    pub fn is_ostatus(&self) -> bool {
        self.protocol == PROTOCOL_OSTATUS
    }

    pub fn is_activitypub(&self) -> bool {
        self.protocol == PROTOCOL_ACTIVITYPUB
    }

    pub fn is_numeric_ap_id(&self) -> bool {
        self.id_scheme == Some(ID_SCHEME_NUMERIC)
    }

    pub fn is_instance_actor(&self) -> bool {
        self.id == INSTANCE_ACTOR_ID
    }

    pub fn decision(&self, has_deletion_request: bool) -> Account {
        Account {
            id: Some(self.id),
            username: self.username.clone(),
            domain: self.domain.clone(),
            actor_type: self.actor_type.clone(),
            moved_to_account_id: self.moved_to_account_id,
            requested_deletion_at: self.requested_deletion_at.map(|t| t.and_utc().timestamp()),
            suspended_at: self.suspended_at.map(|t| t.and_utc().timestamp()),
            suspension_origin: self.suspension_origin.and_then(SuspensionOrigin::from_i32),
            silenced_at: self.silenced_at.map(|t| t.and_utc().timestamp()),
            sensitized_at: self.sensitized_at.map(|t| t.and_utc().timestamp()),
            last_webfingered_at: self.last_webfingered_at.map(|t| t.and_utc().timestamp()),
            has_deletion_request,
            hide_collections: self.hide_collections.unwrap_or(false),
            trendable: self.trendable,
            memorial: self.memorial,
            discoverable: self.discoverable.unwrap_or(false),
            note: self.note.clone(),
            attribution_domains: self.attribution_domains.clone().unwrap_or_default(),
        }
    }

    pub fn fields(&self) -> Vec<crate::models::account_field::Field> {
        let Some(serde_json::Value::Array(fields)) = &self.fields else {
            return Vec::new();
        };
        fields
            .iter()
            .filter_map(|field| {
                let serde_json::Value::Object(field) = field else {
                    return None;
                };
                let name = field.get("name")?.as_str()?;
                let value = field.get("value")?.as_str()?;
                let verified_at = match field.get("verified_at") {
                    None | Some(serde_json::Value::Null) => None,
                    Some(value) => Some(value.as_str()?),
                };
                crate::models::account_field::Field::try_from_attributes(
                    self.is_local(),
                    name,
                    value,
                    verified_at,
                )
            })
            .collect()
    }

    pub async fn feature_policy_for_account_db(
        &self,
        pool: &PgPool,
        other_account_id: Option<i64>,
    ) -> AppResult<FeaturePolicy> {
        let Some(other_id) = other_account_id else {
            return Ok(feature_policy_for_account(self.feature_settings(), None));
        };
        let other_follows_self = relationship_exists(pool, "follows", other_id, self.id).await?;
        let self_follows_other = relationship_exists(pool, "follows", self.id, other_id).await?;

        Ok(feature_policy_for_account(
            self.feature_settings(),
            Some(FeatureRelationship {
                is_self: self.id == other_id,
                other_follows_self,
                self_follows_other,
            }),
        ))
    }

    pub async fn featureable_by_db(
        &self,
        pool: &PgPool,
        other_account_id: Option<i64>,
    ) -> AppResult<bool> {
        Ok(matches!(
            self.feature_policy_for_account_db(pool, other_account_id)
                .await?,
            FeaturePolicy::Automatic | FeaturePolicy::Manual
        ))
    }

    pub fn feature_policy_as_keys(&self, kind: PolicyKind) -> Vec<&'static str> {
        feature_policy_as_keys(kind, self.feature_settings())
    }

    fn feature_settings(&self) -> FeatureSettings {
        FeatureSettings {
            is_local: self.is_local(),
            discoverable: self.discoverable.unwrap_or(false),
            locked: self.locked,
            feature_approval_policy: i64::from(self.feature_approval_policy),
        }
    }
}

pub async fn find_id(pool: &PgPool, id: i64) -> AppResult<Option<i64>> {
    Ok(sqlx::query_scalar("SELECT id FROM accounts WHERE id = $1")
        .bind(id)
        .fetch_optional(pool)
        .await?)
}

pub async fn find(pool: &PgPool, id: i64) -> AppResult<AccountRow> {
    find_by_id(pool, id).await?.ok_or(AppError::NotFound)
}

pub async fn find_available(pool: &PgPool, id: i64) -> AppResult<AccountRow> {
    find_available_by_id(pool, id)
        .await?
        .ok_or(AppError::NotFound)
}

pub async fn find_available_by_id(pool: &PgPool, id: i64) -> AppResult<Option<AccountRow>> {
    Ok(find_by_id(pool, id)
        .await?
        .filter(|account| account.requested_deletion_at.is_none()))
}

pub async fn find_by_id(pool: &PgPool, id: i64) -> AppResult<Option<AccountRow>> {
    crate::models::application_record::find_by_id(pool, "accounts", COLUMNS, id).await
}

pub async fn find_many(pool: &PgPool, ids: &[i64]) -> AppResult<Vec<AccountRow>> {
    find_in_order(pool, ids)
        .await?
        .into_iter()
        .collect::<Option<Vec<_>>>()
        .ok_or(AppError::NotFound)
}

pub async fn find_by_ids(pool: &PgPool, ids: &[i64]) -> AppResult<Vec<AccountRow>> {
    Ok(find_in_order(pool, ids)
        .await?
        .into_iter()
        .flatten()
        .collect())
}

pub async fn find_in_order(pool: &PgPool, ids: &[i64]) -> AppResult<Vec<Option<AccountRow>>> {
    crate::models::application_record::find_in_order(
        pool,
        "accounts",
        COLUMNS,
        ids,
        |row: &AccountRow| row.id,
    )
    .await
}

pub async fn find_local_by_id(pool: &PgPool, id: i64) -> AppResult<AccountRow> {
    sqlx::query_as::<_, AccountRow>(sqlx::AssertSqlSafe(format!(
        "SELECT {COLUMNS} FROM accounts WHERE id = $1 AND domain IS NULL"
    )))
    .bind(id)
    .fetch_optional(pool)
    .await?
    .ok_or(AppError::NotFound)
}

pub async fn find_remote(
    pool: &PgPool,
    username: &str,
    domain: Option<&str>,
) -> AppResult<Option<AccountRow>> {
    if domain.is_some_and(|domain| domain.eq_ignore_ascii_case("handle.invalid")) {
        return Ok(None);
    }
    Ok(sqlx::query_as::<_, AccountRow>(sqlx::AssertSqlSafe(format!(
        "SELECT {COLUMNS} FROM accounts \
         WHERE lower(username) = lower($1) \
           AND lower(domain) IS NOT DISTINCT FROM lower($2) \
         ORDER BY id ASC LIMIT 1"
    )))
    .bind(username)
    .bind(domain)
    .fetch_optional(pool)
    .await?)
}

pub const BY_DOMAIN_AND_SUBDOMAINS_PREDICATE: &str =
    "accounts.domain IN (SELECT domain FROM instances \
     WHERE reverse('.' || domain) LIKE reverse($1))";

pub async fn first_local_follower_id(pool: &PgPool, account_id: i64) -> AppResult<Option<i64>> {
    Ok(sqlx::query_scalar::<_, i64>(
        "SELECT accounts.id FROM accounts \n         INNER JOIN follows ON accounts.id = follows.account_id \n         WHERE follows.target_account_id = $1 AND accounts.domain IS NULL \n         ORDER BY accounts.id ASC LIMIT 1",
    )
    .bind(account_id)
    .fetch_optional(pool)
    .await?)
}

pub async fn first_local_unsuspended_follower(
    pool: &PgPool,
    account_id: i64,
) -> AppResult<Option<i64>> {
    Ok(sqlx::query_scalar::<_, i64>(
        "SELECT accounts.id FROM accounts \
         INNER JOIN follows ON accounts.id = follows.account_id \
         WHERE follows.target_account_id = $1 AND accounts.domain IS NULL \
           AND accounts.suspended_at IS NULL AND accounts.requested_deletion_at IS NULL \
         ORDER BY accounts.id ASC LIMIT 1",
    )
    .bind(account_id)
    .fetch_optional(pool)
    .await?)
}

pub async fn by_domain_and_subdomains(pool: &PgPool, domain: &str) -> AppResult<Vec<i64>> {
    Ok(sqlx::query_scalar::<_, i64>(sqlx::AssertSqlSafe(format!(
        "SELECT id FROM accounts WHERE {BY_DOMAIN_AND_SUBDOMAINS_PREDICATE} ORDER BY id ASC"
    )))
    .bind(format!("%.{domain}"))
    .fetch_all(pool)
    .await?)
}

pub async fn find_local(pool: &PgPool, username: &str) -> AppResult<Option<AccountRow>> {
    find_remote(pool, username, None).await
}

pub async fn find_local_bang(pool: &PgPool, username: &str) -> AppResult<AccountRow> {
    find_local(pool, username).await?.ok_or(AppError::NotFound)
}

pub fn generate_keys() -> Result<(String, String), openssl::error::ErrorStack> {
    let keypair = openssl::rsa::Rsa::generate(2048)?;
    let private_key =
        String::from_utf8(keypair.private_key_to_pem()?).expect("OpenSSL emits ASCII PEM");
    let public_key =
        String::from_utf8(keypair.public_key_to_pem()?).expect("OpenSSL emits ASCII PEM");
    Ok((private_key, public_key))
}

pub async fn generate_keys_detached() -> Result<(String, String), openssl::error::ErrorStack> {
    crate::app::lib::request::detached(generate_keys).await
}

pub async fn ensure_keys(pool: &PgPool, account: &mut AccountRow) -> AppResult<()> {
    if !account.is_local()
        || !is_blank(&account.public_key)
        || !account.private_key.as_deref().is_none_or(is_blank)
    {
        return Ok(());
    }
    let exists: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM keypairs WHERE account_id = $1)")
            .bind(account.id)
            .fetch_one(pool)
            .await?;
    if exists {
        return Ok(());
    }
    let (private_key, public_key) = generate_keys_detached()
        .await
        .map_err(|_| AppError::Validation("could not generate an RSA keypair".to_owned()))?;
    crate::models::keypair::insert_local(
        &mut *pool.acquire().await?,
        account.id,
        &crate::models::keypair::generated_local_fragment(),
        &public_key,
        &private_key,
    )
    .await
}

pub async fn representative(pool: &PgPool) -> AppResult<AccountRow> {
    match find_by_id(pool, INSTANCE_ACTOR_ID).await? {
        Some(mut actor) => {
            ensure_keys(pool, &mut actor).await?;
            if actor.username.contains(':') {
                sqlx::query("UPDATE accounts SET username = $2, updated_at = now() WHERE id = $1")
                    .bind(actor.id)
                    .bind(INSTANCE_ACTOR_USERNAME)
                    .execute(pool)
                    .await?;
                actor.username = INSTANCE_ACTOR_USERNAME.to_owned();
            }
            Ok(actor)
        }
        None => {
            let mut actor = sqlx::query_as::<_, AccountRow>(sqlx::AssertSqlSafe(format!(
                "INSERT INTO accounts (id, username, actor_type, locked, created_at, updated_at) \
                 VALUES ($1, $2, 'Application', TRUE, now(), now()) \
                 ON CONFLICT (id) DO UPDATE SET updated_at = now() \
                 RETURNING {COLUMNS}"
            )))
            .bind(INSTANCE_ACTOR_ID)
            .bind(INSTANCE_ACTOR_USERNAME)
            .fetch_one(pool)
            .await?;
            ensure_keys(pool, &mut actor).await?;
            Ok(actor)
        }
    }
}

use crate::support::paperclip::attachment::Options as PaperclipOptions;
use crate::support::paperclip::attachment::{Attachment, Id, Style, UrlOverrides};

pub const AVATAR_MAX_DESCRIPTION_LENGTH: usize = 150;
pub const HEADER_MAX_DESCRIPTION_LENGTH: usize = 150;
pub const AVATAR_LIMIT: i64 = 8 * 1024 * 1024;
pub const HEADER_LIMIT: i64 = 8 * 1024 * 1024;
pub const AVATAR_GEOMETRY: &str = "400x400";
pub const HEADER_MAX_PIXELS: u64 = 1500 * 500;
pub const AVATAR_IMAGE_MIME_TYPES: [&str; 4] =
    ["image/jpeg", "image/png", "image/gif", "image/webp"];
pub const HEADER_IMAGE_MIME_TYPES: [&str; 4] = AVATAR_IMAGE_MIME_TYPES;

fn avatar_styles(content_type: Option<&str>) -> indexmap::IndexMap<String, Style> {
    let mut styles = indexmap::IndexMap::new();
    styles.insert(
        "original".to_owned(),
        Style {
            geometry: Some(format!("{AVATAR_GEOMETRY}#")),
            ..Style::default()
        },
    );
    if content_type == Some("image/gif") {
        styles.insert(
            "static".to_owned(),
            Style {
                geometry: Some(format!("{AVATAR_GEOMETRY}#")),
                format: Some("png".to_owned()),
                ..Style::default()
            },
        );
    }
    styles
}

fn header_styles(content_type: Option<&str>) -> indexmap::IndexMap<String, Style> {
    let mut styles = indexmap::IndexMap::new();
    styles.insert(
        "original".to_owned(),
        Style {
            pixels: Some(HEADER_MAX_PIXELS),
            ..Style::default()
        },
    );
    if content_type == Some("image/gif") {
        styles.insert(
            "static".to_owned(),
            Style {
                format: Some("png".to_owned()),
                ..Style::default()
            },
        );
    }
    styles
}

impl AccountRow {
    fn attachment(
        &self,
        name: &str,
        file_name: Option<String>,
        content_type: Option<String>,
        updated_at: Option<chrono::NaiveDateTime>,
        storage_schema_version: Option<i32>,
        styles: indexmap::IndexMap<String, Style>,
    ) -> Attachment {
        Attachment {
            class_name: "Account".to_owned(),
            name: name.to_owned(),
            id: Id::Integer(self.id),
            to_param: Some(self.username.clone()),
            local: Some(self.is_local()),
            storage_schema_version: storage_schema_version.unwrap_or(0),
            original_filename: file_name,
            content_type,
            updated_at: updated_at.map(|stamp| stamp.and_utc().timestamp()),
            fingerprint: None,
            styles,
            default_style: "original".to_owned(),
        }
    }

    pub fn avatar_attachment(&self) -> Attachment {
        self.attachment(
            "avatar",
            self.avatar_file_name.clone(),
            self.avatar_content_type.clone(),
            self.avatar_updated_at,
            self.avatar_storage_schema_version,
            avatar_styles(self.avatar_content_type.as_deref()),
        )
    }

    pub fn header_attachment(&self) -> Attachment {
        self.attachment(
            "header",
            self.header_file_name.clone(),
            self.header_content_type.clone(),
            self.header_updated_at,
            self.header_storage_schema_version,
            header_styles(self.header_content_type.as_deref()),
        )
    }

    pub fn avatar_original_url(&self, options: &PaperclipOptions) -> String {
        url_or_default(&self.avatar_attachment(), options, "original")
    }

    pub fn avatar_static_url(&self, options: &PaperclipOptions) -> String {
        if self.avatar_content_type.as_deref() == Some("image/gif") {
            url_or_default(&self.avatar_attachment(), options, "static")
        } else {
            self.avatar_original_url(options)
        }
    }

    pub fn avatar_default_url(&self, options: &PaperclipOptions) -> String {
        self.avatar_attachment()
            .default_url(options, Some("original"))
            .unwrap_or_default()
    }

    pub fn header_original_url(&self, options: &PaperclipOptions) -> String {
        url_or_default(&self.header_attachment(), options, "original")
    }

    pub fn header_static_url(&self, options: &PaperclipOptions) -> String {
        if self.header_content_type.as_deref() == Some("image/gif") {
            url_or_default(&self.header_attachment(), options, "static")
        } else {
            self.header_original_url(options)
        }
    }

    pub fn header_default_url(&self, options: &PaperclipOptions) -> String {
        self.header_attachment()
            .default_url(options, Some("original"))
            .unwrap_or_default()
    }
}

fn url_or_default(attachment: &Attachment, options: &PaperclipOptions, style: &str) -> String {
    attachment
        .url(options, Some(style), UrlOverrides::NONE)
        .or_else(|_| attachment.default_url(options, Some(style)))
        .unwrap_or_default()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, sqlx::FromRow)]
pub struct AccountStat {
    pub statuses_count: i64,
    pub following_count: i64,
    pub followers_count: i64,
    pub last_status_at: Option<chrono::NaiveDateTime>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CounterKey {
    StatusesCount,
    FollowingCount,
    FollowersCount,
}

impl CounterKey {
    pub fn column(self) -> &'static str {
        match self {
            Self::StatusesCount => "statuses_count",
            Self::FollowingCount => "following_count",
            Self::FollowersCount => "followers_count",
        }
    }
}

pub async fn account_stat(pool: &PgPool, account_id: i64) -> AppResult<AccountStat> {
    Ok(sqlx::query_as::<_, AccountStat>(
        "SELECT statuses_count, following_count, followers_count, last_status_at \
         FROM account_stats WHERE account_id = $1",
    )
    .bind(account_id)
    .fetch_optional(pool)
    .await?
    .unwrap_or_default())
}

pub async fn account_stats(
    pool: &PgPool,
    account_ids: &[i64],
) -> AppResult<std::collections::HashMap<i64, AccountStat>> {
    if account_ids.is_empty() {
        return Ok(std::collections::HashMap::new());
    }
    let rows = sqlx::query_as::<_, (i64, i64, i64, i64, Option<chrono::NaiveDateTime>)>(
        "SELECT account_id, statuses_count, following_count, followers_count, last_status_at \
         FROM account_stats WHERE account_id = ANY($1)",
    )
    .bind(account_ids)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(
            |(account_id, statuses, following, followers, last_status_at)| {
                (
                    account_id,
                    AccountStat {
                        statuses_count: statuses,
                        following_count: following,
                        followers_count: followers,
                        last_status_at,
                    },
                )
            },
        )
        .collect())
}

pub async fn update_count(
    pool: &PgPool,
    account_id: i64,
    key: CounterKey,
    value: i64,
    status_created_at: Option<chrono::DateTime<chrono::Utc>>,
) -> AppResult<()> {
    let column = key.column();
    let initial = value.max(0);

    if key == CounterKey::StatusesCount {
        let now = chrono::Utc::now();
        let stamp = match status_created_at {
            Some(given) if given <= now => given,
            _ => now,
        };
        let stamp = stamp.naive_utc();
        let duplicate_tail = if value > 0 {
            ", last_status_at = GREATEST(account_stats.last_status_at, $4::timestamp)"
        } else {
            ""
        };
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "INSERT INTO account_stats \
             (account_id, statuses_count, following_count, followers_count, last_status_at, \
              created_at, updated_at) \
             VALUES ($1, $2, 0, 0, $4, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP) \
             ON CONFLICT (account_id) DO UPDATE SET \
             {column} = (account_stats.{column} + $3), updated_at = CURRENT_TIMESTAMP\
             {duplicate_tail}"
        )))
        .bind(account_id)
        .bind(initial)
        .bind(value)
        .bind(stamp)
        .execute(pool)
        .await?;
    } else {
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "INSERT INTO account_stats \
             (account_id, statuses_count, following_count, followers_count, \
              created_at, updated_at) \
             VALUES ($1, {zero_statuses}, {zero_following}, {zero_followers}, \
                     CURRENT_TIMESTAMP, CURRENT_TIMESTAMP) \
             ON CONFLICT (account_id) DO UPDATE SET \
             {column} = (account_stats.{column} + $3), updated_at = CURRENT_TIMESTAMP",
            zero_statuses = "0",
            zero_following = if key == CounterKey::FollowingCount {
                "$2"
            } else {
                "0"
            },
            zero_followers = if key == CounterKey::FollowersCount {
                "$2"
            } else {
                "0"
            },
        )))
        .bind(account_id)
        .bind(initial)
        .bind(value)
        .execute(pool)
        .await?;
    }
    Ok(())
}

pub async fn increment_count(
    pool: &PgPool,
    account_id: i64,
    key: CounterKey,
    status_created_at: Option<chrono::DateTime<chrono::Utc>>,
) -> AppResult<()> {
    update_count(pool, account_id, key, 1, status_created_at).await
}

pub async fn decrement_count(pool: &PgPool, account_id: i64, key: CounterKey) -> AppResult<()> {
    update_count(pool, account_id, key, -1, None).await
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
pub struct FollowSettings {
    pub reblogs: bool,
    pub notify: bool,
    pub languages: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
pub struct MuteSettings {
    pub notifications: bool,
    pub expires_at: Option<chrono::NaiveDateTime>,
}

#[derive(Debug, Clone, Default)]
pub struct Relations {
    pub blocked_by: std::collections::HashSet<i64>,
    pub following: std::collections::HashMap<i64, FollowSettings>,
    pub blocking: Option<std::collections::HashSet<i64>>,
    pub muting: Option<std::collections::HashMap<i64, MuteSettings>>,
    pub domain_blocking_by_domain: Option<std::collections::HashSet<String>>,
}

async fn id_set(
    pool: &PgPool,
    sql: &str,
    ids: &[i64],
    account_id: i64,
) -> AppResult<std::collections::HashSet<i64>> {
    if ids.is_empty() {
        return Ok(std::collections::HashSet::new());
    }
    Ok(sqlx::query_scalar::<_, i64>(sqlx::AssertSqlSafe(sql))
        .bind(ids)
        .bind(account_id)
        .fetch_all(pool)
        .await?
        .into_iter()
        .collect())
}

pub async fn following_map(
    pool: &PgPool,
    target_account_ids: &[i64],
    account_id: i64,
) -> AppResult<std::collections::HashMap<i64, FollowSettings>> {
    follow_settings_map(
        pool,
        "SELECT target_account_id, show_reblogs, notify, languages FROM follows \
         WHERE target_account_id = ANY($1) AND account_id = $2",
        target_account_ids,
        account_id,
    )
    .await
}

pub async fn requested_map(
    pool: &PgPool,
    target_account_ids: &[i64],
    account_id: i64,
) -> AppResult<std::collections::HashMap<i64, FollowSettings>> {
    follow_settings_map(
        pool,
        "SELECT target_account_id, show_reblogs, notify, languages FROM follow_requests \
         WHERE target_account_id = ANY($1) AND account_id = $2",
        target_account_ids,
        account_id,
    )
    .await
}

async fn follow_settings_map(
    pool: &PgPool,
    sql: &str,
    target_account_ids: &[i64],
    account_id: i64,
) -> AppResult<std::collections::HashMap<i64, FollowSettings>> {
    if target_account_ids.is_empty() {
        return Ok(std::collections::HashMap::new());
    }
    let rows =
        sqlx::query_as::<_, (i64, bool, bool, Option<Vec<String>>)>(sqlx::AssertSqlSafe(sql))
            .bind(target_account_ids)
            .bind(account_id)
            .fetch_all(pool)
            .await?;
    Ok(rows
        .into_iter()
        .map(|(target, reblogs, notify, languages)| {
            (
                target,
                FollowSettings {
                    reblogs,
                    notify,
                    languages,
                },
            )
        })
        .collect())
}

pub async fn followed_by_map(
    pool: &PgPool,
    target_account_ids: &[i64],
    account_id: i64,
) -> AppResult<std::collections::HashSet<i64>> {
    id_set(
        pool,
        "SELECT account_id FROM follows WHERE account_id = ANY($1) AND target_account_id = $2",
        target_account_ids,
        account_id,
    )
    .await
}

pub async fn blocking_map(
    pool: &PgPool,
    target_account_ids: &[i64],
    account_id: i64,
) -> AppResult<std::collections::HashSet<i64>> {
    id_set(
        pool,
        "SELECT target_account_id FROM blocks \
         WHERE target_account_id = ANY($1) AND account_id = $2",
        target_account_ids,
        account_id,
    )
    .await
}

pub async fn blocked_by_map(
    pool: &PgPool,
    target_account_ids: &[i64],
    account_id: i64,
) -> AppResult<std::collections::HashSet<i64>> {
    id_set(
        pool,
        "SELECT account_id FROM blocks WHERE account_id = ANY($1) AND target_account_id = $2",
        target_account_ids,
        account_id,
    )
    .await
}

pub async fn requested_by_map(
    pool: &PgPool,
    target_account_ids: &[i64],
    account_id: i64,
) -> AppResult<std::collections::HashSet<i64>> {
    id_set(
        pool,
        "SELECT account_id FROM follow_requests \
         WHERE account_id = ANY($1) AND target_account_id = $2",
        target_account_ids,
        account_id,
    )
    .await
}

pub async fn endorsed_map(
    pool: &PgPool,
    target_account_ids: &[i64],
    account_id: i64,
) -> AppResult<std::collections::HashSet<i64>> {
    id_set(
        pool,
        "SELECT target_account_id FROM account_pins \
         WHERE target_account_id = ANY($1) AND account_id = $2",
        target_account_ids,
        account_id,
    )
    .await
}

pub async fn muting_map(
    pool: &PgPool,
    target_account_ids: &[i64],
    account_id: i64,
) -> AppResult<std::collections::HashMap<i64, MuteSettings>> {
    if target_account_ids.is_empty() {
        return Ok(std::collections::HashMap::new());
    }
    let rows = sqlx::query_as::<_, (i64, bool, Option<chrono::NaiveDateTime>)>(
        "SELECT target_account_id, hide_notifications, expires_at FROM mutes \
         WHERE target_account_id = ANY($1) AND account_id = $2",
    )
    .bind(target_account_ids)
    .bind(account_id)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(target, notifications, expires_at)| {
            (
                target,
                MuteSettings {
                    notifications,
                    expires_at,
                },
            )
        })
        .collect())
}

pub async fn account_note_map(
    pool: &PgPool,
    target_account_ids: &[i64],
    account_id: i64,
) -> AppResult<std::collections::HashMap<i64, String>> {
    if target_account_ids.is_empty() {
        return Ok(std::collections::HashMap::new());
    }
    Ok(sqlx::query_as::<_, (i64, String)>(
        "SELECT target_account_id, comment FROM account_notes \
         WHERE target_account_id = ANY($1) AND account_id = $2",
    )
    .bind(target_account_ids)
    .bind(account_id)
    .fetch_all(pool)
    .await?
    .into_iter()
    .collect())
}

pub async fn domain_blocking_map_by_domain(
    pool: &PgPool,
    target_domains: &[String],
    account_id: i64,
) -> AppResult<std::collections::HashSet<String>> {
    if target_domains.is_empty() {
        return Ok(std::collections::HashSet::new());
    }
    Ok(sqlx::query_scalar::<_, String>(
        "SELECT domain FROM account_domain_blocks WHERE account_id = $1 AND domain = ANY($2)",
    )
    .bind(account_id)
    .bind(target_domains)
    .fetch_all(pool)
    .await?
    .into_iter()
    .collect())
}

pub async fn preload_relations(
    pool: &PgPool,
    account_id: i64,
    account_ids: &[i64],
    domains: &[String],
    skip_blocking_and_muting: bool,
) -> AppResult<Relations> {
    let mut relations = Relations {
        blocked_by: blocked_by_map(pool, account_ids, account_id).await?,
        following: following_map(pool, account_ids, account_id).await?,
        ..Relations::default()
    };
    if skip_blocking_and_muting {
        return Ok(relations);
    }
    relations.blocking = Some(blocking_map(pool, account_ids, account_id).await?);
    relations.muting = Some(muting_map(pool, account_ids, account_id).await?);
    relations.domain_blocking_by_domain =
        Some(domain_blocking_map_by_domain(pool, domains, account_id).await?);
    Ok(relations)
}

impl AccountRow {
    pub fn to_param(&self) -> &str {
        &self.username
    }

    pub fn object_type(&self) -> &'static str {
        "person"
    }

    pub fn to_log_human_identifier(&self) -> String {
        self.decision(false).acct()
    }

    pub fn preferred_inbox_url(&self) -> &str {
        if is_blank(&self.shared_inbox_url) {
            &self.inbox_url
        } else {
            &self.shared_inbox_url
        }
    }

    pub fn synchronization_uri_prefix(&self) -> String {
        if self.is_local() {
            return "local".to_owned();
        }
        let prefix = url_prefix(&self.uri).unwrap_or("");
        format!("{prefix}/")
    }

    pub async fn local_followers_count(&self, pool: &PgPool) -> AppResult<i64> {
        Ok(sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM follows WHERE target_account_id = $1",
        )
        .bind(self.id)
        .fetch_one(pool)
        .await?)
    }

    pub async fn previous_strikes_count(&self, pool: &PgPool) -> AppResult<i64> {
        Ok(sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM account_warnings \
             WHERE target_account_id = $1 AND overruled_at IS NULL",
        )
        .bind(self.id)
        .fetch_one(pool)
        .await?)
    }

    pub fn is_trendable(&self, trendable_by_default: bool) -> bool {
        self.trendable.unwrap_or(trendable_by_default)
    }

    pub async fn memorialize(
        &mut self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
    ) -> AppResult<()> {
        sqlx::query("UPDATE accounts SET memorial = TRUE, updated_at = now() WHERE id = $1")
            .bind(self.id)
            .execute(pool)
            .await?;
        self.memorial = true;
        self.updated(redis).await?;
        Ok(())
    }

    pub async fn emojis(
        &self,
        pool: &PgPool,
        redis: &mut redis::aio::ConnectionManager,
    ) -> AppResult<Vec<crate::models::custom_emoji::CustomEmojiRow>> {
        crate::models::custom_emoji::CustomEmojiRow::from_text(
            pool,
            redis,
            &self.emojifiable_text(),
            self.domain.as_deref(),
        )
        .await
    }

    pub fn emojifiable_text(&self) -> String {
        let fields = self.fields();
        let names: Vec<&str> = fields.iter().map(|field| field.name.as_str()).collect();
        let values: Vec<&str> = fields.iter().map(|field| field.value.as_str()).collect();
        [
            self.note.as_str(),
            self.display_name.as_str(),
            &names.join(" "),
            &values.join(" "),
        ]
        .join(" ")
    }

    pub async fn excluded_from_timeline_account_ids(
        &self,
        pool: &PgPool,
        redis: &mut redis::aio::ConnectionManager,
    ) -> AppResult<Vec<i64>> {
        let key = format!("exclude_account_ids_for:{}", self.id);
        if let Some(hit) = crate::config::cache::read(redis, &key).await? {
            if let Ok(ids) = serde_json::from_value::<Vec<i64>>(hit) {
                return Ok(ids);
            }
        }
        let mut ids: Vec<i64> =
            sqlx::query_scalar("SELECT target_account_id FROM blocks WHERE account_id = $1")
                .bind(self.id)
                .fetch_all(pool)
                .await?;
        ids.extend(
            sqlx::query_scalar::<_, i64>(
                "SELECT account_id FROM blocks WHERE target_account_id = $1",
            )
            .bind(self.id)
            .fetch_all(pool)
            .await?,
        );
        ids.extend(
            sqlx::query_scalar::<_, i64>(
                "SELECT target_account_id FROM mutes WHERE account_id = $1",
            )
            .bind(self.id)
            .fetch_all(pool)
            .await?,
        );
        crate::config::cache::write(redis, &key, &serde_json::to_value(&ids)?).await?;
        Ok(ids)
    }

    pub async fn excluded_from_timeline_domains(
        &self,
        pool: &PgPool,
        redis: &mut redis::aio::ConnectionManager,
    ) -> AppResult<Vec<String>> {
        let key = format!("exclude_domains_for:{}", self.id);
        if let Some(hit) = crate::config::cache::read(redis, &key).await? {
            if let Ok(domains) = serde_json::from_value::<Vec<String>>(hit) {
                return Ok(domains);
            }
        }
        let domains: Vec<String> =
            sqlx::query_scalar("SELECT domain FROM account_domain_blocks WHERE account_id = $1")
                .bind(self.id)
                .fetch_all(pool)
                .await?;
        crate::config::cache::write(redis, &key, &serde_json::to_value(&domains)?).await?;
        Ok(domains)
    }
}

pub fn url_prefix(uri: &str) -> Option<&str> {
    let rest = uri
        .strip_prefix("https://")
        .or_else(|| uri.strip_prefix("http://"))?;
    let authority_len = rest.find('/').unwrap_or(rest.len());
    if authority_len == 0 {
        return None;
    }
    let scheme_len = uri.len() - rest.len();
    Some(&uri[..scheme_len + authority_len])
}

pub async fn inboxes(pool: &PgPool) -> AppResult<Vec<String>> {
    let urls = sqlx::query_scalar::<_, String>(
        "SELECT coalesce(nullif(accounts.shared_inbox_url, ''), accounts.inbox_url) \
                AS preferred_inbox_url \
         FROM accounts WHERE accounts.protocol = 1 \
         GROUP BY preferred_inbox_url",
    )
    .fetch_all(pool)
    .await?;
    keep_available_inboxes(pool, urls).await
}

/// `account.followers.inboxes`: the followers' preferred inboxes, unavailable ones left out.
pub async fn follower_inboxes(pool: &PgPool, account_id: i64) -> AppResult<Vec<String>> {
    let urls = sqlx::query_scalar::<_, String>(
        "SELECT coalesce(nullif(accounts.shared_inbox_url, ''), accounts.inbox_url) \
                AS preferred_inbox_url \
         FROM accounts INNER JOIN follows ON follows.account_id = accounts.id \
         WHERE follows.target_account_id = $1 AND accounts.protocol = 1 \
         GROUP BY preferred_inbox_url",
    )
    .bind(account_id)
    .fetch_all(pool)
    .await?;
    keep_available_inboxes(pool, urls).await
}

pub async fn keep_available_inboxes(pool: &PgPool, urls: Vec<String>) -> AppResult<Vec<String>> {
    let refs: Vec<&str> = urls.iter().map(String::as_str).collect();
    let kept = crate::app::lib::delivery_failure_tracker::without_unavailable_from_db(pool, &refs)
        .await
        .map_err(|error| match error {
            crate::app::lib::delivery_failure_tracker::Error::Database(error) => {
                AppError::Db(error)
            }
            crate::app::lib::delivery_failure_tracker::Error::Redis(error) => {
                AppError::Redis(error)
            }
            other => AppError::Validation(other.to_string()),
        })?;
    Ok(kept.into_iter().map(str::to_owned).collect())
}

impl Relations {
    fn preloaded_following(&self, other_account_id: i64) -> Option<bool> {
        Some(self.following.contains_key(&other_account_id))
    }

    fn preloaded_blocking(&self, other_account_id: i64) -> Option<bool> {
        self.blocking
            .as_ref()
            .map(|map| map.contains(&other_account_id))
    }

    fn preloaded_muting(&self, other_account_id: i64) -> Option<bool> {
        self.muting
            .as_ref()
            .map(|map| map.contains_key(&other_account_id))
    }

    fn preloaded_domain_blocking(&self, domain: &str) -> Option<bool> {
        self.domain_blocking_by_domain
            .as_ref()
            .map(|map| map.contains(domain))
    }
}

/// The account's `domain`; `None` for a local or missing account.
/// `delegate :local?, to: :account` for the account `account_id`.
pub async fn is_local_id(pool: &PgPool, account_id: i64) -> AppResult<bool> {
    Ok(domain_of(pool, account_id).await?.is_none())
}

pub async fn domain_of(pool: &PgPool, account_id: i64) -> AppResult<Option<String>> {
    Ok(
        sqlx::query_scalar("SELECT domain FROM accounts WHERE id = $1")
            .bind(account_id)
            .fetch_optional(pool)
            .await?
            .flatten(),
    )
}

/// Whether `table` (`follows`, `blocks`, `mutes`, `follow_requests`) has the row
/// `account_id` → `target_account_id`.
pub async fn relationship_exists(
    pool: &PgPool,
    table: &'static str,
    account_id: i64,
    target_account_id: i64,
) -> AppResult<bool> {
    Ok(sqlx::query_scalar::<_, bool>(sqlx::AssertSqlSafe(format!(
        "SELECT EXISTS(SELECT 1 FROM {table} WHERE account_id = $1 AND target_account_id = $2)"
    )))
    .bind(account_id)
    .bind(target_account_id)
    .fetch_one(pool)
    .await?)
}

/// Whether `account_id` blocks `domain` (`false` for a local account's `nil` domain).
pub async fn domain_blocking_exists(
    pool: &PgPool,
    account_id: i64,
    domain: Option<&str>,
) -> AppResult<bool> {
    let Some(domain) = domain else {
        return Ok(false);
    };
    Ok(sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT 1 FROM account_domain_blocks WHERE account_id = $1 AND domain = $2)",
    )
    .bind(account_id)
    .bind(domain)
    .fetch_one(pool)
    .await?)
}

impl AccountRow {
    pub async fn is_following(
        &self,
        pool: &PgPool,
        relations: Option<&Relations>,
        other_account_id: i64,
    ) -> AppResult<bool> {
        match relations.and_then(|r| r.preloaded_following(other_account_id)) {
            Some(answer) => Ok(answer),
            None => relationship_exists(pool, "follows", self.id, other_account_id).await,
        }
    }

    pub async fn is_following_anyone(&self, pool: &PgPool) -> AppResult<bool> {
        Ok(sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT 1 FROM follows WHERE account_id = $1)",
        )
        .bind(self.id)
        .fetch_one(pool)
        .await?)
    }

    pub async fn is_blocking(
        &self,
        pool: &PgPool,
        relations: Option<&Relations>,
        other_account_id: i64,
    ) -> AppResult<bool> {
        match relations.and_then(|r| r.preloaded_blocking(other_account_id)) {
            Some(answer) => Ok(answer),
            None => relationship_exists(pool, "blocks", self.id, other_account_id).await,
        }
    }

    pub async fn is_muting(
        &self,
        pool: &PgPool,
        relations: Option<&Relations>,
        other_account_id: i64,
    ) -> AppResult<bool> {
        match relations.and_then(|r| r.preloaded_muting(other_account_id)) {
            Some(answer) => Ok(answer),
            None => relationship_exists(pool, "mutes", self.id, other_account_id).await,
        }
    }

    pub async fn is_domain_blocking(
        &self,
        pool: &PgPool,
        relations: Option<&Relations>,
        domain: &str,
    ) -> AppResult<bool> {
        match relations.and_then(|r| r.preloaded_domain_blocking(domain)) {
            Some(answer) => Ok(answer),
            None => domain_blocking_exists(pool, self.id, Some(domain)).await,
        }
    }

    pub async fn has_requested(&self, pool: &PgPool, other_account_id: i64) -> AppResult<bool> {
        relationship_exists(pool, "follow_requests", self.id, other_account_id).await
    }

    pub async fn has_pinned(&self, pool: &PgPool, status_id: i64) -> AppResult<bool> {
        Ok(sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT 1 FROM status_pins WHERE account_id = $1 AND status_id = $2)",
        )
        .bind(self.id)
        .bind(status_id)
        .fetch_one(pool)
        .await?)
    }

    pub async fn followers_for_local_distribution(
        &self,
        pool: &PgPool,
        signed_in_since: chrono::NaiveDateTime,
    ) -> AppResult<Vec<i64>> {
        Ok(sqlx::query_scalar::<_, i64>(
            "SELECT accounts.id FROM follows \
             JOIN accounts ON accounts.id = follows.account_id \
             JOIN users ON users.account_id = accounts.id \
             WHERE follows.target_account_id = $1 AND accounts.domain IS NULL \
               AND users.current_sign_in_at >= $2 \
             ORDER BY follows.id DESC",
        )
        .bind(self.id)
        .bind(signed_in_since)
        .fetch_all(pool)
        .await?)
    }

    pub async fn lists_for_local_distribution(
        &self,
        pool: &PgPool,
        signed_in_since: chrono::NaiveDateTime,
    ) -> AppResult<Vec<i64>> {
        Ok(sqlx::query_scalar::<_, i64>(
            "SELECT lists.id FROM list_accounts \
             JOIN lists ON lists.id = list_accounts.list_id \
             JOIN accounts ON accounts.id = lists.account_id \
             JOIN users ON users.account_id = accounts.id \
             WHERE list_accounts.account_id = $1 \
               AND (list_accounts.follow_id IS NOT NULL OR lists.account_id = $1) \
               AND users.current_sign_in_at >= $2",
        )
        .bind(self.id)
        .bind(signed_in_since)
        .fetch_all(pool)
        .await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account(id: i64, domain: Option<&str>) -> Account {
        Account {
            id: Some(id),
            username: "alice".into(),
            domain: domain.map(str::to_owned),
            ..Account::default()
        }
    }

    #[test]
    fn locality_is_the_domain_being_nil() {
        assert!(account(1, None).is_local());
        assert!(!account(1, None).is_remote());
        assert!(account(1, Some("remote.example")).is_remote());
        assert!(account(1, Some("")).is_remote());
    }

    #[test]
    fn acct_includes_the_domain_only_when_remote() {
        assert_eq!(account(1, None).acct(), "alice");
        assert_eq!(
            account(1, Some("remote.example")).acct(),
            "alice@remote.example"
        );
    }

    #[test]
    fn application_actors_are_bots_and_applications() {
        let mut subject = account(1, None);

        subject.actor_type = Some("Application".into());
        assert!(subject.is_bot() && subject.is_actor_type_application());

        subject.actor_type = Some("Service".into());
        assert!(subject.is_bot() && !subject.is_actor_type_application());

        subject.actor_type = Some("Person".into());
        assert!(!subject.is_bot());
    }

    #[test]
    fn the_instance_actor_is_never_suspended() {
        let mut subject = account(INSTANCE_ACTOR_ID, None);
        subject.suspended_at = Some(1);
        subject.has_deletion_request = true;

        assert!(!subject.is_suspended());
        assert!(!subject.is_suspended_temporarily());
        assert!(!subject.is_suspended_permanently());

        let mut ordinary = account(1, None);
        ordinary.suspended_at = Some(1);
        ordinary.has_deletion_request = true;
        assert!(ordinary.is_suspended() && ordinary.is_suspended_temporarily());
    }

    #[test]
    fn permanent_and_temporary_suspension_are_complementary() {
        let mut subject = account(1, None);
        subject.suspended_at = Some(1);

        subject.has_deletion_request = false;
        assert!(subject.is_suspended_permanently() && !subject.is_suspended_temporarily());

        subject.has_deletion_request = true;
        assert!(!subject.is_suspended_permanently() && subject.is_suspended_temporarily());
    }

    #[test]
    fn staleness_is_inclusive_at_the_threshold() {
        let now = 1_000_000_000;
        let mut subject = account(1, Some("remote.example"));

        assert!(subject.is_possibly_stale(now), "never webfingered");

        subject.last_webfingered_at = Some(now - STALE_THRESHOLD);
        assert!(subject.is_possibly_stale(now));

        subject.last_webfingered_at = Some(now - STALE_THRESHOLD + 1);
        assert!(!subject.is_possibly_stale(now));
    }

    #[test]
    fn a_local_account_never_needs_a_background_refresh() {
        let now = 1_000_000_000;
        assert_eq!(account(1, None).needs_background_refresh(now), Some(false));

        let mut remote = account(1, Some("remote.example"));
        assert_eq!(remote.needs_background_refresh(now), Some(true));

        remote.last_webfingered_at = Some(now);
        assert_eq!(remote.needs_background_refresh(now), None);
    }

    #[test]
    fn bot_assignment_follows_the_boolean_cast() {
        let mut subject = account(1, None);

        for value in ["0", "f", "false", "off", ""] {
            subject.set_bot(Some(value));
            assert_eq!(subject.actor_type.as_deref(), Some("Person"), "{value:?}");
        }

        for value in ["1", "true", "False", "Off", "no", " "] {
            subject.set_bot(Some(value));
            assert_eq!(subject.actor_type.as_deref(), Some("Service"), "{value:?}");
        }

        subject.set_bot(None);
        assert_eq!(subject.actor_type.as_deref(), Some("Person"));
    }

    #[test]
    fn username_rules_depend_on_locality_and_actor_type() {
        let mut subject = account(1, None);
        subject.actor_type = Some("Person".into());

        subject.username = "alice".into();
        assert!(is_username_valid(&subject));

        subject.username = "a.b".into();
        assert!(!is_username_valid(&subject));

        subject.domain = Some("remote.example".into());
        assert!(is_username_valid(&subject));

        subject.domain = None;
        subject.actor_type = Some("Application".into());
        assert!(is_username_valid(&subject));
    }

    #[test]
    fn the_lenient_pattern_allows_runs_of_separators() {
        assert!(matches_lenient_username("a.b"));
        assert!(matches_lenient_username("a-b"));
        assert!(matches_lenient_username("a..b"));
        assert!(matches_lenient_username("a.-b"));
        assert!(!matches_lenient_username(".ab"));
        assert!(!matches_lenient_username("ab."));
        assert!(!matches_lenient_username(""));
        assert!(!matches_lenient_username("a b"));
    }
}

use redis::aio::ConnectionManager;

use crate::models::account_domain_block::AccountDomainBlock;
use crate::models::block::Block;
use crate::models::follow::{Follow, FollowAttributes};
use crate::models::follow_request::FollowRequest;
use crate::models::mute::{conversation as conversation_mute, Mute};

impl AccountRow {
    pub async fn follow(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
        target_account_id: i64,
        attributes: &FollowAttributes,
        root_url: Option<&str>,
    ) -> AppResult<Follow> {
        crate::models::follow::follow(
            pool,
            redis,
            self.id,
            target_account_id,
            attributes,
            root_url,
        )
        .await
    }

    pub async fn request_follow(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
        target_account_id: i64,
        attributes: &FollowAttributes,
        root_url: Option<&str>,
    ) -> AppResult<FollowRequest> {
        crate::models::follow_request::request_follow(
            pool,
            redis,
            self.id,
            target_account_id,
            attributes,
            root_url,
        )
        .await
    }

    pub async fn block(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
        target_account_id: i64,
        uri: Option<&str>,
        root_url: Option<&str>,
    ) -> AppResult<Block> {
        Block::block(pool, redis, self.id, target_account_id, uri, root_url).await
    }

    pub async fn mute(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
        target_account_id: i64,
        notifications: Option<bool>,
        duration_seconds: i64,
    ) -> AppResult<Mute> {
        Mute::mute(
            pool,
            redis,
            self.id,
            target_account_id,
            notifications,
            duration_seconds,
        )
        .await
    }

    pub async fn mute_conversation(
        &self,
        pool: &PgPool,
        conversation_id: i64,
    ) -> AppResult<conversation_mute::ConversationMute> {
        conversation_mute::mute_conversation(pool, self.id, conversation_id).await
    }

    pub async fn block_domain(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
        domain: &str,
    ) -> AppResult<AccountDomainBlock> {
        AccountDomainBlock::block_domain(pool, redis, self.id, domain).await
    }

    pub async fn unfollow(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
        target_account_id: i64,
    ) -> AppResult<bool> {
        match Follow::find_by_pair(pool, self.id, target_account_id).await? {
            Some(follow) => {
                follow.destroy(pool, redis).await?;
                Ok(true)
            }
            None => Ok(false),
        }
    }

    pub async fn unblock(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
        target_account_id: i64,
    ) -> AppResult<bool> {
        match Block::find_by_pair(pool, self.id, target_account_id).await? {
            Some(block) => {
                block.destroy(pool, redis).await?;
                Ok(true)
            }
            None => Ok(false),
        }
    }

    pub async fn unmute(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
        target_account_id: i64,
    ) -> AppResult<bool> {
        match Mute::find_by_pair(pool, self.id, target_account_id).await? {
            Some(mute) => {
                mute.destroy(pool, redis).await?;
                Ok(true)
            }
            None => Ok(false),
        }
    }

    pub async fn unmute_conversation(
        &self,
        pool: &PgPool,
        conversation_id: i64,
    ) -> AppResult<bool> {
        conversation_mute::unmute_conversation(pool, self.id, conversation_id).await
    }

    pub async fn unblock_domain(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
        domain: &str,
    ) -> AppResult<bool> {
        let Some(normalized) = normalized_domain(domain) else {
            return Ok(false);
        };
        match AccountDomainBlock::find_by_pair(pool, self.id, &normalized).await? {
            Some(block) => {
                block.destroy(pool, redis).await?;
                Ok(true)
            }
            None => Ok(false),
        }
    }
}

pub fn normalized_domain(domain: &str) -> Option<String> {
    crate::vendor::addressable_host::normalize_domain(Some(domain))
        .ok()
        .flatten()
}

impl AccountRow {
    pub async fn remote_followers_hash(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
        url: &str,
    ) -> AppResult<Option<String>> {
        let Some(prefix) = url_prefix(url) else {
            return Ok(None);
        };
        if prefix.is_empty() {
            return Ok(None);
        }

        let key = format!("followers_hash:{}:{prefix}/", self.id);
        let cached = crate::config::cache::fetch(redis, &key, || async {
            let escaped = crate::models::application_record::sanitize_sql_like(prefix);
            let uris: Vec<String> = sqlx::query_scalar(
                "SELECT accounts.uri FROM accounts \
                 JOIN follows ON follows.account_id = accounts.id \
                 WHERE follows.target_account_id = $1 \
                   AND (accounts.uri LIKE $2 ESCAPE '\\' OR accounts.uri = $3) \
                 ORDER BY follows.id DESC",
            )
            .bind(self.id)
            .bind(format!("{escaped}/%"))
            .bind(prefix)
            .fetch_all(pool)
            .await?;

            let mut digest = [0_u8; 32];
            for uri in &uris {
                crate::vendor::xor_sha256(&mut digest, uri);
            }
            Ok(serde_json::Value::String(crate::vendor::hex::lower(
                &digest,
            )))
        })
        .await?;

        Ok(cached.as_str().map(str::to_owned))
    }

    pub async fn local_followers_hash(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
        uris: &crate::app::lib::activitypub::tag_manager::Uris,
    ) -> AppResult<String> {
        let key = format!("followers_hash:{}:local", self.id);
        let cached = crate::config::cache::fetch(redis, &key, || async {
            let rows: Vec<(Option<i32>, i64, String)> = sqlx::query_as(
                "SELECT accounts.id_scheme, accounts.id, accounts.username FROM accounts \
                 JOIN follows ON follows.account_id = accounts.id \
                 WHERE follows.target_account_id = $1 AND accounts.domain IS NULL \
                 ORDER BY follows.id DESC",
            )
            .bind(self.id)
            .fetch_all(pool)
            .await?;

            let mut digest = [0_u8; 32];
            for (id_scheme, id, username) in &rows {
                let uri = if *id_scheme == Some(ID_SCHEME_NUMERIC) {
                    uris.uri_for_account_id(*id)
                } else {
                    uris.uri_for_username(username)
                };
                crate::vendor::xor_sha256(&mut digest, &uri);
            }
            Ok(serde_json::Value::String(crate::vendor::hex::lower(
                &digest,
            )))
        })
        .await?;

        Ok(cached.as_str().unwrap_or_default().to_owned())
    }
}

const MERGE_OWNED_TABLES: &[&str] = &[
    "statuses",
    "status_pins",
    "media_attachments",
    "polls",
    "reports",
    "tombstones",
    "favourites",
    "follows",
    "follow_requests",
    "blocks",
    "mutes",
    "account_moderation_notes",
    "account_pins",
    "account_stats",
    "list_accounts",
    "poll_votes",
    "mentions",
    "account_deletion_requests",
    "account_notes",
    "follow_recommendation_suppressions",
    "appeals",
    "tag_follows",
    "quotes",
    "collections",
    "collection_items",
];

const MERGE_FROM_ACCOUNT_TABLES: &[&str] = &[
    "notifications",
    "notification_permissions",
    "notification_requests",
];

const MERGE_TARGET_TABLES: &[&str] = &[
    "follows",
    "follow_requests",
    "blocks",
    "mutes",
    "account_moderation_notes",
    "account_pins",
    "account_notes",
    "account_warnings",
];

impl AccountRow {
    pub async fn merge_with(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
        other_account_id: i64,
    ) -> AppResult<MergeReport> {
        let mut report = MergeReport::default();

        for table in MERGE_OWNED_TABLES {
            let (moved, skipped) =
                move_rows(pool, table, "account_id", other_account_id, self.id).await?;
            report.moved += moved;
            report.skipped += skipped;
        }

        for table in MERGE_FROM_ACCOUNT_TABLES {
            let (moved, skipped) =
                move_rows(pool, table, "from_account_id", other_account_id, self.id).await?;
            report.moved += moved;
            report.skipped += skipped;
        }

        for table in MERGE_TARGET_TABLES {
            let (moved, skipped) =
                move_rows(pool, table, "target_account_id", other_account_id, self.id).await?;
            report.moved += moved;
            report.skipped += skipped;
        }

        let (moved, skipped) = move_rows(
            pool,
            "quotes",
            "quoted_account_id",
            other_account_id,
            self.id,
        )
        .await?;
        report.moved += moved;
        report.skipped += skipped;

        let (moved, skipped) = move_rows(
            pool,
            "canonical_email_blocks",
            "reference_account_id",
            other_account_id,
            self.id,
        )
        .await?;
        report.moved += moved;
        report.skipped += skipped;

        for column in ["local_account_id", "remote_account_id"] {
            let (moved, skipped) = move_rows(
                pool,
                "severed_relationships",
                column,
                other_account_id,
                self.id,
            )
            .await?;
            report.moved += moved;
            report.skipped += skipped;
        }

        crate::config::cache::delete_matched(redis, &format!("followers_hash:{}:*", self.id))
            .await?;
        crate::config::cache::delete_matched(redis, &format!("relationships/{}/*", self.id))
            .await?;
        crate::config::cache::delete_matched(redis, &format!("relationships/*/{}", self.id))
            .await?;

        Ok(report)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MergeReport {
    pub moved: u64,
    pub skipped: u64,
}

async fn move_rows(
    pool: &PgPool,
    table: &str,
    column: &str,
    from: i64,
    to: i64,
) -> AppResult<(u64, u64)> {
    let ids: Vec<i64> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT id FROM {table} WHERE {column} = $1 ORDER BY id"
    )))
    .bind(from)
    .fetch_all(pool)
    .await?;

    let mut moved = 0_u64;
    let mut skipped = 0_u64;
    for id in ids {
        let result = sqlx::query(sqlx::AssertSqlSafe(format!(
            "UPDATE {table} SET {column} = $2 WHERE id = $1"
        )))
        .bind(id)
        .bind(to)
        .execute(pool)
        .await;
        match result {
            Ok(done) => moved += done.rows_affected(),
            Err(error) if crate::error::is_unique_violation(&error) => {
                skipped += 1;
            }
            Err(error) => return Err(AppError::Db(error)),
        }
    }
    Ok((moved, skipped))
}

impl AccountRow {
    pub fn show_collections(&self) -> bool {
        !self.hide_collections.unwrap_or(false)
    }

    pub fn unlocked(&self) -> bool {
        !self.locked
    }

    pub fn set_show_collections(&mut self, value: Option<&str>) {
        self.hide_collections = Some(!crate::vendor::active_model::truthy(value));
    }

    pub fn set_unlocked(&mut self, value: Option<&str>) {
        self.locked = !crate::vendor::active_model::truthy(value);
    }

    pub fn keypair(&self) -> Result<openssl::pkey::PKey<openssl::pkey::Public>, AppError> {
        let pem = self.private_key.as_deref().unwrap_or(&self.public_key);
        openssl::rsa::Rsa::public_key_from_pem(pem.as_bytes())
            .or_else(|_| {
                openssl::rsa::Rsa::private_key_from_pem(pem.as_bytes()).map(|key| {
                    openssl::rsa::Rsa::from_public_components(
                        key.n().to_owned().unwrap(),
                        key.e().to_owned().unwrap(),
                    )
                    .unwrap()
                })
            })
            .and_then(openssl::pkey::PKey::from_rsa)
            .map_err(|_| AppError::Validation("Invalid key".into()))
    }

    pub fn also_known_as(&self) -> &[String] {
        self.also_known_as.as_deref().unwrap_or(&[])
    }

    pub fn build_fields(&mut self) {
        if self.fields().len() >= DEFAULT_FIELDS_SIZE {
            return;
        }
        let mut raw = match &self.fields {
            Some(serde_json::Value::Array(entries)) => entries.clone(),
            _ => Vec::new(),
        };
        while raw.len() < DEFAULT_FIELDS_SIZE {
            raw.push(serde_json::json!({ "name": "", "value": "" }));
        }
        self.fields = Some(serde_json::Value::Array(raw));
    }

    pub fn set_fields_attributes(&mut self, attributes: &[(String, String)]) {
        let old: Vec<serde_json::Value> = match &self.fields {
            Some(serde_json::Value::Array(entries)) => entries.clone(),
            _ => Vec::new(),
        };

        let mut fields = Vec::new();
        for (name, value) in attributes {
            if name.trim().is_empty() && value.trim().is_empty() {
                continue;
            }
            let mut entry = serde_json::Map::new();
            entry.insert("name".into(), serde_json::Value::String(name.clone()));
            entry.insert("value".into(), serde_json::Value::String(value.clone()));

            let previous = old.iter().find(|item| {
                item.get("value").and_then(serde_json::Value::as_str) == Some(value.as_str())
            });
            if let Some(verified_at) = previous
                .and_then(|item| item.get("verified_at"))
                .filter(|value| !value.is_null())
                .filter(|value| value.as_str().is_none_or(|text| !text.is_empty()))
            {
                entry.insert("verified_at".into(), verified_at.clone());
            }
            fields.push(serde_json::Value::Object(entry));
        }

        self.fields = Some(serde_json::Value::Array(fields));
    }

    pub fn prepare_contents(&mut self) {
        if !self.is_local() {
            return;
        }
        self.display_name = crate::vendor::ruby_string::strip(&self.display_name).to_owned();
        self.note = crate::vendor::ruby_string::strip(&self.note).to_owned();
    }

    pub fn normalize_domain(&mut self) -> AppResult<()> {
        if self.is_local() {
            return Ok(());
        }
        match crate::vendor::addressable_host::normalize_domain(self.domain.as_deref()) {
            Ok(normalized) => {
                self.domain = normalized;
                Ok(())
            }
            Err(_) => Err(crate::app::lib::validation_error_formatter::error(
                MODEL_NAME, "domain", "invalid",
            )),
        }
    }
}

pub async fn from_text(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    text: &str,
    tag_manager: &crate::app::lib::tag_manager::TagManager,
) -> AppResult<Vec<crate::app::lib::entity_cache::MentionAccount>> {
    if is_blank(text) {
        return Ok(Vec::new());
    }

    let mut pairs: Vec<(String, Option<String>)> = Vec::new();
    for handle in scan_mentions(text) {
        let (username, domain) = match handle.split_once('@') {
            Some((username, domain)) => (username.to_owned(), Some(domain.to_owned())),
            None => (handle, None),
        };
        let pair = (username, domain);
        if !pairs.contains(&pair) {
            pairs.push(pair);
        }
    }

    let pairs: Vec<(String, Option<String>)> = pairs
        .into_iter()
        .map(|(username, domain)| {
            let domain = match domain {
                Some(domain) if tag_manager.local_domain(Some(&domain)) => None,
                Some(domain) => normalized_domain(&domain),
                None => None,
            };
            (username, domain)
        })
        .collect();
    let pairs: Vec<(&str, Option<&str>)> = pairs
        .iter()
        .map(|(username, domain)| (username.as_str(), domain.as_deref()))
        .collect();
    Ok(crate::app::lib::entity_cache::mentions(pool, redis, &pairs)
        .await?
        .into_iter()
        .flatten()
        .collect())
}

pub fn scan_mentions(text: &str) -> Vec<String> {
    let re = &ACCOUNT_MENTION_REGEX;
    re.captures_iter(text)
        .filter_map(Result::ok)
        .filter_map(|captures| captures.get(1).map(|m| m.as_str().to_owned()))
        .collect()
}

pub fn mention_captures(text: &str) -> Vec<(usize, usize, String)> {
    let re = &ACCOUNT_MENTION_REGEX;
    re.captures_iter(text)
        .filter_map(Result::ok)
        .filter_map(|captures| {
            let whole = captures.get(0)?;
            let handle = captures.get(1)?.as_str().to_owned();
            Some((whole.start(), whole.end(), handle))
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountError {
    pub attribute: &'static str,
    pub kind: AccountErrorKind,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum AccountErrorKind {
    Blank,
    Invalid,
    TooLong,
    TooLarge(i64),
    SpoofedMediaType,
    Taken,
    Reserved,
    Present,
    Exclusion,
    FieldsWithValuesMissingLabels,
    InvalidDomainOnLine(String),
}

impl AccountErrorKind {
    pub fn name(&self) -> &'static str {
        match self {
            Self::Blank => "blank",
            Self::Invalid => "invalid",
            Self::TooLong => "too_long",
            Self::TooLarge(_) => "less_than",
            Self::SpoofedMediaType => "spoofed_media_type",
            Self::Taken => "taken",
            Self::Reserved => "reserved",
            Self::Present => "present",
            Self::Exclusion => "exclusion",
            Self::FieldsWithValuesMissingLabels => "fields_with_values_missing_labels",
            Self::InvalidDomainOnLine(_) => "invalid_domain_on_line",
        }
    }
}

pub const ATTRIBUTE_LIMITS: [(&str, usize); 6] = [
    ("username", USERNAME_LENGTH_LIMIT),
    ("display_name", DISPLAY_NAME_LENGTH_LIMIT),
    ("note", NOTE_LENGTH_LIMIT),
    ("avatar_description", AVATAR_MAX_DESCRIPTION_LENGTH),
    ("header_description", HEADER_MAX_DESCRIPTION_LENGTH),
    ("attribution_domains", ATTRIBUTION_DOMAINS_LIMIT),
];

pub const MODEL_NAME: &str = "account";

impl AccountError {
    pub fn entry(&self) -> crate::app::lib::validation_error_formatter::Entry {
        use crate::app::lib::validation_error_formatter::Entry;

        let entry = Entry::new(MODEL_NAME, self.attribute, self.kind.name());
        match &self.kind {
            AccountErrorKind::TooLong => match ATTRIBUTE_LIMITS
                .iter()
                .find(|(name, _)| *name == self.attribute)
            {
                Some((_, limit)) => entry.counting(*limit as i64),
                None => entry,
            },
            AccountErrorKind::TooLarge(limit) => entry.human_size(*limit),
            AccountErrorKind::InvalidDomainOnLine(domain) => entry.with("value", domain.clone()),
            _ => entry,
        }
    }

    pub fn message(&self, locale: &str) -> String {
        self.entry().message(locale)
    }

    pub fn full_message(&self, locale: &str) -> String {
        self.entry().full_message(locale)
    }
}

pub fn record_invalid(errors: &[AccountError]) -> AppError {
    let entries: Vec<_> = errors.iter().map(AccountError::entry).collect();
    AppError::RecordInvalid(
        crate::app::lib::validation_error_formatter::ValidationError::record_invalid(
            MODEL_NAME, &entries,
        ),
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AccountChanges {
    pub username: bool,
    pub display_name: bool,
    pub note: bool,
    pub fields: bool,
    pub attribution_domains: bool,
    pub avatar_description: bool,
    pub header_description: bool,
    pub inbox_url: bool,
}

impl AccountChanges {
    pub fn all() -> Self {
        Self {
            username: true,
            display_name: true,
            note: true,
            fields: true,
            attribution_domains: true,
            avatar_description: true,
            header_description: true,
            inbox_url: true,
        }
    }

    pub fn none() -> Self {
        Self {
            username: false,
            display_name: false,
            note: false,
            fields: false,
            attribution_domains: false,
            avatar_description: false,
            header_description: false,
            inbox_url: false,
        }
    }
}

pub fn squish_username(username: &str) -> String {
    let mut out = String::with_capacity(username.len());
    let mut pending_space = false;
    for character in username.trim().chars() {
        if character.is_whitespace() {
            pending_space = true;
            continue;
        }
        if pending_space && !out.is_empty() {
            out.push(' ');
        }
        pending_space = false;
        out.push(character);
    }
    out
}

impl AccountRow {
    pub fn validate(
        &self,
        on_create: bool,
        changes: AccountChanges,
        username_taken: bool,
        username_reserved: bool,
        bypass_registration_checks: bool,
    ) -> Vec<AccountError> {
        let mut errors = Vec::new();

        if self.username.trim().is_empty() {
            errors.push(AccountError {
                attribute: "username",
                kind: AccountErrorKind::Blank,
            });
        }

        let username_present = !self.username.trim().is_empty();

        if changes.username && username_present && username_taken {
            errors.push(AccountError {
                attribute: "username",
                kind: AccountErrorKind::Taken,
            });
        }

        let application_actor = self.actor_type.as_deref() == Some("Application");

        if (!self.is_local() || application_actor) && changes.username {
            if !matches_lenient_username(&self.username) {
                errors.push(AccountError {
                    attribute: "username",
                    kind: AccountErrorKind::Invalid,
                });
            }
            if self.username.chars().count() > USERNAME_LENGTH_HARD_LIMIT {
                errors.push(AccountError {
                    attribute: "username",
                    kind: AccountErrorKind::TooLong,
                });
            }
        }

        if self.is_local() && changes.username && !application_actor {
            if !matches_strict_username(&self.username) {
                errors.push(AccountError {
                    attribute: "username",
                    kind: AccountErrorKind::Invalid,
                });
            }
            if self.username.chars().count() > USERNAME_LENGTH_LIMIT {
                errors.push(AccountError {
                    attribute: "username",
                    kind: AccountErrorKind::TooLong,
                });
            }
            if !bypass_registration_checks && username_present && username_reserved {
                errors.push(AccountError {
                    attribute: "username",
                    kind: AccountErrorKind::Reserved,
                });
            }
        }

        if on_create && !self.is_local() && self.uri.trim().is_empty() {
            errors.push(AccountError {
                attribute: "uri",
                kind: AccountErrorKind::Blank,
            });
        }

        // Mastodon 5: a remote account cannot be stored without an inbox.
        if !self.is_local()
            && (on_create || changes.inbox_url)
            && crate::vendor::ruby_string::is_blank(&self.inbox_url)
        {
            errors.push(AccountError {
                attribute: "inbox_url",
                kind: AccountErrorKind::Blank,
            });
        }

        if self.is_local()
            && changes.display_name
            && self.display_name.chars().count() > DISPLAY_NAME_LENGTH_LIMIT
        {
            errors.push(AccountError {
                attribute: "display_name",
                kind: AccountErrorKind::TooLong,
            });
        }

        if self.is_local()
            && changes.note
            && crate::validators::note_length::is_too_long(Some(&self.note), NOTE_LENGTH_LIMIT)
        {
            errors.push(AccountError {
                attribute: "note",
                kind: AccountErrorKind::TooLong,
            });
        }

        if self.is_local()
            && changes.avatar_description
            && self.avatar_description.chars().count() > AVATAR_MAX_DESCRIPTION_LENGTH
        {
            errors.push(AccountError {
                attribute: "avatar_description",
                kind: AccountErrorKind::TooLong,
            });
        }

        if self.is_local()
            && changes.header_description
            && self.header_description.chars().count() > HEADER_MAX_DESCRIPTION_LENGTH
        {
            errors.push(AccountError {
                attribute: "header_description",
                kind: AccountErrorKind::TooLong,
            });
        }

        if self.is_local() && changes.fields {
            let fields = self.fields();
            if fields.len() > DEFAULT_FIELDS_SIZE {
                errors.push(AccountError {
                    attribute: "fields",
                    kind: AccountErrorKind::TooLong,
                });
            }
            let pairs: Vec<(String, String)> = fields
                .iter()
                .map(|field| (field.name.clone(), field.value.clone()))
                .collect();
            if !crate::validators::profile_fields_have_labels(&pairs) {
                errors.push(AccountError {
                    attribute: "fields",
                    kind: AccountErrorKind::FieldsWithValuesMissingLabels,
                });
            }
        }

        if on_create && self.is_local() {
            for (attribute, value) in [
                ("followers_url", self.followers_url.as_str()),
                ("following_url", self.following_url.as_str()),
                ("inbox_url", self.inbox_url.as_str()),
                ("shared_inbox_url", self.shared_inbox_url.as_str()),
                ("uri", self.uri.as_str()),
            ] {
                if !value.is_empty() {
                    errors.push(AccountError {
                        attribute,
                        kind: AccountErrorKind::Present,
                    });
                }
            }
        }

        if self.is_local() && changes.attribution_domains {
            let domains = self.attribution_domains.clone().unwrap_or_default();
            if domains.len() > ATTRIBUTION_DOMAINS_LIMIT {
                errors.push(AccountError {
                    attribute: "attribution_domains",
                    kind: AccountErrorKind::TooLong,
                });
            }
            for domain in &domains {
                if !crate::validators::domain_validator::is_compliant(domain) {
                    errors.push(AccountError {
                        attribute: "attribution_domains",
                        kind: AccountErrorKind::InvalidDomainOnLine(domain.clone()),
                    });
                }
            }
        }

        if self.domain.as_deref() == Some("") {
            errors.push(AccountError {
                attribute: "domain",
                kind: AccountErrorKind::Exclusion,
            });
        }

        errors
    }
}

pub const REFRESH_DEADLINE_SECONDS: i64 = 6 * 60 * 60;

impl AccountRow {
    pub async fn generate_keys_if_needed(&mut self) -> AppResult<()> {
        if !(self.is_local()
            && self.private_key.as_deref().unwrap_or("").is_empty()
            && self.public_key.is_empty())
        {
            return Ok(());
        }
        let (private_key, public_key) = generate_keys_detached()
            .await
            .map_err(|_| AppError::Validation("Key generation failed".into()))?;
        self.private_key = Some(private_key);
        self.public_key = public_key;
        Ok(())
    }

    /// `after_update_commit`: `update_index('accounts', :self)` and `:trigger_update_webhooks`.
    pub async fn updated(&self, redis: &mut ConnectionManager) -> AppResult<()> {
        updated(redis, self.id, self.is_local()).await
    }

    pub async fn schedule_refresh_if_stale(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
        now_epoch: i64,
    ) -> AppResult<Option<String>> {
        if !self
            .needs_background_refresh(pool, redis, now_epoch)
            .await?
        {
            return Ok(None);
        }
        let jitter = crate::vendor::secure_random::random_below(REFRESH_DEADLINE_SECONDS);
        Ok(crate::app::workers::perform_in(
            redis,
            crate::app::workers::account_refresh(),
            jitter as f64,
            vec![serde_json::Value::from(self.id)],
        )
        .await?)
    }

    pub async fn needs_background_refresh(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
        now_epoch: i64,
    ) -> AppResult<bool> {
        match self.decision(false).needs_background_refresh(now_epoch) {
            Some(answer) => Ok(answer),
            None => {
                if self.feature_approval_policy != 0 {
                    return Ok(false);
                }
                let Some(domain) = self.domain.as_deref() else {
                    return Ok(false);
                };
                let key = format!("feature_approval_policy_availability:{domain}");
                let cached =
                    crate::config::cache::fetch_with_expiry(redis, &key, 30 * 60, || async {
                        let exists: bool = sqlx::query_scalar(
                            "SELECT EXISTS(SELECT 1 FROM accounts WHERE domain = $1 \
                             AND feature_approval_policy <> 0)",
                        )
                        .bind(domain)
                        .fetch_one(pool)
                        .await?;
                        Ok(serde_json::Value::Bool(exists))
                    })
                    .await?;
                Ok(cached.as_bool().unwrap_or(false))
            }
        }
    }

    pub async fn enqueue_update_public_statuses_index(
        &self,
        redis: &mut ConnectionManager,
    ) -> Result<Option<String>, redis::RedisError> {
        if !crate::config::chewy::enabled_from_process() {
            return Ok(None);
        }
        let worker = if self.indexable {
            crate::app::workers::add_to_public_statuses_index()
        } else {
            crate::app::workers::remove_from_public_statuses_index()
        };
        crate::app::workers::perform_async(redis, worker, vec![serde_json::Value::from(self.id)])
            .await
    }

    pub async fn enqueue_accounts_index(&self, redis: &mut ConnectionManager) -> AppResult<usize> {
        crate::support::chewy::strategy::mastodon::update(
            redis,
            crate::config::chewy::enabled_from_process(),
            crate::app::chewy::Index::Accounts,
            &[self.id],
        )
        .await
    }

    pub async fn announce_to_subscribed_fasp(
        &self,
        redis: &mut ConnectionManager,
        event: FaspLifecycleEvent,
        uri: &str,
        discoverable_changed: bool,
    ) -> Result<Option<String>, redis::RedisError> {
        let env = crate::config::env::process();
        let features = crate::support::feature::enabled_features(crate::config::env::get(
            env,
            "EXPERIMENTAL_FEATURES",
        ));
        if !crate::support::feature::feature_enabled("fasp", &features) {
            return Ok(None);
        }
        let discoverable = self.discoverable.unwrap_or(false);
        let announce = match event {
            FaspLifecycleEvent::New | FaspLifecycleEvent::Delete => discoverable,
            FaspLifecycleEvent::Update => discoverable || discoverable_changed,
        };
        if !announce {
            return Ok(None);
        }
        crate::app::workers::perform_async(
            redis,
            crate::app::workers::fasp_announce_account_lifecycle_event(),
            vec![
                serde_json::Value::from(uri),
                serde_json::Value::from(event.name()),
            ],
        )
        .await
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FaspLifecycleEvent {
    New,
    Update,
    Delete,
}

impl FaspLifecycleEvent {
    pub fn name(self) -> &'static str {
        match self {
            Self::New => "new",
            Self::Update => "update",
            Self::Delete => "delete",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AccountAttributes {
    pub username: Option<String>,
    pub domain: Option<Option<String>>,
    pub display_name: Option<String>,
    pub note: Option<String>,
    pub uri: Option<String>,
    pub url: Option<Option<String>>,
    pub actor_type: Option<Option<String>>,
    pub locked: Option<bool>,
    pub discoverable: Option<Option<bool>>,
    pub indexable: Option<bool>,
    pub hide_collections: Option<Option<bool>>,
    pub inbox_url: Option<String>,
    pub shared_inbox_url: Option<String>,
    pub outbox_url: Option<String>,
    pub followers_url: Option<String>,
    pub following_url: Option<String>,
    pub featured_collection_url: Option<Option<String>>,
    pub fields: Option<serde_json::Value>,
    pub also_known_as: Option<Option<Vec<String>>>,
    pub attribution_domains: Option<Option<Vec<String>>>,
    pub avatar_description: Option<String>,
    pub header_description: Option<String>,
    pub show_media: Option<bool>,
    pub show_media_replies: Option<bool>,
    pub show_featured: Option<bool>,
}

impl AccountRow {
    pub fn assign(&mut self, attributes: &AccountAttributes) -> AccountChanges {
        let mut changes = AccountChanges::none();
        let before_attribution_domains = self.attribution_domains.clone();

        if let Some(username) = &attributes.username {
            let normalized = squish_username(username);
            changes.username = self.username != normalized;
            self.username = normalized;
        }
        if let Some(domain) = &attributes.domain {
            self.domain = domain.clone();
        }
        if let Some(display_name) = &attributes.display_name {
            changes.display_name = &self.display_name != display_name;
            self.display_name = display_name.clone();
        }
        if let Some(note) = &attributes.note {
            changes.note = &self.note != note;
            self.note = note.clone();
        }
        if let Some(uri) = &attributes.uri {
            self.uri = uri.clone();
        }
        if let Some(url) = &attributes.url {
            self.url = url.clone();
        }
        if let Some(actor_type) = &attributes.actor_type {
            self.actor_type = actor_type.clone();
        }
        if let Some(locked) = attributes.locked {
            self.locked = locked;
        }
        if let Some(discoverable) = attributes.discoverable {
            self.discoverable = discoverable;
        }
        if let Some(indexable) = attributes.indexable {
            self.indexable = indexable;
        }
        if let Some(hide_collections) = attributes.hide_collections {
            self.hide_collections = hide_collections;
        }
        if let Some(inbox_url) = &attributes.inbox_url {
            changes.inbox_url = &self.inbox_url != inbox_url;
            self.inbox_url = inbox_url.clone();
        }
        if let Some(shared_inbox_url) = &attributes.shared_inbox_url {
            self.shared_inbox_url = shared_inbox_url.clone();
        }
        if let Some(outbox_url) = &attributes.outbox_url {
            self.outbox_url = outbox_url.clone();
        }
        if let Some(followers_url) = &attributes.followers_url {
            self.followers_url = followers_url.clone();
        }
        if let Some(following_url) = &attributes.following_url {
            self.following_url = following_url.clone();
        }
        if let Some(featured_collection_url) = &attributes.featured_collection_url {
            self.featured_collection_url = featured_collection_url.clone();
        }
        if let Some(fields) = &attributes.fields {
            changes.fields = self.fields.as_ref() != Some(fields);
            self.fields = Some(fields.clone());
        }
        if let Some(also_known_as) = &attributes.also_known_as {
            self.also_known_as = also_known_as.clone();
        }
        if let Some(attribution_domains) = &attributes.attribution_domains {
            self.attribution_domains = attribution_domains.as_ref().map(|domains| {
                let borrowed: Vec<&str> = domains.iter().map(String::as_str).collect();
                normalize_attribution_domains(&borrowed)
            });
            changes.attribution_domains = self.attribution_domains != before_attribution_domains;
        }
        if let Some(avatar_description) = &attributes.avatar_description {
            changes.avatar_description = &self.avatar_description != avatar_description;
            self.avatar_description = avatar_description.clone();
        }
        if let Some(header_description) = &attributes.header_description {
            changes.header_description = &self.header_description != header_description;
            self.header_description = header_description.clone();
        }
        if let Some(show_media) = attributes.show_media {
            self.show_media = show_media;
        }
        if let Some(show_media_replies) = attributes.show_media_replies {
            self.show_media_replies = show_media_replies;
        }
        if let Some(show_featured) = attributes.show_featured {
            self.show_featured = show_featured;
        }

        changes
    }

    pub async fn validate_create_attributes(
        pool: &PgPool,
        attributes: &AccountAttributes,
        bypass_registration_checks: bool,
    ) -> AppResult<Vec<AccountError>> {
        let mut row = AccountRow::blank();
        let changes = row.assign(attributes);
        row.prepare_contents();
        row.normalize_domain()?;
        let username_taken = username_exists(pool, &row.username, row.domain.as_deref()).await?;
        let username_reserved = is_username_reserved(pool, &row.username).await?;
        Ok(row.validate(
            true,
            changes,
            username_taken,
            username_reserved,
            bypass_registration_checks,
        ))
    }

    pub async fn prepare_create_attributes(
        pool: &PgPool,
        attributes: &AccountAttributes,
        bypass_registration_checks: bool,
    ) -> AppResult<AccountRow> {
        let mut row = AccountRow::blank();
        let changes = row.assign(attributes);
        row.prepare_contents();
        row.normalize_domain()?;
        let username_taken = username_exists(pool, &row.username, row.domain.as_deref()).await?;
        let username_reserved = is_username_reserved(pool, &row.username).await?;
        let errors = row.validate(
            true,
            changes,
            username_taken,
            username_reserved,
            bypass_registration_checks,
        );
        if !errors.is_empty() {
            return Err(record_invalid(&errors));
        }
        row.generate_keys_if_needed().await?;
        Ok(row)
    }

    pub async fn insert_prepared_create(
        connection: &mut sqlx::PgConnection,
        row: &AccountRow,
    ) -> AppResult<AccountRow> {
        let mut created = insert_account(&mut *connection, row).await?;
        created.private_key.clone_from(&row.private_key);
        created.move_generated_key_to_keypairs(connection).await?;
        // `before_create :prepare_reach_filter, if: :local?`.
        if created.is_local()
            && created.id != INSTANCE_ACTOR_ID
            && crate::models::account_reach_filter::actors_require_signature_on_create(connection)
                .await?
        {
            crate::models::account_reach_filter::create_for(connection, created.id).await?;
        }
        Ok(created)
    }

    pub async fn create(pool: &PgPool, attributes: &AccountAttributes) -> AppResult<AccountRow> {
        let row = Self::prepare_create_attributes(pool, attributes, false).await?;
        let mut transaction = pool.begin().await?;
        let created = Self::insert_prepared_create(&mut transaction, &row).await?;
        transaction.commit().await?;
        Ok(created)
    }

    pub async fn create_without_validation(pool: &PgPool, username: &str) -> AppResult<AccountRow> {
        let mut row = AccountRow::blank();
        row.username = username.to_owned();
        row.generate_keys_if_needed().await?;
        let mut transaction = pool.begin().await?;
        let created = Self::insert_prepared_create(&mut transaction, &row).await?;
        transaction.commit().await?;
        Ok(created)
    }

    async fn move_generated_key_to_keypairs(
        &mut self,
        connection: &mut sqlx::PgConnection,
    ) -> AppResult<()> {
        if !self.is_local() || is_blank(&self.public_key) {
            return Ok(());
        }
        let Some(private_key) = self.private_key.as_deref().filter(|key| !is_blank(key)) else {
            return Ok(());
        };
        crate::models::keypair::insert_local(
            &mut *connection,
            self.id,
            &crate::models::keypair::generated_local_fragment(),
            &self.public_key,
            private_key,
        )
        .await?;
        sqlx::query("UPDATE accounts SET public_key = '', updated_at = now() WHERE id = $1")
            .bind(self.id)
            .execute(&mut *connection)
            .await?;
        self.public_key.clear();
        self.private_key = None;
        Ok(())
    }

    pub async fn update(
        &mut self,
        pool: &PgPool,
        attributes: &AccountAttributes,
    ) -> AppResult<AccountSaveResult> {
        self.update_inner(pool, attributes, false).await
    }

    pub async fn update_preassigned(
        &mut self,
        pool: &PgPool,
        attributes: &AccountAttributes,
    ) -> AppResult<AccountSaveResult> {
        self.update_inner(pool, attributes, true).await
    }

    async fn update_inner(
        &mut self,
        pool: &PgPool,
        attributes: &AccountAttributes,
        force: bool,
    ) -> AppResult<AccountSaveResult> {
        let before_indexable = self.indexable;
        let before_discoverable = self.discoverable;
        let before = self.clone();
        let changes = self.assign(attributes);

        self.prepare_contents();
        self.normalize_domain()?;

        let username_taken = if changes.username {
            username_exists_excluding(pool, &self.username, self.domain.as_deref(), self.id).await?
        } else {
            false
        };
        let username_reserved = if changes.username {
            is_username_reserved(pool, &self.username).await?
        } else {
            false
        };

        let errors = self.validate(false, changes, username_taken, username_reserved, false);
        if !errors.is_empty() {
            return Err(record_invalid(&errors));
        }

        if !force && *self == before {
            return Ok(AccountSaveResult {
                saved: false,
                indexable_changed: false,
                discoverable_changed: false,
            });
        }

        let saved = update_account(pool, self).await?;
        Ok(AccountSaveResult {
            saved,
            indexable_changed: self.indexable != before_indexable,
            discoverable_changed: self.discoverable != before_discoverable,
        })
    }

    pub async fn update_with_callbacks(
        &mut self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
        attributes: &AccountAttributes,
    ) -> AppResult<AccountSaveResult> {
        let result = self.update(pool, attributes).await?;
        self.run_update_callbacks(redis, result).await
    }

    pub async fn update_preassigned_with_callbacks(
        &mut self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
        attributes: &AccountAttributes,
    ) -> AppResult<AccountSaveResult> {
        let result = self.update_preassigned(pool, attributes).await?;
        self.run_update_callbacks(redis, result).await
    }

    async fn run_update_callbacks(
        &self,
        redis: &mut ConnectionManager,
        result: AccountSaveResult,
    ) -> AppResult<AccountSaveResult> {
        if result.saved {
            self.updated(redis).await?;
            if result.indexable_changed {
                self.enqueue_update_public_statuses_index(redis).await?;
            }
        }
        Ok(result)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AccountSaveResult {
    pub saved: bool,
    pub indexable_changed: bool,
    pub discoverable_changed: bool,
}

impl AccountRow {
    pub fn blank() -> AccountRow {
        AccountRow {
            id: 0,
            username: String::new(),
            domain: None,
            display_name: String::new(),
            note: String::new(),
            uri: String::new(),
            url: None,
            actor_type: None,
            id_scheme: Some(ID_SCHEME_NUMERIC),
            protocol: 0,
            locked: false,
            memorial: false,
            discoverable: None,
            indexable: false,
            hide_collections: None,
            trendable: None,
            moved_to_account_id: None,
            suspended_at: None,
            requested_deletion_at: None,
            suspension_origin: None,
            silenced_at: None,
            sensitized_at: None,
            last_webfingered_at: None,
            attribution_domains: Some(Vec::new()),
            also_known_as: None,
            inbox_url: String::new(),
            shared_inbox_url: String::new(),
            outbox_url: String::new(),
            followers_url: String::new(),
            following_url: String::new(),
            featured_collection_url: None,
            collections_url: None,
            public_key: String::new(),
            private_key: None,
            feature_approval_policy: 0,
            fields: None,
            created_at: chrono::Utc::now().naive_utc(),
            updated_at: chrono::Utc::now().naive_utc(),
            requested_review_at: None,
            reviewed_at: None,
            avatar_content_type: None,
            avatar_description: String::new(),
            avatar_file_name: None,
            avatar_file_size: None,
            avatar_remote_url: None,
            avatar_storage_schema_version: None,
            avatar_updated_at: None,
            header_content_type: None,
            header_description: String::new(),
            header_file_name: None,
            header_file_size: None,
            header_remote_url: String::new(),
            header_storage_schema_version: None,
            header_updated_at: None,
            show_featured: true,
            show_media: true,
            show_media_replies: true,
        }
    }

    pub async fn suspend(
        &mut self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
        suspended_at: chrono::NaiveDateTime,
        origin: SuspensionOrigin,
        block_email: bool,
    ) -> AppResult<()> {
        let mut transaction = pool.begin().await?;

        sqlx::query(
            "INSERT INTO account_deletion_requests (account_id, created_at, updated_at) \
             VALUES ($1, (now() AT TIME ZONE 'UTC'), (now() AT TIME ZONE 'UTC'))",
        )
        .bind(self.id)
        .execute(&mut *transaction)
        .await?;

        sqlx::query(
            "UPDATE accounts SET suspended_at = $2, suspension_origin = $3, \
             updated_at = (now() AT TIME ZONE 'UTC') WHERE id = $1",
        )
        .bind(self.id)
        .bind(suspended_at)
        .bind(origin.as_i32())
        .execute(&mut *transaction)
        .await?;

        if block_email {
            create_canonical_email_block(&mut transaction, self.id, self.is_local()).await?;
        }

        transaction.commit().await?;

        self.suspended_at = Some(suspended_at);
        self.suspension_origin = Some(origin.as_i32());
        self.updated(redis).await?;

        if self.is_local() {
            let payload = serde_json::json!({ "event": "kill" }).to_string();
            redis::cmd("PUBLISH")
                .arg(format!("timeline:system:{}", self.id))
                .arg(payload)
                .query_async::<()>(redis)
                .await?;
        }
        Ok(())
    }

    pub async fn mark_deleted(
        &mut self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
        requested_at: chrono::NaiveDateTime,
    ) -> AppResult<()> {
        let mut transaction = pool.begin().await?;

        sqlx::query(
            "INSERT INTO account_deletion_requests (account_id, created_at, updated_at) \
             VALUES ($1, (now() AT TIME ZONE 'UTC'), (now() AT TIME ZONE 'UTC'))",
        )
        .bind(self.id)
        .execute(&mut *transaction)
        .await?;

        sqlx::query(
            "UPDATE accounts SET requested_deletion_at = $2, \
             updated_at = (now() AT TIME ZONE 'UTC') WHERE id = $1",
        )
        .bind(self.id)
        .bind(requested_at)
        .execute(&mut *transaction)
        .await?;

        transaction.commit().await?;
        self.requested_deletion_at = Some(requested_at);
        self.updated(redis).await?;

        if self.is_local() {
            let payload = serde_json::json!({ "event": "kill" }).to_string();
            redis::cmd("PUBLISH")
                .arg(format!("timeline:system:{}", self.id))
                .arg(payload)
                .query_async::<()>(redis)
                .await?;
        }
        Ok(())
    }

    pub async fn unsuspend(
        &mut self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
    ) -> AppResult<()> {
        let mut transaction = pool.begin().await?;

        sqlx::query("DELETE FROM account_deletion_requests WHERE account_id = $1")
            .bind(self.id)
            .execute(&mut *transaction)
            .await?;

        sqlx::query(
            "UPDATE accounts SET suspended_at = NULL, suspension_origin = NULL, \
             updated_at = (now() AT TIME ZONE 'UTC') WHERE id = $1",
        )
        .bind(self.id)
        .execute(&mut *transaction)
        .await?;

        if self.is_local() {
            sqlx::query("DELETE FROM canonical_email_blocks WHERE reference_account_id = $1")
                .bind(self.id)
                .execute(&mut *transaction)
                .await?;
        }

        transaction.commit().await?;
        self.suspended_at = None;
        self.suspension_origin = None;
        self.updated(redis).await?;
        Ok(())
    }

    pub async fn set_tags_as_strings(&self, pool: &PgPool, tag_names: &[String]) -> AppResult<()> {
        let wanted = crate::models::tag::TagRow::find_or_create_by_names(pool, tag_names).await?;
        self.set_tags(pool, &wanted).await
    }

    pub async fn set_tags_as_strings_indexed(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
        tag_names: &[String],
    ) -> AppResult<()> {
        let wanted =
            crate::models::tag::TagRow::find_or_create_by_names_indexed(pool, redis, tag_names)
                .await?;
        self.set_tags(pool, &wanted).await
    }

    async fn set_tags(
        &self,
        pool: &PgPool,
        wanted: &[crate::models::tag::TagRow],
    ) -> AppResult<()> {
        let wanted_names: Vec<String> = wanted.iter().map(|tag| tag.name.clone()).collect();

        let current: Vec<(i64, String)> = sqlx::query_as(
            "SELECT tags.id, tags.name FROM tags \
             JOIN accounts_tags ON accounts_tags.tag_id = tags.id \
             WHERE accounts_tags.account_id = $1",
        )
        .bind(self.id)
        .fetch_all(pool)
        .await?;

        for (tag_id, name) in &current {
            if !wanted_names.contains(name) {
                sqlx::query("DELETE FROM accounts_tags WHERE account_id = $1 AND tag_id = $2")
                    .bind(self.id)
                    .bind(tag_id)
                    .execute(pool)
                    .await?;
            }
        }

        let current_names: Vec<&String> = current.iter().map(|(_, name)| name).collect();
        for tag in wanted {
            if !current_names.contains(&&tag.name) {
                sqlx::query(
                    "INSERT INTO accounts_tags (account_id, tag_id) VALUES ($1, $2) \
                     ON CONFLICT DO NOTHING",
                )
                .bind(self.id)
                .bind(tag.id)
                .execute(pool)
                .await?;
            }
        }
        Ok(())
    }

    pub async fn silence(
        &mut self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
        date: chrono::NaiveDateTime,
    ) -> AppResult<()> {
        sqlx::query(
            "UPDATE accounts SET silenced_at = $2, updated_at = (now() AT TIME ZONE 'UTC') \
             WHERE id = $1",
        )
        .bind(self.id)
        .bind(date)
        .execute(pool)
        .await?;
        self.silenced_at = Some(date);
        self.updated(redis).await?;
        Ok(())
    }

    pub async fn unsilence(
        &mut self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
    ) -> AppResult<()> {
        sqlx::query(
            "UPDATE accounts SET silenced_at = NULL, updated_at = (now() AT TIME ZONE 'UTC') \
             WHERE id = $1",
        )
        .bind(self.id)
        .execute(pool)
        .await?;
        self.silenced_at = None;
        self.updated(redis).await?;
        Ok(())
    }

    pub async fn sensitize(
        &mut self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
        date: chrono::NaiveDateTime,
    ) -> AppResult<()> {
        sqlx::query(
            "UPDATE accounts SET sensitized_at = $2, updated_at = (now() AT TIME ZONE 'UTC') \
             WHERE id = $1",
        )
        .bind(self.id)
        .bind(date)
        .execute(pool)
        .await?;
        self.sensitized_at = Some(date);
        self.updated(redis).await?;
        Ok(())
    }

    pub async fn unsensitize(
        &mut self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
    ) -> AppResult<()> {
        sqlx::query(
            "UPDATE accounts SET sensitized_at = NULL, updated_at = (now() AT TIME ZONE 'UTC') \
             WHERE id = $1",
        )
        .bind(self.id)
        .execute(pool)
        .await?;
        self.sensitized_at = None;
        self.updated(redis).await?;
        Ok(())
    }

    pub fn clear_avatar(&mut self) {
        self.avatar_content_type = None;
        self.avatar_file_name = None;
        self.avatar_file_size = None;
        self.avatar_updated_at = None;
    }

    pub fn clear_header(&mut self) {
        self.header_content_type = None;
        self.header_file_name = None;
        self.header_file_size = None;
        self.header_updated_at = None;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaKind {
    Avatar,
    Header,
}

pub struct StagedMedia {
    pub kind: MediaKind,
    pub directory: tempfile::TempDir,
    pub path: std::path::PathBuf,
}

pub struct MediaAssignment {
    pub staged: Option<StagedMedia>,
    pub raised: Option<crate::models::concerns::remotable::Error>,
}

pub async fn assign_remote_media(
    row: &mut AccountRow,
    kind: MediaKind,
    url: Option<&str>,
    limit: usize,
    fetch: crate::models::concerns::remotable::Fetch<'_>,
) -> MediaAssignment {
    use crate::models::concerns::remotable;

    let (current_url, file_name) = match kind {
        MediaKind::Avatar => (row.avatar_remote_url.clone(), row.avatar_file_name.clone()),
        MediaKind::Header => (
            Some(row.header_remote_url.clone()).filter(|url| !url.is_empty()),
            row.header_file_name.clone(),
        ),
    };

    if !remotable::should_download(current_url.as_deref(), url, file_name.as_deref()) {
        return MediaAssignment {
            staged: None,
            raised: None,
        };
    }

    match kind {
        MediaKind::Avatar => row.avatar_remote_url = url.map(str::to_owned),
        MediaKind::Header => row.header_remote_url = url.unwrap_or_default().to_owned(),
    }

    let outcome = remotable::download(url, limit, false, fetch).await;
    match outcome {
        remotable::Outcome::Skipped(_) => MediaAssignment {
            staged: None,
            raised: None,
        },
        remotable::Outcome::Downloaded(staged) => {
            let Ok((directory, path, detected)) = staged.write_to_tempdir().await else {
                return MediaAssignment {
                    staged: None,
                    raised: None,
                };
            };
            let Ok(prepared) =
                crate::models::concerns::attachmentable::prepare_attachment_detached(
                    &path,
                    &staged.original_filename,
                    &detected,
                )
                .await
            else {
                clear_media(row, kind);
                return MediaAssignment {
                    staged: None,
                    raised: None,
                };
            };
            let path = path
                .parent()
                .expect("staged file has a parent")
                .join(&prepared.file_name);
            let _ =
                tokio::fs::rename(directory.path().join(&staged.original_filename), &path).await;
            match kind {
                MediaKind::Avatar => {
                    row.avatar_content_type = Some(prepared.content_type);
                    row.avatar_file_name = Some(prepared.file_name);
                    row.avatar_file_size = Some(prepared.file_size);
                    row.avatar_updated_at = Some(chrono::Utc::now().naive_utc());
                    row.avatar_storage_schema_version = Some(1);
                }
                MediaKind::Header => {
                    row.header_content_type = Some(prepared.content_type);
                    row.header_file_name = Some(prepared.file_name);
                    row.header_file_size = Some(prepared.file_size);
                    row.header_updated_at = Some(chrono::Utc::now().naive_utc());
                    row.header_storage_schema_version = Some(1);
                }
            }
            MediaAssignment {
                staged: Some(StagedMedia {
                    kind,
                    directory,
                    path,
                }),
                raised: None,
            }
        }
        outcome => {
            if file_name.is_some_and(|name| !is_blank(&name)) {
                clear_media(row, kind);
            }
            MediaAssignment {
                staged: None,
                raised: outcome.raised(),
            }
        }
    }
}

pub async fn assign_local_media(
    row: &mut AccountRow,
    kind: MediaKind,
    source: &std::path::Path,
    original_filename: &str,
) -> Result<StagedMedia, AppError> {
    let (attribute, limit, allowed) = match kind {
        MediaKind::Avatar => ("avatar", AVATAR_LIMIT, AVATAR_IMAGE_MIME_TYPES),
        MediaKind::Header => ("header", HEADER_LIMIT, HEADER_IMAGE_MIME_TYPES),
    };

    let directory = tempfile::tempdir()
        .map_err(|error| AppError::Internal(format!("{attribute} staging: {error}")))?;
    let path = directory.path().join(original_filename);
    let size = tokio::fs::copy(source, &path)
        .await
        .map_err(|error| AppError::Internal(format!("{attribute} staging: {error}")))?;

    let detected = crate::support::paperclip::content_type_detector::detect_detached(&path).await;

    let mut errors: Vec<AccountError> = Vec::new();
    if !allowed.contains(&detected.as_str()) {
        errors.push(AccountError {
            attribute: content_type_attribute(kind),
            kind: AccountErrorKind::Invalid,
        });
        errors.push(AccountError {
            attribute,
            kind: AccountErrorKind::Invalid,
        });
    }
    if size as i64 >= limit {
        errors.push(AccountError {
            attribute,
            kind: AccountErrorKind::TooLarge(limit),
        });
        errors.push(AccountError {
            attribute: file_size_attribute(kind),
            kind: AccountErrorKind::TooLarge(limit),
        });
    }
    if !errors.is_empty() {
        return Err(record_invalid(&errors));
    }

    let prepared = crate::models::concerns::attachmentable::prepare_attachment_detached(
        &path,
        original_filename,
        &detected,
    )
    .await
    .map_err(|error| match error {
        crate::models::concerns::attachmentable::Error::Dimensions(message) => {
            AppError::RawValidation(message)
        }
        crate::models::concerns::attachmentable::Error::SpoofedMediaType => {
            record_invalid(&[AccountError {
                attribute,
                kind: AccountErrorKind::SpoofedMediaType,
            }])
        }
        crate::models::concerns::attachmentable::Error::NoFileName => {
            record_invalid(&[AccountError {
                attribute,
                kind: AccountErrorKind::Blank,
            }])
        }
    })?;

    let path = path
        .parent()
        .expect("staged file has a parent")
        .join(&prepared.file_name);
    let _ = tokio::fs::rename(directory.path().join(original_filename), &path).await;

    match kind {
        MediaKind::Avatar => {
            row.avatar_content_type = Some(prepared.content_type);
            row.avatar_file_name = Some(prepared.file_name);
            row.avatar_file_size = Some(prepared.file_size);
            row.avatar_updated_at = Some(chrono::Utc::now().naive_utc());
            row.avatar_storage_schema_version = Some(1);
            row.avatar_remote_url = None;
        }
        MediaKind::Header => {
            row.header_content_type = Some(prepared.content_type);
            row.header_file_name = Some(prepared.file_name);
            row.header_file_size = Some(prepared.file_size);
            row.header_updated_at = Some(chrono::Utc::now().naive_utc());
            row.header_storage_schema_version = Some(1);
            row.header_remote_url = String::new();
        }
    }

    Ok(StagedMedia {
        kind,
        directory,
        path,
    })
}

fn content_type_attribute(kind: MediaKind) -> &'static str {
    match kind {
        MediaKind::Avatar => "avatar_content_type",
        MediaKind::Header => "header_content_type",
    }
}

fn file_size_attribute(kind: MediaKind) -> &'static str {
    match kind {
        MediaKind::Avatar => "avatar_file_size",
        MediaKind::Header => "header_file_size",
    }
}

pub fn clear_media(row: &mut AccountRow, kind: MediaKind) {
    match kind {
        MediaKind::Avatar => row.clear_avatar(),
        MediaKind::Header => row.clear_header(),
    }
}

pub async fn write_staged_media(
    row: &AccountRow,
    staged: &StagedMedia,
    storage: &crate::models::concerns::attachmentable::Storage<'_>,
) -> Result<(), crate::support::paperclip::write::Error> {
    let attachment = match staged.kind {
        MediaKind::Avatar => row.avatar_attachment(),
        MediaKind::Header => row.header_attachment(),
    };
    let processed =
        crate::support::paperclip::write::process_detached(&attachment, &staged.path).await?;
    crate::support::paperclip::write::save(&attachment, storage.options, &processed, storage.store)
        .await
}

async fn create_canonical_email_block(
    transaction: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    account_id: i64,
    is_local: bool,
) -> AppResult<()> {
    if !is_local {
        return Ok(());
    }
    let email: Option<String> = sqlx::query_scalar("SELECT email FROM users WHERE account_id = $1")
        .bind(account_id)
        .fetch_optional(&mut **transaction)
        .await?
        .flatten();
    let Some(email) = email.filter(|email| !email.is_empty()) else {
        return Ok(());
    };

    let canonical = crate::models::canonical_email::canonicalize_email(&email);
    let digest = crate::models::canonical_email_block::digest(&canonical);

    let _ = sqlx::query(
        "INSERT INTO canonical_email_blocks (canonical_email_hash, reference_account_id, \
         created_at, updated_at) \
         VALUES ($1, $2, (now() AT TIME ZONE 'UTC'), (now() AT TIME ZONE 'UTC')) \
         ON CONFLICT (canonical_email_hash) DO NOTHING",
    )
    .bind(&digest)
    .bind(account_id)
    .execute(&mut **transaction)
    .await?;
    Ok(())
}

async fn username_exists(pool: &PgPool, username: &str, domain: Option<&str>) -> AppResult<bool> {
    crate::validators::unique_username::is_taken_db(pool, Some(username), domain, None).await
}

async fn username_exists_excluding(
    pool: &PgPool,
    username: &str,
    domain: Option<&str>,
    id: i64,
) -> AppResult<bool> {
    crate::validators::unique_username::is_taken_db(pool, Some(username), domain, Some(id)).await
}

async fn is_username_reserved(pool: &PgPool, username: &str) -> AppResult<bool> {
    crate::validators::unreserved_username::is_reserved_db(pool, Some(username)).await
}

async fn insert_account<'e, E>(executor: E, row: &AccountRow) -> Result<AccountRow, sqlx::Error>
where
    E: sqlx::Executor<'e, Database = sqlx::Postgres>,
{
    let sql = format!(
        "INSERT INTO accounts (username, domain, display_name, note, uri, url, actor_type, \
             locked, discoverable, indexable, hide_collections, inbox_url, shared_inbox_url, \
             outbox_url, followers_url, following_url, featured_collection_url, fields, \
             also_known_as, attribution_domains, public_key, created_at, updated_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, \
             $17, $18, $19, $20, $21, (now() AT TIME ZONE 'UTC'), (now() AT TIME ZONE 'UTC')) \
             RETURNING {COLUMNS}"
    );

    sqlx::query_as::<_, AccountRow>(sqlx::AssertSqlSafe(&*sql))
        .bind(&row.username)
        .bind(&row.domain)
        .bind(&row.display_name)
        .bind(&row.note)
        .bind(Some(&row.uri).filter(|uri| !uri.is_empty()))
        .bind(&row.url)
        .bind(&row.actor_type)
        .bind(row.locked)
        .bind(row.discoverable)
        .bind(row.indexable)
        .bind(row.hide_collections)
        .bind(&row.inbox_url)
        .bind(&row.shared_inbox_url)
        .bind(&row.outbox_url)
        .bind(&row.followers_url)
        .bind(&row.following_url)
        .bind(&row.featured_collection_url)
        .bind(&row.fields)
        .bind(row.also_known_as.as_deref())
        .bind(row.attribution_domains.as_deref())
        .bind(&row.public_key)
        .fetch_one(executor)
        .await
}

async fn update_account(pool: &PgPool, row: &AccountRow) -> AppResult<bool> {
    let done = sqlx::query(
        "UPDATE accounts SET username = $2, domain = $3, display_name = $4, note = $5, \
         uri = $6, url = $7, actor_type = $8, locked = $9, discoverable = $10, indexable = $11, \
         hide_collections = $12, inbox_url = $13, shared_inbox_url = $14, outbox_url = $15, \
         followers_url = $16, following_url = $17, featured_collection_url = $18, fields = $19, \
         also_known_as = $20, attribution_domains = $21, avatar_description = $22, \
         header_description = $23, show_media = $24, show_media_replies = $25, \
         show_featured = $26, avatar_content_type = $27, avatar_file_name = $28, \
         avatar_file_size = $29, avatar_updated_at = $30, avatar_storage_schema_version = $31, \
         header_content_type = $32, header_file_name = $33, header_file_size = $34, \
         header_updated_at = $35, header_storage_schema_version = $36, \
         avatar_remote_url = $37, header_remote_url = $38, \
         updated_at = (now() AT TIME ZONE 'UTC') \
         WHERE id = $1",
    )
    .bind(row.id)
    .bind(&row.username)
    .bind(&row.domain)
    .bind(&row.display_name)
    .bind(&row.note)
    .bind(Some(&row.uri).filter(|uri| !uri.is_empty()))
    .bind(&row.url)
    .bind(&row.actor_type)
    .bind(row.locked)
    .bind(row.discoverable)
    .bind(row.indexable)
    .bind(row.hide_collections)
    .bind(&row.inbox_url)
    .bind(&row.shared_inbox_url)
    .bind(&row.outbox_url)
    .bind(&row.followers_url)
    .bind(&row.following_url)
    .bind(&row.featured_collection_url)
    .bind(&row.fields)
    .bind(row.also_known_as.as_deref())
    .bind(row.attribution_domains.as_deref())
    .bind(&row.avatar_description)
    .bind(&row.header_description)
    .bind(row.show_media)
    .bind(row.show_media_replies)
    .bind(row.show_featured)
    .bind(&row.avatar_content_type)
    .bind(&row.avatar_file_name)
    .bind(row.avatar_file_size)
    .bind(row.avatar_updated_at)
    .bind(row.avatar_storage_schema_version)
    .bind(&row.header_content_type)
    .bind(&row.header_file_name)
    .bind(row.header_file_size)
    .bind(row.header_updated_at)
    .bind(row.header_storage_schema_version)
    .bind(&row.avatar_remote_url)
    .bind(&row.header_remote_url)
    .execute(pool)
    .await?;
    Ok(done.rows_affected() > 0)
}

const FULL_ASSIGNMENTS: &str = "username = $2, domain = $3, display_name = $4, note = $5, \
     uri = $6, url = $7, actor_type = $8, protocol = $9, locked = $10, memorial = $11, \
     discoverable = $12, indexable = $13, hide_collections = $14, moved_to_account_id = $15, \
     suspended_at = $16, suspension_origin = $17, silenced_at = $18, last_webfingered_at = $19, \
     attribution_domains = $20, also_known_as = $21, inbox_url = $22, shared_inbox_url = $23, \
     outbox_url = $24, followers_url = $25, following_url = $26, featured_collection_url = $27, \
     collections_url = $28, public_key = $29, feature_approval_policy = $30, fields = $31, \
     avatar_remote_url = $32, avatar_description = $33, avatar_file_name = $34, \
     header_remote_url = $35, header_description = $36, header_file_name = $37, \
     show_featured = $38, show_media = $39, show_media_replies = $40, created_at = $41";

fn bind_full<'q, O>(
    query: sqlx::query::QueryAs<'q, sqlx::Postgres, O, sqlx::postgres::PgArguments>,
    row: &'q AccountRow,
) -> sqlx::query::QueryAs<'q, sqlx::Postgres, O, sqlx::postgres::PgArguments> {
    query
        .bind(&row.username)
        .bind(&row.domain)
        .bind(&row.display_name)
        .bind(&row.note)
        .bind(Some(&row.uri).filter(|uri| !uri.is_empty()))
        .bind(&row.url)
        .bind(&row.actor_type)
        .bind(row.protocol)
        .bind(row.locked)
        .bind(row.memorial)
        .bind(row.discoverable)
        .bind(row.indexable)
        .bind(row.hide_collections)
        .bind(row.moved_to_account_id)
        .bind(row.suspended_at)
        .bind(row.suspension_origin)
        .bind(row.silenced_at)
        .bind(row.last_webfingered_at)
        .bind(row.attribution_domains.as_deref())
        .bind(row.also_known_as.as_deref())
        .bind(&row.inbox_url)
        .bind(&row.shared_inbox_url)
        .bind(&row.outbox_url)
        .bind(&row.followers_url)
        .bind(&row.following_url)
        .bind(&row.featured_collection_url)
        .bind(&row.collections_url)
        .bind(&row.public_key)
        .bind(row.feature_approval_policy)
        .bind(&row.fields)
        .bind(&row.avatar_remote_url)
        .bind(&row.avatar_description)
        .bind(&row.avatar_file_name)
        .bind(&row.header_remote_url)
        .bind(&row.header_description)
        .bind(&row.header_file_name)
        .bind(row.show_featured)
        .bind(row.show_media)
        .bind(row.show_media_replies)
        .bind(row.created_at)
}

/// [`AccountRow::updated`] for an account written by id.
pub async fn updated(redis: &mut ConnectionManager, id: i64, local: bool) -> AppResult<()> {
    crate::support::chewy::strategy::mastodon::update(
        redis,
        crate::config::chewy::enabled_from_process(),
        crate::app::chewy::Index::Accounts,
        &[id],
    )
    .await?;
    if local {
        crate::app::workers::perform_async(
            redis,
            crate::app::workers::trigger_webhook(),
            vec![
                serde_json::Value::from("account.updated"),
                serde_json::Value::from("Account"),
                serde_json::Value::from(id),
            ],
        )
        .await?;
    }
    Ok(())
}

pub async fn insert_full(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    row: &mut AccountRow,
) -> AppResult<()> {
    row.prepare_contents();
    row.normalize_domain()?;

    let username_taken = username_exists(pool, &row.username, row.domain.as_deref()).await?;
    let username_reserved = is_username_reserved(pool, &row.username).await?;
    let errors = row.validate(
        true,
        AccountChanges::all(),
        username_taken,
        username_reserved,
        false,
    );
    if let Some(error) = errors.first() {
        return Err(AppError::Validation(format!(
            "{} {}",
            error.attribute,
            error.kind.name()
        )));
    }

    let sql = format!(
        "INSERT INTO accounts (id, {}, updated_at) \
         VALUES (COALESCE($1, timestamp_id('accounts')), {}, (now() AT TIME ZONE 'UTC')) \
         RETURNING {COLUMNS}",
        FULL_ASSIGNMENTS
            .split(", ")
            .map(|pair| pair.split_once(" = ").expect("assignment").0)
            .collect::<Vec<_>>()
            .join(", "),
        (2..=41)
            .map(|index| format!("${index}"))
            .collect::<Vec<_>>()
            .join(", "),
    );

    let saved = crate::support::snowflake::insert_with_snowflake(None, |id| {
        let row = row.clone();
        let sql = sql.clone();
        async move {
            bind_full(
                sqlx::query_as::<_, AccountRow>(sqlx::AssertSqlSafe(&*sql)).bind(id),
                &row,
            )
            .fetch_one(pool)
            .await
        }
    })
    .await
    .map_err(AppError::Db)?;

    *row = saved;
    crate::models::concerns::domain_materializable::after_create_commit(
        pool,
        redis,
        row.domain.as_deref(),
    )
    .await
}

/// `valid?` on update, after the `before_validation` callbacks.
async fn update_errors(pool: &PgPool, row: &mut AccountRow) -> AppResult<Vec<AccountError>> {
    row.prepare_contents();
    row.normalize_domain()?;

    let username_taken =
        username_exists_excluding(pool, &row.username, row.domain.as_deref(), row.id).await?;
    let username_reserved = is_username_reserved(pool, &row.username).await?;
    Ok(row.validate(
        false,
        AccountChanges::all(),
        username_taken,
        username_reserved,
        false,
    ))
}

pub async fn update_full(pool: &PgPool, row: &mut AccountRow) -> AppResult<()> {
    if let Some(error) = update_errors(pool, row).await?.first() {
        return Err(AppError::Validation(format!(
            "{} {}",
            error.attribute,
            error.kind.name()
        )));
    }
    persist_full(pool, row).await
}

async fn persist_full(pool: &PgPool, row: &mut AccountRow) -> AppResult<()> {
    let sql = format!(
        "UPDATE accounts SET {FULL_ASSIGNMENTS}, updated_at = (now() AT TIME ZONE 'UTC') \
         WHERE id = $1 RETURNING {COLUMNS}"
    );
    let saved = bind_full(
        sqlx::query_as::<_, AccountRow>(sqlx::AssertSqlSafe(&*sql)).bind(row.id),
        row,
    )
    .fetch_one(pool)
    .await?;
    *row = saved;
    Ok(())
}

/// `save_with_optional_media!`: an invalid avatar or header is dropped, and the save retried.
pub async fn save_full_with_optional_media(pool: &PgPool, row: &mut AccountRow) -> AppResult<()> {
    let errors = update_errors(pool, row).await?;
    if errors.is_empty() {
        return persist_full(pool, row).await;
    }
    for error in &errors {
        match error.attribute {
            "avatar" => row.clear_avatar(),
            "header" => row.clear_header(),
            _ => {}
        }
    }
    update_full(pool, row).await
}

impl AccountRow {
    pub fn acct(&self) -> String {
        match &self.domain {
            None => self.username.clone(),
            Some(domain) => format!("{}@{domain}", self.username),
        }
    }

    pub fn pretty_acct(&self) -> String {
        match &self.domain {
            None => self.username.clone(),
            Some(domain) => format!(
                "{}@{}",
                self.username,
                crate::vendor::idna2003::to_unicode(domain)
            ),
        }
    }
}

pub const DESTROY_OWNED_TABLES: [&str; 22] = [
    "account_moderation_notes",
    "account_notes",
    "account_pins",
    "account_warnings",
    "admin_action_logs",
    "account_aliases",
    "bookmarks",
    "account_conversations",
    "favourites",
    "featured_tags",
    "list_accounts",
    "instance_moderation_notes",
    "mentions",
    "account_migrations",
    "notification_permissions",
    "notification_requests",
    "notifications",
    "report_notes",
    "scheduled_statuses",
    "status_pins",
    "keypairs",
    "email_subscriptions",
];

pub const DESTROY_OWNED_SINGULAR_TABLES: [&str; 4] = [
    "account_deletion_requests",
    "follow_recommendation_suppressions",
    "notification_policies",
    "account_statuses_cleanup_policies",
];

pub const DESTROY_TARGET_TABLES: [&str; 4] = [
    "account_warnings",
    "account_notes",
    "account_moderation_notes",
    "reports",
];

pub async fn destroy(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    storage: &crate::models::concerns::attachmentable::Storage<'_>,
    row: &AccountRow,
) -> AppResult<()> {
    let mut items = OwnedBatches::new(
        pool,
        row.id,
        "collection_items",
        crate::models::collection_item::COLUMNS,
    );
    while let Some(batch) = items
        .next(|item: &crate::models::collection_item::CollectionItem| item.id)
        .await?
    {
        for item in batch {
            item.destroy(pool).await?;
        }
    }

    let mut collections = OwnedBatches::new(
        pool,
        row.id,
        "collections",
        crate::models::collection::COLUMNS,
    );
    while let Some(batch) = collections
        .next(|collection: &crate::models::collection::Collection| collection.id)
        .await?
    {
        for collection in batch {
            collection.destroy(pool).await?;
        }
    }

    let mut filters = OwnedBatches::new(
        pool,
        row.id,
        "custom_filters",
        crate::models::custom_filter::FILTER_COLUMNS,
    );
    while let Some(batch) = filters
        .next(|filter: &crate::models::custom_filter::CustomFilter| filter.id)
        .await?
    {
        for filter in batch {
            filter.destroy(pool, redis).await?;
        }
    }

    let mut lists = OwnedBatches::new(pool, row.id, "lists", crate::models::list::COLUMNS);
    while let Some(batch) = lists
        .next(|list: &crate::models::list::List| list.id)
        .await?
    {
        for list in batch {
            list.destroy(pool, redis).await?;
        }
    }

    let mut attachments = OwnedBatches::new(
        pool,
        row.id,
        "media_attachments",
        crate::models::media_attachment::COLUMNS,
    );
    while let Some(batch) = attachments
        .next(|attachment: &crate::models::media_attachment::MediaAttachmentRow| attachment.id)
        .await?
    {
        for attachment in batch {
            attachment.destroy(pool, redis, storage).await?;
        }
    }

    let mut polls = OwnedBatches::new(pool, row.id, "polls", crate::models::poll::COLUMNS);
    while let Some(batch) = polls
        .next(|poll: &crate::models::poll::PollRow| poll.id)
        .await?
    {
        for poll in batch {
            poll.destroy(pool, redis).await?;
        }
    }

    let author_local = row.is_local();
    let mut statuses = OwnedBatches::new(pool, row.id, "statuses", crate::models::status::COLUMNS);
    while let Some(batch) = statuses
        .next(|status: &crate::models::status::StatusRow| status.id)
        .await?
    {
        for status in batch {
            status.destroy_with(pool, redis, author_local).await?;
        }
    }

    sqlx::query(
        "DELETE FROM report_notes WHERE report_id IN (SELECT id FROM reports WHERE account_id = $1)",
    )
    .bind(row.id)
    .execute(pool)
    .await?;

    for table in DESTROY_OWNED_TABLES
        .into_iter()
        .chain(DESTROY_OWNED_SINGULAR_TABLES)
        .chain(["reports"])
    {
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "DELETE FROM {table} WHERE account_id = $1"
        )))
        .bind(row.id)
        .execute(pool)
        .await?;
    }

    for table in DESTROY_TARGET_TABLES {
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "DELETE FROM {table} WHERE target_account_id = $1"
        )))
        .bind(row.id)
        .execute(pool)
        .await?;
    }

    sqlx::query("DELETE FROM bulk_imports WHERE account_id = $1")
        .bind(row.id)
        .execute(pool)
        .await?;

    let user_ids: Vec<i64> = sqlx::query_scalar("SELECT id FROM users WHERE account_id = $1")
        .bind(row.id)
        .fetch_all(pool)
        .await?;
    for user_id in user_ids {
        crate::models::session_activation::destroy_all(pool, redis, user_id).await?;
        for table in [
            "login_activities",
            "markers",
            "webauthn_credentials",
            "user_invite_requests",
        ] {
            sqlx::query(sqlx::AssertSqlSafe(format!(
                "DELETE FROM {table} WHERE user_id = $1"
            )))
            .bind(user_id)
            .execute(pool)
            .await?;
        }
        sqlx::query("DELETE FROM users WHERE id = $1")
            .bind(user_id)
            .execute(pool)
            .await?;
    }

    sqlx::query("DELETE FROM accounts_tags WHERE account_id = $1")
        .bind(row.id)
        .execute(pool)
        .await?;

    sqlx::query("DELETE FROM accounts WHERE id = $1")
        .bind(row.id)
        .execute(pool)
        .await?;

    let _ = crate::support::paperclip::write::destroy(
        &row.avatar_attachment(),
        storage.options,
        storage.store,
    )
    .await;
    let _ = crate::support::paperclip::write::destroy(
        &row.header_attachment(),
        storage.options,
        storage.store,
    )
    .await;

    Ok(())
}

const DESTROY_BATCH_SIZE: i64 = 1000;

struct OwnedBatches<'a> {
    pool: &'a PgPool,
    account_id: i64,
    table: &'static str,
    columns: &'static str,
    after: i64,
}

impl<'a> OwnedBatches<'a> {
    fn new(pool: &'a PgPool, account_id: i64, table: &'static str, columns: &'static str) -> Self {
        Self {
            pool,
            account_id,
            table,
            columns,
            after: i64::MIN,
        }
    }

    async fn next<T>(&mut self, id: impl Fn(&T) -> i64) -> AppResult<Option<Vec<T>>>
    where
        T: for<'r> sqlx::FromRow<'r, sqlx::postgres::PgRow> + Send + Unpin,
    {
        let rows: Vec<T> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {} FROM {} WHERE account_id = $1 AND id > $2 ORDER BY id ASC LIMIT $3",
            self.columns, self.table
        )))
        .bind(self.account_id)
        .bind(self.after)
        .bind(DESTROY_BATCH_SIZE)
        .fetch_all(self.pool)
        .await?;
        let Some(last) = rows.last() else {
            return Ok(None);
        };
        self.after = id(last);
        Ok(Some(rows))
    }
}
