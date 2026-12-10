use crate::vendor::ruby_string::is_blank;
use sha2::{Digest, Sha256};

use crate::vendor::addressable_host;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Silence,
    Suspend,
    Noop,
}

impl Severity {
    pub fn as_i32(self) -> i32 {
        match self {
            Self::Silence => 0,
            Self::Suspend => 1,
            Self::Noop => 2,
        }
    }

    pub fn from_i32(value: i32) -> Option<Self> {
        match value {
            0 => Some(Self::Silence),
            1 => Some(Self::Suspend),
            2 => Some(Self::Noop),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Silence => "silence",
            Self::Suspend => "suspend",
            Self::Noop => "noop",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "silence" => Some(Self::Silence),
            "suspend" => Some(Self::Suspend),
            "noop" => Some(Self::Noop),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Policy {
    Suspend,
    Silence,
    RejectMedia,
    RejectReports,
}

impl Policy {
    pub fn name(self) -> &'static str {
        match self {
            Self::Suspend => "suspend",
            Self::Silence => "silence",
            Self::RejectMedia => "reject_media",
            Self::RejectReports => "reject_reports",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DomainBlock {
    pub domain: String,
    pub severity: Severity,
    pub reject_media: bool,
    pub reject_reports: bool,
    pub obfuscate: bool,
}

impl DomainBlock {
    pub fn new(domain: impl Into<String>, severity: Severity) -> Self {
        Self {
            domain: domain.into(),
            severity,
            reject_media: false,
            reject_reports: false,
            obfuscate: false,
        }
    }

    pub fn is_silence(&self) -> bool {
        self.severity == Severity::Silence
    }

    pub fn is_suspend(&self) -> bool {
        self.severity == Severity::Suspend
    }

    pub fn is_noop(&self) -> bool {
        self.severity == Severity::Noop
    }

    pub fn policies(&self) -> Vec<Policy> {
        if self.is_suspend() {
            return vec![Policy::Suspend];
        }

        let mut policies = Vec::new();

        if self.is_silence() {
            policies.push(Policy::Silence);
        }

        if self.reject_media {
            policies.push(Policy::RejectMedia);
        }

        if self.reject_reports {
            policies.push(Policy::RejectReports);
        }

        policies
    }

    pub fn stricter_than(&self, other: &DomainBlock) -> bool {
        if self.is_suspend() {
            return true;
        }

        if other.is_suspend() && (self.is_silence() || self.is_noop()) {
            return false;
        }

        if other.is_silence() && self.is_noop() {
            return false;
        }

        (self.reject_media || !other.reject_media) && (self.reject_reports || !other.reject_reports)
    }

    pub fn public_domain(&self) -> String {
        if !self.obfuscate {
            return self.domain.clone();
        }

        let chars: Vec<char> = self.domain.chars().collect();
        let length = chars.len();
        let visible_ratio = length / 4;

        chars
            .into_iter()
            .enumerate()
            .map(|(index, character)| {
                if index > visible_ratio && index + visible_ratio < length && character != '.' {
                    '*'
                } else {
                    character
                }
            })
            .collect()
    }

    pub fn domain_digest(&self) -> String {
        let digest = Sha256::digest(self.domain.as_bytes());

        crate::vendor::hex::lower(&digest)
    }

    pub fn to_log_human_identifier(&self) -> &str {
        &self.domain
    }

    pub async fn accounts_count(&self, pool: &sqlx::PgPool) -> crate::error::AppResult<i64> {
        Ok(
            sqlx::query_scalar("SELECT COUNT(*) FROM accounts WHERE domain=$1")
                .bind(&self.domain)
                .fetch_one(pool)
                .await?,
        )
    }

    pub async fn with_limitations(pool: &sqlx::PgPool) -> crate::error::AppResult<Vec<Self>> {
        load_scope(pool, "(severity IN (0,1) OR reject_media=TRUE) ORDER BY id").await
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublicDomainBlock {
    pub rule: DomainBlock,
    pub public_comment: Option<String>,
}

pub async fn user_facing_by_severity(
    pool: &sqlx::PgPool,
) -> crate::error::AppResult<Vec<PublicDomainBlock>> {
    let rows: Vec<PublicRow> = sqlx::query_as(
        "SELECT domain,severity,reject_media,reject_reports,obfuscate,public_comment \
         FROM domain_blocks WHERE severity IN (0,1) \
         ORDER BY array_position(ARRAY[2,0,1],COALESCE(severity,0)),domain",
    )
    .fetch_all(pool)
    .await?;

    Ok(rows
        .into_iter()
        .map(|row| PublicDomainBlock {
            rule: row.rule.into(),
            public_comment: row.public_comment,
        })
        .collect())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DomainBlockRecord {
    pub id: i64,
    pub rule: DomainBlock,
    pub created_at: chrono::NaiveDateTime,
    pub private_comment: Option<String>,
    pub public_comment: Option<String>,
    /// The moderation subscription that last set the block, if any.
    pub moderation_subscription_id: Option<i64>,
}

pub async fn find_by_id(
    pool: &sqlx::PgPool,
    id: i64,
) -> crate::error::AppResult<Option<DomainBlockRecord>> {
    let row: Option<RecordRow> = sqlx::query_as(
        "SELECT id,created_at,domain,severity,reject_media,reject_reports,obfuscate,\
             private_comment,public_comment,moderation_subscription_id FROM domain_blocks WHERE id=$1",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;
    Ok(row.map(DomainBlockRecord::from))
}

#[derive(sqlx::FromRow)]
struct DbRow {
    domain: String,
    severity: Option<i32>,
    reject_media: bool,
    reject_reports: bool,
    obfuscate: bool,
}

impl From<DbRow> for DomainBlock {
    fn from(row: DbRow) -> Self {
        DomainBlock {
            domain: row.domain,
            severity: Severity::from_i32(row.severity.unwrap_or(0)).unwrap_or(Severity::Silence),
            reject_media: row.reject_media,
            reject_reports: row.reject_reports,
            obfuscate: row.obfuscate,
        }
    }
}

#[derive(sqlx::FromRow)]
struct PublicRow {
    #[sqlx(flatten)]
    rule: DbRow,
    public_comment: Option<String>,
}

#[derive(sqlx::FromRow)]
struct RecordRow {
    id: i64,
    created_at: chrono::NaiveDateTime,
    #[sqlx(flatten)]
    rule: DbRow,
    private_comment: Option<String>,
    public_comment: Option<String>,
    moderation_subscription_id: Option<i64>,
}

impl From<RecordRow> for DomainBlockRecord {
    fn from(row: RecordRow) -> Self {
        DomainBlockRecord {
            id: row.id,
            rule: row.rule.into(),
            created_at: row.created_at,
            private_comment: row.private_comment,
            public_comment: row.public_comment,
            moderation_subscription_id: row.moderation_subscription_id,
        }
    }
}

async fn load_scope(
    pool: &sqlx::PgPool,
    predicate_and_order: &str,
) -> crate::error::AppResult<Vec<DomainBlock>> {
    let sql = format!(
        "SELECT domain,severity,reject_media,reject_reports,obfuscate \
         FROM domain_blocks WHERE {predicate_and_order}"
    );
    Ok(sqlx::query_as::<_, DbRow>(sqlx::AssertSqlSafe(&*sql))
        .fetch_all(pool)
        .await?
        .into_iter()
        .map(DomainBlock::from)
        .collect())
}

pub fn domain_variants(domain: &str) -> Vec<String> {
    let segments = split_drop_trailing_empty(domain);

    (0..segments.len())
        .map(|index| segments[index..].join("."))
        .collect()
}

fn split_drop_trailing_empty(value: &str) -> Vec<&str> {
    let mut segments: Vec<&str> = value.split('.').collect();

    while segments.last().is_some_and(|segment| segment.is_empty()) {
        segments.pop();
    }

    segments
}

pub trait Blocks {
    fn find(&self, domain: &str) -> Option<DomainBlock>;
}

impl Blocks for [DomainBlock] {
    fn find(&self, domain: &str) -> Option<DomainBlock> {
        self.iter().find(|block| block.domain == domain).cloned()
    }
}

impl Blocks for Vec<DomainBlock> {
    fn find(&self, domain: &str) -> Option<DomainBlock> {
        self.as_slice().find(domain)
    }
}

pub fn rule_for<S: Blocks + ?Sized>(store: &S, domain: Option<&str>) -> Option<DomainBlock> {
    let domain = domain?;

    if is_blank(domain) {
        return None;
    }

    let stripped: String = domain
        .trim_matches(|c: char| c.is_ascii_whitespace() || c == '\0')
        .chars()
        .filter(|&c| c != '/')
        .collect();

    let host = addressable_host::normalized_host(&stripped).ok()?;

    domain_variants(&host)
        .into_iter()
        .find_map(|variant| store.find(&variant))
}

pub async fn rule_for_db(
    pool: &sqlx::PgPool,
    domain: Option<&str>,
) -> crate::error::AppResult<Option<DomainBlock>> {
    let Some(domain) = domain else {
        return Ok(None);
    };
    if is_blank(domain) {
        return Ok(None);
    }
    let stripped: String = domain
        .trim_matches(|c: char| c.is_ascii_whitespace() || c == '\0')
        .chars()
        .filter(|&c| c != '/')
        .collect();
    let Ok(host) = addressable_host::normalized_host(&stripped) else {
        return Ok(None);
    };
    let variants = domain_variants(&host);
    if variants.is_empty() {
        return Ok(None);
    }
    let row: Option<DbRow> = sqlx::query_as(
        "SELECT domain,severity,reject_media,reject_reports,obfuscate \
         FROM domain_blocks WHERE domain=ANY($1) \
         ORDER BY char_length(domain) DESC LIMIT 1",
    )
    .bind(variants)
    .fetch_optional(pool)
    .await?;
    Ok(row.map(DomainBlock::from))
}

pub async fn rule_created_at_db(
    pool: &sqlx::PgPool,
    domain: Option<&str>,
) -> crate::error::AppResult<Option<chrono::NaiveDateTime>> {
    let Some(block) = rule_for_db(pool, domain).await? else {
        return Ok(None);
    };
    Ok(
        sqlx::query_scalar("SELECT created_at FROM domain_blocks WHERE domain = $1")
            .bind(&block.domain)
            .fetch_optional(pool)
            .await?,
    )
}

pub async fn is_suspended_db(
    pool: &sqlx::PgPool,
    domain: Option<&str>,
) -> crate::error::AppResult<bool> {
    Ok(rule_for_db(pool, domain)
        .await?
        .is_some_and(|block| block.is_suspend()))
}

pub async fn rejects_media_db(
    pool: &sqlx::PgPool,
    domain: Option<&str>,
) -> crate::error::AppResult<bool> {
    Ok(rule_for_db(pool, domain)
        .await?
        .is_some_and(|block| block.reject_media))
}

pub async fn rejects_reports_db(
    pool: &sqlx::PgPool,
    domain: Option<&str>,
) -> crate::error::AppResult<bool> {
    Ok(rule_for_db(pool, domain)
        .await?
        .is_some_and(|block| block.reject_reports))
}

pub fn is_suspended<S: Blocks + ?Sized>(store: &S, domain: Option<&str>) -> bool {
    rule_for(store, domain).is_some_and(|block| block.is_suspend())
}

pub fn is_silenced<S: Blocks + ?Sized>(store: &S, domain: Option<&str>) -> bool {
    rule_for(store, domain).is_some_and(|block| block.is_silence())
}

pub fn rejects_media<S: Blocks + ?Sized>(store: &S, domain: Option<&str>) -> bool {
    rule_for(store, domain).is_some_and(|block| block.reject_media)
}

pub fn rejects_reports<S: Blocks + ?Sized>(store: &S, domain: Option<&str>) -> bool {
    rule_for(store, domain).is_some_and(|block| block.reject_reports)
}

pub async fn paginated_by_id(
    pool: &sqlx::PgPool,
    limit: i64,
    cursor: crate::models::paginable::Cursor,
) -> crate::error::AppResult<Vec<DomainBlockRecord>> {
    let page = crate::models::paginable::to_a_paginated_by_id(limit, cursor, 1);
    let sql = format!(
        "SELECT id,created_at,domain,severity,reject_media,reject_reports,obfuscate,\
         private_comment,public_comment,moderation_subscription_id FROM domain_blocks WHERE TRUE{}",
        page.sql
    );
    let mut query = sqlx::query_as::<_, RecordRow>(sqlx::AssertSqlSafe(&*sql));
    for bind in &page.binds {
        query = query.bind(bind);
    }
    let mut rows = query.fetch_all(pool).await?;
    if page.reverse_after_fetch {
        rows.reverse();
    }
    Ok(rows.into_iter().map(DomainBlockRecord::from).collect())
}

pub struct DomainBlockChanges {
    pub severity: Option<Severity>,
    pub reject_media: Option<bool>,
    pub reject_reports: Option<bool>,
    pub obfuscate: Option<bool>,
    pub private_comment: Option<Option<String>>,
    pub public_comment: Option<Option<String>>,
}

pub const MODEL_NAME: &str = "domain_block";

fn domain_error(kind: &str) -> crate::error::AppError {
    crate::app::lib::validation_error_formatter::validation(&[
        crate::app::lib::validation_error_formatter::Entry::new(MODEL_NAME, "domain", kind),
    ])
}

pub async fn create_record(
    pool: &sqlx::PgPool,
    domain: &str,
    changes: &DomainBlockChanges,
) -> crate::error::AppResult<i64> {
    let normalized = crate::vendor::addressable_host::normalize_domain(Some(domain))
        .map_err(|_| domain_error("invalid"))?
        .unwrap_or_default();
    if normalized.is_empty() {
        return Err(domain_error("blank"));
    }

    Ok(sqlx::query_scalar::<_, i64>(
        "INSERT INTO domain_blocks \
         (domain,severity,reject_media,reject_reports,obfuscate,private_comment,public_comment,\
          created_at,updated_at) \
         VALUES ($1,$2,$3,$4,$5,$6,$7,now(),now()) RETURNING id",
    )
    .bind(&normalized)
    .bind(changes.severity.unwrap_or(Severity::Silence).as_i32())
    .bind(changes.reject_media.unwrap_or(false))
    .bind(changes.reject_reports.unwrap_or(false))
    .bind(changes.obfuscate.unwrap_or(false))
    .bind(changes.private_comment.clone().flatten())
    .bind(changes.public_comment.clone().flatten())
    .fetch_one(pool)
    .await?)
}

pub async fn update_record(
    pool: &sqlx::PgPool,
    record: &DomainBlockRecord,
    changes: &DomainBlockChanges,
) -> crate::error::AppResult<bool> {
    let severity = changes.severity.unwrap_or(record.rule.severity);
    let severity_changed = severity != record.rule.severity;

    // `@domain_block.moderation_subscription_id = nil if @domain_block.severity_changed?`: a
    // block a moderator changes is no longer the subscription's.
    sqlx::query(
        "UPDATE domain_blocks SET severity=$2,reject_media=$3,reject_reports=$4,obfuscate=$5,\
         private_comment=$6,public_comment=$7,\
         moderation_subscription_id=CASE WHEN $8 THEN NULL ELSE moderation_subscription_id END,\
         updated_at=now() WHERE id=$1",
    )
    .bind(record.id)
    .bind(severity.as_i32())
    .bind(changes.reject_media.unwrap_or(record.rule.reject_media))
    .bind(changes.reject_reports.unwrap_or(record.rule.reject_reports))
    .bind(changes.obfuscate.unwrap_or(record.rule.obfuscate))
    .bind(
        changes
            .private_comment
            .clone()
            .unwrap_or_else(|| record.private_comment.clone()),
    )
    .bind(
        changes
            .public_comment
            .clone()
            .unwrap_or_else(|| record.public_comment.clone()),
    )
    .bind(severity_changed)
    .execute(pool)
    .await?;

    Ok(severity_changed)
}

/// The `domain` and `severity` of `DomainBlock.where(domain: domains)`.
pub async fn severities_for(
    pool: &sqlx::PgPool,
    domains: &[String],
) -> crate::error::AppResult<Vec<(String, Option<Severity>)>> {
    if domains.is_empty() {
        return Ok(Vec::new());
    }
    let rows: Vec<(String, Option<i32>)> =
        sqlx::query_as("SELECT domain, severity FROM domain_blocks WHERE domain = ANY($1)")
            .bind(domains)
            .fetch_all(pool)
            .await?;
    Ok(rows
        .into_iter()
        .map(|(domain, severity)| (domain, severity.and_then(Severity::from_i32)))
        .collect())
}

pub async fn rule_record_for(
    pool: &sqlx::PgPool,
    domain: &str,
) -> crate::error::AppResult<Option<DomainBlockRecord>> {
    let id: Option<i64> = sqlx::query_scalar("SELECT id FROM domain_blocks WHERE domain = $1")
        .bind(domain)
        .fetch_optional(pool)
        .await?;
    match id {
        Some(id) => find_by_id(pool, id).await,
        None => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(domain: &str, severity: Severity) -> DomainBlock {
        DomainBlock::new(domain, severity)
    }

    #[test]
    fn variants_are_suffixes_at_label_boundaries() {
        assert_eq!(domain_variants("a.b.c"), ["a.b.c", "b.c", "c"]);
        assert_eq!(domain_variants("example.com"), ["example.com", "com"]);
        assert_eq!(domain_variants("com"), ["com"]);
    }

    #[test]
    fn variants_follow_rubys_split() {
        assert_eq!(domain_variants("a."), ["a"]);
        assert_eq!(domain_variants(".a"), [".a", "a"]);
        assert_eq!(domain_variants("a..b"), ["a..b", ".b", "b"]);
        assert!(domain_variants(".").is_empty());
        assert!(domain_variants("").is_empty());
        assert!(domain_variants("...").is_empty());
    }

    #[test]
    fn variant_lengths_strictly_decrease() {
        for domain in ["a.b.c", "a..b", ".a.b", "deep.sub.example.com", "a.", "x"] {
            let variants = domain_variants(domain);

            for pair in variants.windows(2) {
                assert!(
                    pair[0].len() > pair[1].len(),
                    "{domain:?}: {:?} does not exceed {:?}",
                    pair[0],
                    pair[1]
                );
            }
        }
    }

    #[test]
    fn the_longest_matching_variant_wins() {
        let store = vec![
            block("example.com", Severity::Silence),
            block("sub.example.com", Severity::Suspend),
        ];

        assert_eq!(
            rule_for(&store, Some("deep.sub.example.com")).map(|b| b.domain),
            Some("sub.example.com".into())
        );
        assert_eq!(
            rule_for(&store, Some("other.example.com")).map(|b| b.domain),
            Some("example.com".into())
        );
    }

    #[test]
    fn a_blank_or_unparseable_domain_matches_nothing() {
        let store = vec![block("example.com", Severity::Suspend)];

        for domain in [None, Some(""), Some("   "), Some("\u{a0}"), Some("a b.com")] {
            assert_eq!(rule_for(&store, domain), None, "{domain:?}");
        }
    }

    #[test]
    fn every_slash_is_deleted_before_lookup() {
        let store = vec![block("example.com", Severity::Suspend)];

        assert!(is_suspended(&store, Some("ex/ample.com")));
        assert!(is_suspended(&store, Some("example.com/")));
        assert!(is_suspended(&store, Some("//example.com//")));
        assert!(!is_suspended(&store, Some("/sub/example.com/")));
    }

    #[test]
    fn the_query_is_normalized_the_way_the_column_was() {
        let store = vec![block("xn--exmple-cua.com", Severity::Suspend)];

        assert!(is_suspended(&store, Some("exämple.com")));
        assert!(is_suspended(&store, Some("EXÄMPLE.COM")));
        assert!(is_suspended(&store, Some("xn--exmple-cua.com")));
    }

    #[test]
    fn policies_drop_noop_and_suspension_swallows_the_flags() {
        let mut suspended = block("a.test", Severity::Suspend);
        suspended.reject_media = true;
        assert_eq!(suspended.policies(), [Policy::Suspend]);

        let mut noop = block("a.test", Severity::Noop);
        assert!(noop.policies().is_empty());
        noop.reject_reports = true;
        assert_eq!(noop.policies(), [Policy::RejectReports]);

        let mut silenced = block("a.test", Severity::Silence);
        silenced.reject_media = true;
        silenced.reject_reports = true;
        assert_eq!(
            silenced.policies(),
            [Policy::Silence, Policy::RejectMedia, Policy::RejectReports]
        );
    }

    #[test]
    fn obfuscation_shows_one_more_character_at_the_front() {
        let mut subject = block("example.com", Severity::Silence);
        assert_eq!(subject.public_domain(), "example.com");

        subject.obfuscate = true;
        assert_eq!(subject.public_domain(), "exa****.*om");
    }

    #[test]
    fn obfuscation_never_masks_a_dot() {
        let mut subject = block("....", Severity::Silence);
        subject.obfuscate = true;
        assert_eq!(subject.public_domain(), "....");
    }

    #[test]
    fn obfuscation_counts_characters_not_bytes() {
        let mut subject = block("exämple.com", Severity::Silence);
        subject.obfuscate = true;
        assert_eq!(subject.public_domain(), "exä****.*om");
    }

    #[test]
    fn the_digest_is_sha256_of_the_domain() {
        assert_eq!(
            block("example.com", Severity::Silence).domain_digest(),
            "a379a6f6eeafb9a55e378c118034e2751e682fab9f2d30ab13d2125586ce1947"
        );
        assert_eq!(
            block("", Severity::Silence).domain_digest(),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn a_suspension_is_stricter_than_anything() {
        let suspend = block("a.test", Severity::Suspend);

        for severity in [Severity::Silence, Severity::Suspend, Severity::Noop] {
            assert!(suspend.stricter_than(&block("b.test", severity)));
        }
    }

    #[test]
    fn severity_names_and_integers_round_trip() {
        for severity in [Severity::Silence, Severity::Suspend, Severity::Noop] {
            assert_eq!(Severity::from_name(severity.name()), Some(severity));
            assert_eq!(Severity::from_i32(severity.as_i32()), Some(severity));
        }

        assert_eq!(Severity::Silence.as_i32(), 0);
        assert_eq!(Severity::Suspend.as_i32(), 1);
        assert_eq!(Severity::Noop.as_i32(), 2);
    }
}
