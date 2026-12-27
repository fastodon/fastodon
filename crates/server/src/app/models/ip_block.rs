use std::net::{IpAddr, Ipv6Addr};

use chrono::{DateTime, NaiveDateTime, Utc};
use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::lib::fast_ip_map::FastIpMap;
use crate::error::{AppError, AppResult};
use crate::models::expireable;
use crate::vendor::cidr::Cidr;

pub const CACHE_KEY: &str = "blocked_ips";

pub const EXPIRATION_DURATIONS: [i64; 6] = [
    86_400, 1_209_600, 2_629_746, 15_778_476, 31_556_952, 94_670_856,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Severity {
    SignUpRequiresApproval,
    SignUpBlock,
    NoAccess,
}

impl Severity {
    pub const ALL: [Severity; 3] = [
        Self::SignUpRequiresApproval,
        Self::SignUpBlock,
        Self::NoAccess,
    ];

    pub fn value(self) -> i32 {
        match self {
            Self::SignUpRequiresApproval => 5000,
            Self::SignUpBlock => 5500,
            Self::NoAccess => 9999,
        }
    }

    pub fn from_value(value: i32) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.value() == value)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::SignUpRequiresApproval => "sign_up_requires_approval",
            Self::SignUpBlock => "sign_up_block",
            Self::NoAccess => "no_access",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.name() == name)
    }
}

pub fn to_cidr(ip: IpAddr, prefix: u8) -> String {
    format!("{}/{prefix}", ip_to_s(ip))
}

pub fn ip_to_s(ip: IpAddr) -> String {
    match ip {
        IpAddr::V4(v4) => v4.to_string(),
        IpAddr::V6(v6) => ipv6_to_s(v6),
    }
}

pub fn ipv6_to_s(v6: Ipv6Addr) -> String {
    let groups = v6.segments();

    if groups == [0; 8] {
        return "::".to_owned();
    }

    let mut run: Option<(usize, usize)> = None;
    'outer: for len in (2..=7).rev() {
        for start in 0..=(8 - len) {
            if groups[start..start + len].iter().all(|&g| g == 0) {
                run = Some((start, len));
                break 'outer;
            }
        }
    }

    let hex: Vec<String> = groups.iter().map(|g| format!("{g:x}")).collect();

    let compacted = match run {
        None => hex.join(":"),
        Some((start, len)) => {
            let before = hex[..start].join(":");
            let after = hex[start + len..].join(":");
            format!("{before}::{after}")
        }
    };

    if let Some(rest) = compacted.strip_prefix("::") {
        let parts: Vec<&str> = rest.split(':').collect();
        let (ffff_prefix, a, b) = match parts.as_slice() {
            [a, b] => (false, *a, *b),
            [p, a, b] if p.eq_ignore_ascii_case("ffff") => (true, *a, *b),
            _ => return compacted,
        };
        if let (Ok(a), Ok(b)) = (u16::from_str_radix(a, 16), u16::from_str_radix(b, 16)) {
            let dotted = format!("{}.{}.{}.{}", a >> 8, a & 0xff, b >> 8, b & 0xff);
            return if ffff_prefix {
                format!("::ffff:{dotted}")
            } else {
                format!("::{dotted}")
            };
        }
    }

    compacted
}

pub fn blocked_ips_map(no_access_ips: impl IntoIterator<Item = Cidr>) -> FastIpMap {
    FastIpMap::new(no_access_ips)
}

pub fn blocked(map: &FastIpMap, remote_ip: IpAddr) -> bool {
    map.contains(remote_ip)
}

const COLUMNS: &str = "id, comment, expires_at, ip::text AS ip, severity, created_at, updated_at";

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct IpBlock {
    pub id: i64,
    pub ip: String,
    pub severity: i32,
    pub comment: String,
    pub expires_at: Option<NaiveDateTime>,
    pub created_at: NaiveDateTime,
    pub updated_at: NaiveDateTime,
}

fn epoch_seconds(t: NaiveDateTime) -> f64 {
    t.and_utc().timestamp() as f64
}

pub const MODEL_NAME: &str = "ip_block";

fn compute_expires_at(seconds: i64) -> AppResult<NaiveDateTime> {
    let duration = chrono::Duration::try_seconds(seconds)
        .ok_or_else(|| AppError::Validation("Expires at is out of range".to_owned()))?;
    Utc::now()
        .checked_add_signed(duration)
        .map(|value| value.naive_utc())
        .ok_or_else(|| AppError::Validation("Expires at is out of range".to_owned()))
}

impl IpBlock {
    pub fn ip(&self) -> Cidr {
        Cidr::parse(&self.ip).expect("ip_blocks.ip is always \"address/prefix\"")
    }

    pub fn severity(&self) -> Option<Severity> {
        Severity::from_value(self.severity)
    }

    pub fn to_cidr(&self) -> String {
        let cidr = self.ip();
        to_cidr(cidr.network(), cidr.prefix())
    }

    pub fn to_log_human_identifier(&self) -> String {
        self.to_cidr()
    }

    pub fn expires(&self) -> bool {
        expireable::expires(self.expires_at.map(epoch_seconds))
    }

    pub fn expired(&self, now: DateTime<Utc>) -> bool {
        expireable::expired(self.expires_at.map(epoch_seconds), now.timestamp() as f64)
    }

    pub fn expires_in(&self) -> Option<i64> {
        expireable::expires_in(
            self.expires_at.map(epoch_seconds),
            epoch_seconds(self.created_at),
        )
    }

    pub async fn find(pool: &PgPool, id: i64) -> AppResult<IpBlock> {
        crate::models::application_record::find(pool, "ip_blocks", COLUMNS, id).await
    }

    pub async fn order_by_ip(pool: &PgPool) -> AppResult<Vec<IpBlock>> {
        let rows = sqlx::query_as::<_, IpBlock>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM ip_blocks ORDER BY ip ASC"
        )))
        .fetch_all(pool)
        .await?;
        Ok(rows)
    }

    pub async fn find_by_ip(pool: &PgPool, ip: Cidr) -> AppResult<Option<IpBlock>> {
        Ok(sqlx::query_as::<_, IpBlock>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM ip_blocks WHERE ip = $1::inet"
        )))
        .bind(to_cidr(ip.network(), ip.prefix()))
        .fetch_optional(pool)
        .await?)
    }

    pub async fn paginate_by_id(
        pool: &PgPool,
        limit: i64,
        max_id: Option<i64>,
        since_id: Option<i64>,
        min_id: Option<i64>,
    ) -> AppResult<Vec<IpBlock>> {
        if let Some(min_id) = min_id {
            let mut rows = sqlx::query_as::<_, IpBlock>(sqlx::AssertSqlSafe(format!(
                "SELECT {COLUMNS} FROM ip_blocks \
                 WHERE id > $1 AND ($2::bigint IS NULL OR id < $2) \
                 ORDER BY id ASC LIMIT $3"
            )))
            .bind(min_id)
            .bind(max_id)
            .bind(limit)
            .fetch_all(pool)
            .await?;
            rows.reverse();
            Ok(rows)
        } else {
            let rows = sqlx::query_as::<_, IpBlock>(sqlx::AssertSqlSafe(format!(
                "SELECT {COLUMNS} FROM ip_blocks \
                 WHERE ($1::bigint IS NULL OR id < $1) AND ($2::bigint IS NULL OR id > $2) \
                 ORDER BY id DESC LIMIT $3"
            )))
            .bind(max_id)
            .bind(since_id)
            .bind(limit)
            .fetch_all(pool)
            .await?;
            Ok(rows)
        }
    }

    pub async fn create(
        pool: &PgPool,
        redis: &mut ConnectionManager,
        ip: Option<Cidr>,
        severity: Option<i32>,
        comment: &str,
        expires_in: Option<i64>,
    ) -> AppResult<IpBlock> {
        let ip_taken = match ip {
            Some(cidr) => Self::ip_taken(pool, cidr, None).await?,
            None => false,
        };
        validate(ip, severity, ip_taken)?;
        let ip = ip.expect("validated present");
        let severity = severity.expect("validated present");
        let expires_at = expires_in.map(compute_expires_at).transpose()?;

        let row = sqlx::query_as::<_, IpBlock>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO ip_blocks (ip, severity, comment, expires_at, created_at, updated_at) \
             VALUES ($1::inet, $2, $3, $4, now(), now()) RETURNING {COLUMNS}"
        )))
        .bind(to_cidr(ip.network(), ip.prefix()))
        .bind(severity)
        .bind(comment)
        .bind(expires_at)
        .fetch_one(pool)
        .await?;
        reset_cache(redis).await?;
        Ok(row)
    }

    pub async fn update(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
        ip: Option<Cidr>,
        severity: Option<i32>,
        comment: Option<&str>,
        expires_in: Option<Option<i64>>,
    ) -> AppResult<IpBlock> {
        let new_ip = ip.unwrap_or_else(|| self.ip());
        let new_severity = severity.unwrap_or(self.severity);
        let new_comment = comment.unwrap_or(&self.comment);
        let new_expires_at = match expires_in {
            None => self.expires_at,
            Some(None) => None,
            Some(Some(seconds)) => Some(compute_expires_at(seconds)?),
        };

        let ip_taken = if ip.is_some() {
            Self::ip_taken(pool, new_ip, Some(self.id)).await?
        } else {
            false
        };
        validate(Some(new_ip), Some(new_severity), ip_taken)?;

        let row = sqlx::query_as::<_, IpBlock>(sqlx::AssertSqlSafe(format!(
            "UPDATE ip_blocks SET ip = $2::inet, severity = $3, comment = $4, expires_at = $5, \
             updated_at = now() WHERE id = $1 RETURNING {COLUMNS}"
        )))
        .bind(self.id)
        .bind(to_cidr(new_ip.network(), new_ip.prefix()))
        .bind(new_severity)
        .bind(new_comment)
        .bind(new_expires_at)
        .fetch_one(pool)
        .await?;
        reset_cache(redis).await?;
        Ok(row)
    }

    pub async fn destroy(&self, pool: &PgPool, redis: &mut ConnectionManager) -> AppResult<()> {
        sqlx::query("DELETE FROM ip_blocks WHERE id = $1")
            .bind(self.id)
            .execute(pool)
            .await?;
        reset_cache(redis).await
    }

    async fn ip_taken(pool: &PgPool, ip: Cidr, exclude_id: Option<i64>) -> AppResult<bool> {
        let (taken,): (bool,) = sqlx::query_as(
            "SELECT EXISTS(SELECT 1 FROM ip_blocks WHERE ip = $1::inet AND ($2::bigint IS NULL OR id <> $2))",
        )
        .bind(to_cidr(ip.network(), ip.prefix()))
        .bind(exclude_id)
        .fetch_one(pool)
        .await?;
        Ok(taken)
    }

    pub async fn exists_containing(
        pool: &PgPool,
        severity: Severity,
        ip: IpAddr,
    ) -> AppResult<bool> {
        let (found,): (bool,) = sqlx::query_as(
            "SELECT EXISTS(SELECT 1 FROM ip_blocks WHERE severity = $1 AND ip >>= $2::inet)",
        )
        .bind(severity.value())
        .bind(ip.to_string())
        .fetch_one(pool)
        .await?;
        Ok(found)
    }

    pub async fn containing(pool: &PgPool, ip: IpAddr) -> AppResult<Vec<IpBlock>> {
        let rows = sqlx::query_as::<_, IpBlock>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM ip_blocks WHERE ip >>= $1::inet"
        )))
        .bind(ip.to_string())
        .fetch_all(pool)
        .await?;
        Ok(rows)
    }

    pub async fn containing_cidr(pool: &PgPool, range: Cidr) -> AppResult<Vec<IpBlock>> {
        let rows = sqlx::query_as::<_, IpBlock>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM ip_blocks WHERE ip >>= $1::inet"
        )))
        .bind(to_cidr(range.network(), range.prefix()))
        .fetch_all(pool)
        .await?;
        Ok(rows)
    }

    pub async fn contained_by(pool: &PgPool, range: Cidr) -> AppResult<Vec<IpBlock>> {
        let rows = sqlx::query_as::<_, IpBlock>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM ip_blocks WHERE ip <<= $1::inet"
        )))
        .bind(to_cidr(range.network(), range.prefix()))
        .fetch_all(pool)
        .await?;
        Ok(rows)
    }

    pub async fn overlapping_with(pool: &PgPool, value: &str) -> AppResult<Vec<IpBlock>> {
        Ok(sqlx::query_as::<_, IpBlock>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM ip_blocks \
             WHERE ip <<= $1::inet OR ip >>= $1::inet ORDER BY ip ASC"
        )))
        .bind(value)
        .fetch_all(pool)
        .await?)
    }

    pub async fn severity_no_access_ips(pool: &PgPool) -> AppResult<Vec<Cidr>> {
        parse_ips(&Self::severity_no_access_ip_texts(pool).await?)
    }

    async fn severity_no_access_ip_texts(pool: &PgPool) -> AppResult<Vec<String>> {
        Ok(
            sqlx::query_scalar("SELECT ip::text FROM ip_blocks WHERE severity = $1")
                .bind(Severity::NoAccess.value())
                .fetch_all(pool)
                .await?,
        )
    }

    pub async fn severity_no_access(pool: &PgPool) -> AppResult<Vec<IpBlock>> {
        Ok(sqlx::query_as::<_, IpBlock>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM ip_blocks WHERE severity = $1 ORDER BY id"
        )))
        .bind(Severity::NoAccess.value())
        .fetch_all(pool)
        .await?)
    }

    /// `IpBlock.blocked?`: the no-access ranges read through `Rails.cache`, matched in a map
    /// built again only when they change.
    pub async fn is_blocked(
        pool: &PgPool,
        redis: &mut ConnectionManager,
        remote_ip: IpAddr,
    ) -> AppResult<bool> {
        static CACHED: std::sync::LazyLock<
            std::sync::Mutex<(Vec<String>, std::sync::Arc<FastIpMap>)>,
        > = std::sync::LazyLock::new(|| {
            std::sync::Mutex::new((Vec::new(), std::sync::Arc::new(blocked_ips_map([]))))
        });
        let texts = crate::config::cache::fetch_with_expiry(redis, CACHE_KEY, 10 * 60, || async {
            Ok(serde_json::to_value(
                Self::severity_no_access_ip_texts(pool).await?,
            )?)
        })
        .await?;
        let texts: Vec<String> = serde_json::from_value(texts).unwrap_or_default();
        let map = {
            let mut cached = CACHED
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if cached.0 != texts {
                let map = std::sync::Arc::new(blocked_ips_map(parse_ips(&texts)?));
                *cached = (texts, map);
            }
            std::sync::Arc::clone(&cached.1)
        };
        Ok(blocked(&map, remote_ip))
    }
}

/// `after_commit :reset_cache`.
pub async fn reset_cache(redis: &mut ConnectionManager) -> AppResult<()> {
    crate::config::cache::delete(redis, CACHE_KEY).await
}

fn parse_ips(texts: &[String]) -> AppResult<Vec<Cidr>> {
    texts
        .iter()
        .map(|text| {
            Cidr::parse(text)
                .map_err(|error| AppError::Validation(format!("bad ip in ip_blocks: {error:?}")))
        })
        .collect()
}

fn validate(ip: Option<Cidr>, severity: Option<i32>, ip_taken: bool) -> AppResult<()> {
    let mut errors = Vec::new();

    if severity.is_none_or(|value| Severity::from_value(value).is_none()) {
        errors.push(crate::app::lib::validation_error_formatter::Entry::new(
            MODEL_NAME,
            "severity",
            "inclusion",
        ));
    }
    if ip.is_none() {
        errors.push(crate::app::lib::validation_error_formatter::Entry::new(
            MODEL_NAME, "ip", "blank",
        ));
    }
    if severity.is_none() {
        errors.push(crate::app::lib::validation_error_formatter::Entry::new(
            MODEL_NAME, "severity", "blank",
        ));
    }
    if ip_taken {
        errors.push(crate::app::lib::validation_error_formatter::Entry::new(
            MODEL_NAME, "ip", "taken",
        ));
    }

    if errors.is_empty() {
        Ok(())
    } else {
        Err(crate::app::lib::validation_error_formatter::record_invalid(
            &errors,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn severity_round_trips_by_name_and_value() {
        for severity in Severity::ALL {
            assert_eq!(Severity::from_name(severity.name()), Some(severity));
            assert_eq!(Severity::from_value(severity.value()), Some(severity));
        }
        assert_eq!(Severity::from_value(0), None);
        assert_eq!(Severity::from_value(5001), None);
        assert_eq!(Severity::from_name("bogus"), None);
        assert_eq!(Severity::from_name("No_Access"), None);
    }

    #[test]
    fn severity_values_match_the_ruby_enum() {
        assert_eq!(Severity::SignUpRequiresApproval.value(), 5000);
        assert_eq!(Severity::SignUpBlock.value(), 5500);
        assert_eq!(Severity::NoAccess.value(), 9999);
    }

    fn ip(text: &str) -> IpAddr {
        text.parse().expect("valid address")
    }

    #[test]
    fn to_cidr_matches_ruby_ipaddr_for_ipv4() {
        assert_eq!(to_cidr(ip("192.168.0.0"), 24), "192.168.0.0/24");
        assert_eq!(to_cidr(ip("10.0.0.5"), 32), "10.0.0.5/32");
        assert_eq!(to_cidr(ip("0.0.0.0"), 0), "0.0.0.0/0");
    }

    #[test]
    fn to_cidr_matches_ruby_ipaddr_for_ipv6() {
        assert_eq!(to_cidr(ip("::1"), 128), "::1/128");
        assert_eq!(to_cidr(ip("2001:db8::"), 32), "2001:db8::/32");
        assert_eq!(to_cidr(ip("2001:db8::1"), 128), "2001:db8::1/128");
        assert_eq!(to_cidr(ip("::dead:beef"), 128), "::222.173.190.239/128");
        assert_eq!(
            to_cidr(ip("::ffff:ffff:ffff"), 128),
            "::ffff:255.255.255.255/128"
        );
        assert_eq!(to_cidr(ip("::1"), 128), "::1/128");
        assert_eq!(to_cidr(ip("1::2:3"), 128), "1::2:3/128");
    }

    #[test]
    fn blocked_is_fast_ip_map_membership() {
        let map = blocked_ips_map(
            ["20.4.0.0/16", "189.45.86.3"]
                .iter()
                .map(|e| Cidr::parse(e).unwrap()),
        );
        assert!(blocked(&map, ip("189.45.86.3")));
        assert!(blocked(&map, ip("20.4.45.7")));
        assert!(!blocked(&map, ip("145.22.40.64")));
    }
}
