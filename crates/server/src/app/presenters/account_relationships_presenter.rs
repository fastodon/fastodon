use std::collections::{HashMap, HashSet};

use redis::aio::ConnectionManager;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::PgPool;

use crate::error::AppResult;
use crate::models::account::{FollowSettings, MuteSettings};

const CACHE_SECONDS: i64 = 86_400;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountReference {
    pub id: i64,
    pub domain: Option<String>,
}

impl AccountReference {
    /// The account `id`, if it exists.
    pub async fn find(pool: &PgPool, id: i64) -> AppResult<Option<Self>> {
        let row: Option<(i64, Option<String>)> =
            sqlx::query_as("SELECT id, domain FROM accounts WHERE id = $1")
                .bind(id)
                .fetch_optional(pool)
                .await?;
        Ok(row.map(|(id, domain)| Self { id, domain }))
    }
}

/// `render json: account, serializer: REST::RelationshipSerializer` for one account,
/// `account_id`, which `account` describes when it exists.
pub async fn relationship_json(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    current_account_id: i64,
    account_id: i64,
    account: Option<AccountReference>,
) -> AppResult<serde_json::Value> {
    let accounts: Vec<AccountReference> = account.into_iter().collect();
    let relationships = AccountRelationships::load(
        pool,
        redis,
        &accounts,
        current_account_id,
        AccountRelationshipOverrides::default(),
    )
    .await?;
    Ok(crate::app::serializers::ap_serializer::render_rest(
        &crate::app::serializers::rest_serializer::relationship(
            &relationships.relationship(account_id),
        ),
    ))
}

#[derive(Debug, Clone, Default)]
pub struct AccountRelationshipOverrides {
    pub following: HashMap<i64, FollowSettings>,
    pub followed_by: HashMap<i64, bool>,
    pub blocking: HashMap<i64, bool>,
    pub blocked_by: HashMap<i64, bool>,
    pub muting: HashMap<i64, MuteSettings>,
    pub requested: HashMap<i64, FollowSettings>,
    pub requested_by: HashMap<i64, bool>,
    pub domain_blocking: HashMap<i64, bool>,
    pub endorsed: HashMap<i64, bool>,
    pub account_note: HashMap<i64, String>,
}

#[derive(Debug, Clone, Default)]
pub struct AccountRelationships {
    pub following: HashMap<i64, FollowSettings>,
    pub followed_by: HashMap<i64, bool>,
    pub blocking: HashMap<i64, bool>,
    pub blocked_by: HashMap<i64, bool>,
    pub muting: HashMap<i64, MuteSettings>,
    pub requested: HashMap<i64, FollowSettings>,
    pub requested_by: HashMap<i64, bool>,
    pub domain_blocking: HashMap<i64, bool>,
    pub endorsed: HashMap<i64, bool>,
    pub account_note: HashMap<i64, String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
struct CachedRelationship {
    following: Option<FollowSettings>,
    followed_by: bool,
    blocking: bool,
    blocked_by: bool,
    muting: Option<MuteSettings>,
    requested: Option<FollowSettings>,
    requested_by: bool,
    endorsed: bool,
    account_note: Option<String>,
}

impl AccountRelationships {
    pub async fn load(
        pool: &PgPool,
        redis: &mut ConnectionManager,
        accounts: &[AccountReference],
        current_account_id: i64,
        overrides: AccountRelationshipOverrides,
    ) -> AppResult<Self> {
        let mut relationships = Self::default();
        let mut uncached_ids = Vec::new();
        let mut seen = HashSet::new();
        for account in accounts {
            if !seen.insert(account.id) {
                continue;
            }
            let key = crate::models::concerns::relationship_cacheable::relationship_cache_key(
                current_account_id,
                account.id,
            );
            match crate::config::cache::read(redis, &key).await? {
                Some(value) => match serde_json::from_value::<CachedRelationship>(value) {
                    Ok(cached) => relationships.insert_cached(account.id, cached),
                    Err(_) => uncached_ids.push(account.id),
                },
                None => uncached_ids.push(account.id),
            }
        }

        if !uncached_ids.is_empty() {
            let following =
                crate::models::account::following_map(pool, &uncached_ids, current_account_id)
                    .await?;
            let followed_by =
                crate::models::account::followed_by_map(pool, &uncached_ids, current_account_id)
                    .await?;
            let blocking =
                crate::models::account::blocking_map(pool, &uncached_ids, current_account_id)
                    .await?;
            let blocked_by =
                crate::models::account::blocked_by_map(pool, &uncached_ids, current_account_id)
                    .await?;
            let muting =
                crate::models::account::muting_map(pool, &uncached_ids, current_account_id).await?;
            let requested =
                crate::models::account::requested_map(pool, &uncached_ids, current_account_id)
                    .await?;
            let requested_by =
                crate::models::account::requested_by_map(pool, &uncached_ids, current_account_id)
                    .await?;
            let endorsed =
                crate::models::account::endorsed_map(pool, &uncached_ids, current_account_id)
                    .await?;
            let account_note =
                crate::models::account::account_note_map(pool, &uncached_ids, current_account_id)
                    .await?;

            for account_id in uncached_ids {
                let cached = CachedRelationship {
                    following: following.get(&account_id).cloned(),
                    followed_by: followed_by.contains(&account_id),
                    blocking: blocking.contains(&account_id),
                    blocked_by: blocked_by.contains(&account_id),
                    muting: muting.get(&account_id).cloned(),
                    requested: requested.get(&account_id).cloned(),
                    requested_by: requested_by.contains(&account_id),
                    endorsed: endorsed.contains(&account_id),
                    account_note: account_note.get(&account_id).cloned(),
                };
                let key = crate::models::concerns::relationship_cacheable::relationship_cache_key(
                    current_account_id,
                    account_id,
                );
                crate::config::cache::write_with_expiry(
                    redis,
                    &key,
                    &serde_json::to_value(&cached)?,
                    Some(CACHE_SECONDS),
                )
                .await?;
                relationships.insert_cached(account_id, cached);
            }
        }

        relationships.domain_blocking =
            load_domain_blocking(pool, redis, accounts, current_account_id).await?;
        relationships.merge(overrides);
        Ok(relationships)
    }

    fn insert_cached(&mut self, account_id: i64, cached: CachedRelationship) {
        if let Some(value) = cached.following {
            self.following.insert(account_id, value);
        }
        self.followed_by.insert(account_id, cached.followed_by);
        self.blocking.insert(account_id, cached.blocking);
        self.blocked_by.insert(account_id, cached.blocked_by);
        if let Some(value) = cached.muting {
            self.muting.insert(account_id, value);
        }
        if let Some(value) = cached.requested {
            self.requested.insert(account_id, value);
        }
        self.requested_by.insert(account_id, cached.requested_by);
        self.endorsed.insert(account_id, cached.endorsed);
        if let Some(value) = cached.account_note {
            self.account_note.insert(account_id, value);
        }
    }

    fn merge(&mut self, overrides: AccountRelationshipOverrides) {
        self.following.extend(overrides.following);
        self.followed_by.extend(overrides.followed_by);
        self.blocking.extend(overrides.blocking);
        self.blocked_by.extend(overrides.blocked_by);
        self.muting.extend(overrides.muting);
        self.requested.extend(overrides.requested);
        self.requested_by.extend(overrides.requested_by);
        self.domain_blocking.extend(overrides.domain_blocking);
        self.endorsed.extend(overrides.endorsed);
        self.account_note.extend(overrides.account_note);
    }

    pub fn relationship(
        &self,
        account_id: i64,
    ) -> crate::app::serializers::rest_serializer::Relationship {
        crate::app::serializers::rest_serializer::Relationship {
            account_id: account_id.to_string(),
            following: self.following.get(&account_id).map(follow_flags),
            requested: self.requested.get(&account_id).map(follow_flags),
            followed_by: boolean_value(&self.followed_by, account_id),
            blocking: boolean_value(&self.blocking, account_id),
            blocked_by: boolean_value(&self.blocked_by, account_id),
            muting: self.muting.get(&account_id).map(|settings| {
                crate::app::serializers::rest_serializer::MuteFlags {
                    notifications: Some(settings.notifications),
                    expires_at: settings.expires_at.map(|time| time.and_utc()),
                }
            }),
            requested_by: boolean_value(&self.requested_by, account_id),
            domain_blocking: boolean_value(&self.domain_blocking, account_id),
            endorsed: boolean_value(&self.endorsed, account_id),
            note: self.account_note.get(&account_id).cloned(),
        }
    }
}

fn follow_flags(
    settings: &FollowSettings,
) -> crate::app::serializers::rest_serializer::FollowFlags {
    crate::app::serializers::rest_serializer::FollowFlags {
        reblogs: Some(settings.reblogs),
        notify: Some(settings.notify),
        languages: settings.languages.clone(),
    }
}

fn boolean_value(map: &HashMap<i64, bool>, account_id: i64) -> Option<Value> {
    map.get(&account_id).copied().map(Value::Bool)
}

async fn load_domain_blocking(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    accounts: &[AccountReference],
    current_account_id: i64,
) -> AppResult<HashMap<i64, bool>> {
    let domains: HashSet<String> = accounts
        .iter()
        .filter_map(|account| account.domain.clone())
        .collect();
    let mut blocked_by_domain = HashMap::new();
    let mut uncached_domains = Vec::new();
    for domain in domains {
        let key = crate::models::account_domain_block::exclude_domain_cache_key(
            current_account_id,
            &domain,
        );
        match crate::config::cache::read(redis, &key).await? {
            Some(Value::Bool(blocked)) => {
                blocked_by_domain.insert(domain, blocked);
            }
            _ => uncached_domains.push(domain),
        }
    }
    let blocked = crate::models::account::domain_blocking_map_by_domain(
        pool,
        &uncached_domains,
        current_account_id,
    )
    .await?;
    for domain in uncached_domains {
        let value = blocked.contains(&domain);
        let key = crate::models::account_domain_block::exclude_domain_cache_key(
            current_account_id,
            &domain,
        );
        crate::config::cache::write_with_expiry(
            redis,
            &key,
            &Value::Bool(value),
            Some(CACHE_SECONDS),
        )
        .await?;
        blocked_by_domain.insert(domain, value);
    }
    Ok(accounts
        .iter()
        .map(|account| {
            (
                account.id,
                account
                    .domain
                    .as_ref()
                    .and_then(|domain| blocked_by_domain.get(domain))
                    .copied()
                    .unwrap_or(false),
            )
        })
        .collect())
}
