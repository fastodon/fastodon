use redis::aio::ConnectionManager;
use serde_json::{json, Value};
use sqlx::PgPool;

use crate::app::lib::text_formatter;
use crate::app::services::activitypub_context::Context;
use crate::app::services::activitypub_fetch_remote_status_service::Outcome;
use crate::app::services::activitypub_process_activity_service::{ActorVerifier, ItemOutcome};
use crate::app::services::fetch_remote_status_service;
use crate::config::cache;
use crate::error::AppResult;
use crate::models::account;
use crate::models::concerns::attachmentable::Storage;
use crate::models::custom_emoji::CustomEmojiRow;
use crate::vendor::ruby_string;

pub const MAX_EXPIRATION: i64 = 7 * 24 * 60 * 60;

pub fn to_key(kind: &str, ids: &[Option<&str>]) -> String {
    let joined = ids
        .iter()
        .flatten()
        .map(|id| ruby_string::downcase(id))
        .collect::<Vec<_>>()
        .join(":");
    format!("{kind}:{joined}")
}

pub async fn status<V: ActorVerifier + Sync>(
    verifier: &V,
    context: &mut Context<'_>,
    storage: &Storage<'_>,
    url: &str,
) -> AppResult<Option<i64>> {
    let key = to_key("status", &[Some(url)]);
    if let Some(hit) = cache::read(context.redis, &key).await? {
        return Ok(hit.as_i64());
    }

    let found =
        fetch_remote_status_service::call(verifier, context, storage, url, None, None, None)
            .await?
            .and_then(status_id_from_outcome);
    let encoded = found.map_or(Value::Null, Value::from);
    cache::write_with_expiry(context.redis, &key, &encoded, Some(MAX_EXPIRATION)).await?;
    Ok(found)
}

pub fn status_id_from_outcome(outcome: Outcome) -> Option<i64> {
    match outcome {
        Outcome::LocalStatus(id) => Some(id),
        Outcome::OrphanedStatus(id) => id,
        Outcome::Performed(item) => match *item {
            ItemOutcome::Create(
                crate::app::lib::activitypub_activity::create::Outcome::Existing(id)
                | crate::app::lib::activitypub_activity::create::Outcome::Created(id),
            )
            | ItemOutcome::Announce(
                crate::app::lib::activitypub_activity::announce::Outcome::Existing(id)
                | crate::app::lib::activitypub_activity::announce::Outcome::Created(id),
            )
            | ItemOutcome::Update(
                crate::app::lib::activitypub_activity::update::Outcome::StatusUpdated(id),
            ) => Some(id),
            _ => None,
        },
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MentionAccount {
    pub id: i64,
    pub username: String,
    pub domain: Option<String>,
    pub url: Option<String>,
}

impl MentionAccount {
    pub fn to_account_ref(&self) -> crate::app::lib::activitypub_tag_manager::AccountRef {
        crate::app::lib::activitypub_tag_manager::AccountRef {
            id: self.id,
            username: self.username.clone(),
            local: self.domain.is_none(),
            instance_actor: self.id == account::INSTANCE_ACTOR_ID,
            numeric_ap_id: false,
            uri: None,
            url: self.url.clone(),
            followers_url: None,
        }
    }

    pub fn to_formatter_account(&self, routes: &crate::config::Routes) -> text_formatter::Account {
        let uris = crate::app::lib::activitypub_tag_manager::Uris::new(routes.clone());
        text_formatter::Account {
            username: self.username.clone(),
            domain: self.domain.clone(),
            pretty_acct: self.pretty_acct(),
            url: uris
                .url_for(&crate::app::lib::activitypub_tag_manager::Target::Account(
                    self.to_account_ref(),
                ))
                .unwrap_or_default(),
        }
    }

    pub fn pretty_acct(&self) -> String {
        if self.username.starts_with("! ") {
            return format!("{}@handle.invalid", self.id);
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
        if self.username.starts_with("! ") {
            return self.id.to_string();
        }
        self.username.clone()
    }

    fn from_json(value: &Value) -> Option<Self> {
        Some(Self {
            id: value.get("id")?.as_i64()?,
            username: value.get("username")?.as_str()?.to_owned(),
            domain: value
                .get("domain")
                .and_then(Value::as_str)
                .map(str::to_owned),
            url: value.get("url").and_then(Value::as_str).map(str::to_owned),
        })
    }

    fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "username": self.username,
            "domain": self.domain,
            "url": self.url,
        })
    }
}

pub async fn mention(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    username: &str,
    domain: Option<&str>,
) -> AppResult<Option<MentionAccount>> {
    Ok(mentions(pool, redis, &[(username, domain)])
        .await?
        .pop()
        .flatten())
}

/// [`mention`] for several accounts: one cache read, then the database for each miss.
pub async fn mentions(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    accounts: &[(&str, Option<&str>)],
) -> AppResult<Vec<Option<MentionAccount>>> {
    let keys: Vec<String> = accounts
        .iter()
        .map(|(username, domain)| to_key("mention", &[Some(username), *domain]))
        .collect();
    let hits = cache::read_multi(redis, &keys).await?;
    let mut found = Vec::with_capacity(accounts.len());
    for ((key, hit), (username, domain)) in keys.iter().zip(hits).zip(accounts) {
        if let Some(hit) = hit {
            found.push(MentionAccount::from_json(&hit));
            continue;
        }
        let account = account::find_remote(pool, username, *domain)
            .await?
            .map(|row| MentionAccount {
                id: row.id,
                username: row.username,
                domain: row.domain,
                url: row.url,
            });
        let encoded = account
            .as_ref()
            .map_or(Value::Null, MentionAccount::to_json);
        cache::write_with_expiry(redis, key, &encoded, Some(MAX_EXPIRATION)).await?;
        found.push(account);
    }
    Ok(found)
}

pub async fn emoji(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    shortcodes: &[String],
    domain: Option<&str>,
) -> AppResult<Vec<CustomEmojiRow>> {
    if shortcodes.is_empty() {
        return Ok(Vec::new());
    }

    let keys: Vec<String> = shortcodes
        .iter()
        .map(|shortcode| to_key("emoji", &[Some(shortcode.as_str()), domain]))
        .collect();

    let cached: Vec<Option<CustomEmojiRow>> = cache::read_multi(redis, &keys)
        .await?
        .into_iter()
        .map(|hit| hit.and_then(|value| serde_json::from_value(value).ok()))
        .collect();
    let any_uncached = cached.iter().any(Option::is_none);

    let mut uncached: Vec<CustomEmojiRow> = Vec::new();
    if any_uncached {
        uncached = sqlx::query_as::<_, CustomEmojiRow>(sqlx::AssertSqlSafe(format!(
            "SELECT {columns} FROM custom_emojis \
             WHERE disabled = FALSE AND shortcode = ANY($1) AND domain IS NOT DISTINCT FROM $2",
            columns = crate::models::custom_emoji::COLUMNS
        )))
        .bind(shortcodes)
        .bind(domain)
        .fetch_all(pool)
        .await?;

        for row in &uncached {
            let key = to_key("emoji", &[Some(row.shortcode.as_str()), domain]);
            cache::write_with_expiry(
                redis,
                &key,
                &serde_json::to_value(row)?,
                Some(MAX_EXPIRATION),
            )
            .await?;
        }
    }

    Ok(shortcodes
        .iter()
        .enumerate()
        .filter_map(|(index, shortcode)| {
            cached[index].clone().or_else(|| {
                uncached
                    .iter()
                    .find(|row| &row.shortcode == shortcode)
                    .cloned()
            })
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_status_fetched_again_is_cached_as_found() {
        let updated = Outcome::Performed(Box::new(ItemOutcome::Update(
            crate::app::lib::activitypub_activity::update::Outcome::StatusUpdated(7),
        )));
        assert_eq!(status_id_from_outcome(updated), Some(7));
    }

    #[test]
    fn a_local_mention_key_has_no_empty_segment() {
        assert_eq!(to_key("mention", &[Some("Alice"), None]), "mention:alice");
        assert_eq!(
            to_key("mention", &[Some("Alice"), Some("EXAMPLE.com")]),
            "mention:alice:example.com"
        );
    }

    #[test]
    fn the_key_uses_ruby_downcase() {
        assert_eq!(to_key("emoji", &[Some("ΟΔΟΣ")]), "emoji:οδοσ");
    }

    #[test]
    fn remote_fetch_outcomes_return_the_status_rails_returns() {
        use crate::app::lib::activitypub_activity::{announce, create};

        for (outcome, expected) in [
            (Outcome::LocalStatus(1), Some(1)),
            (Outcome::OrphanedStatus(Some(2)), Some(2)),
            (
                Outcome::Performed(Box::new(ItemOutcome::Create(create::Outcome::Created(3)))),
                Some(3),
            ),
            (
                Outcome::Performed(Box::new(ItemOutcome::Announce(
                    announce::Outcome::Existing(4),
                ))),
                Some(4),
            ),
            (Outcome::Unusable, None),
        ] {
            assert_eq!(status_id_from_outcome(outcome), expected);
        }
    }
}
