//! `SEO::PersonSerializer`: an account as a schema.org `Person`.

use serde_json::{json, Value};

use super::interaction_counter;
use crate::vendor::ruby_string::is_blank;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Person {
    pub display_name: String,
    pub username: String,
    pub local_username_and_domain: String,
    /// `ActivityPub::TagManager.instance.url_for(object)`.
    pub url: Option<String>,
    /// The account's counters, clamped at zero as `AccountStat` reads them.
    pub followers_count: i64,
    pub following_count: i64,
    pub statuses_count: i64,
    pub note: String,
    /// `full_asset_url(object.avatar.url(:original))`.
    pub image: String,
}

impl Person {
    /// The account's facts; `avatar_url` is `full_asset_url(account.avatar.url(:original))`.
    pub fn of(
        state: &crate::AppState,
        account: &crate::models::account::AccountRow,
        stats: &crate::models::account::AccountStat,
        avatar_url: &str,
    ) -> Self {
        Self {
            display_name: account.display_name.clone(),
            username: account.username.clone(),
            // `Account#local_username_and_domain` names the local domain, whatever the account's.
            local_username_and_domain: format!(
                "{}@{}",
                account.username,
                state.hosts().local_domain
            ),
            url: state.runtime.renderer.ctx.uris.url_for(
                &crate::app::lib::activitypub_tag_manager::Target::Account(
                    crate::app::lib::inline_renderer::account_ref(account),
                ),
            ),
            followers_count: stats.followers_count.max(0),
            following_count: stats.following_count.max(0),
            statuses_count: stats.statuses_count.max(0),
            note: account.note.clone(),
            image: avatar_url.to_owned(),
        }
    }
}

pub fn serializable_hash(person: &Person) -> Value {
    // `display_name.presence || username`
    let name = if is_blank(&person.display_name) {
        &person.username
    } else {
        &person.display_name
    };
    json!({
        "type": "Person",
        "name": name,
        "alternate_name": person.local_username_and_domain,
        "identifier": person.local_username_and_domain,
        "interaction_statistic": [
            interaction_counter("https://schema.org/FollowAction", person.followers_count),
        ],
        "agent_interaction_statistic": [
            interaction_counter("https://schema.org/WriteAction", person.statuses_count),
            interaction_counter("https://schema.org/FollowAction", person.following_count),
        ],
        "description": person.note,
        "image": person.image,
        "url": person.url,
    })
}
