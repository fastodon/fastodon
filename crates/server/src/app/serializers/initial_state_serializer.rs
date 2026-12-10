use std::collections::HashMap;

use serde_json::{Map, Value};

use crate::app::presenters::initial_state_presenter::InitialStatePresenter;
use crate::app::serializers::ap_serializer::Doc;
use crate::error::{AppError, AppResult};

#[derive(Debug, Clone, Default)]
pub struct MetaConfig {
    pub activity_api_enabled: bool,
    pub domain: String,
    pub limited_federation_mode: bool,
    pub locale: String,
    pub mascot: Option<String>,
    pub custom_app_icon: Option<String>,
    pub profile_directory: bool,
    pub registrations_open: bool,
    pub repository: String,
    pub search_enabled: bool,
    pub single_user_mode: bool,
    pub source_url: String,
    pub sso_redirect: Option<String>,
    pub status_page_url: String,
    pub streaming_api_base_url: String,
    pub title: String,
    pub landing_page: String,
    pub trends_enabled: bool,
    pub version: String,
    pub terms_of_service_enabled: bool,
    pub local_live_feed_access: String,
    pub remote_live_feed_access: String,
    pub local_topic_feed_access: String,
    pub remote_topic_feed_access: String,
}

#[derive(Debug, Clone, Default)]
pub struct GuestPreferences {
    pub auto_play_gif: bool,
    pub display_media: String,
    pub reduce_motion: bool,
    pub use_blurhash: bool,
}

#[derive(Debug, Clone, Default)]
pub struct AccountPreferences {
    pub boost_modal: bool,
    pub quick_boosting: bool,
    pub delete_modal: bool,
    pub missing_alt_text_modal: bool,
    pub auto_play_gif: bool,
    pub display_media: String,
    pub expand_spoilers: bool,
    pub reduce_motion: bool,
    pub disable_swiping: bool,
    pub disable_hover_cards: bool,
    pub advanced_layout: bool,
    pub use_blurhash: bool,
    pub use_pending_items: bool,
    pub show_trends: bool,
    pub emoji_style: String,
    pub display_own_boosts: bool,
    pub display_own_posts: bool,
    pub show_stats_in_feed: bool,
    pub wrapstodon: Option<Wrapstodon>,
    pub default_privacy: String,
    pub default_sensitive: bool,
    pub default_language: Option<String>,
    pub default_quote_policy: String,
}

#[derive(Debug, Clone)]
pub struct Wrapstodon {
    pub year: i32,
    pub state: Value,
}

#[derive(Debug, Clone, Default)]
pub struct InitialStateSerializer {
    pub meta: MetaConfig,
    pub guest_preferences: GuestPreferences,
    pub account_preferences: Option<AccountPreferences>,
    pub accounts: HashMap<i64, Doc>,
    pub features: Vec<String>,
}

impl InitialStateSerializer {
    pub async fn serialize(
        &self,
        presenter: &InitialStatePresenter,
        pool: &sqlx::PgPool,
        software_update_url: &str,
        runtime_version: &crate::support::version::GemVersion,
    ) -> AppResult<Value> {
        if presenter.current_account_id.is_some() && self.account_preferences.is_none() {
            return Err(AppError::Internal(
                "missing initial-state account preferences".to_owned(),
            ));
        }
        let mut root = Map::new();
        root.insert("meta".to_owned(), self.meta(presenter));
        root.insert("compose".to_owned(), self.compose(presenter));
        root.insert("accounts".to_owned(), self.accounts(presenter)?);
        root.insert(
            "media_attachments".to_owned(),
            serde_json::json!({
                "accept_content_types": crate::models::media_attachment::supported_file_extensions()
                    .into_iter()
                    .chain(crate::models::media_attachment::supported_mime_types())
                    .collect::<Vec<_>>()
            }),
        );
        root.insert("settings".to_owned(), presenter.settings.clone());
        root.insert(
            "languages".to_owned(),
            Value::Array(
                crate::app::helpers::languages_helper::supported_locales()
                    .iter()
                    .map(|(key, (standard, native))| serde_json::json!([key, standard, native]))
                    .collect(),
            ),
        );
        root.insert(
            "features".to_owned(),
            Value::Array(self.features.iter().cloned().map(Value::String).collect()),
        );
        if presenter.can_view_devops()
            && crate::models::software_update::SoftwareUpdate::check_enabled(software_update_url)
        {
            root.insert(
                "critical_updates_pending".to_owned(),
                Value::Bool(
                    presenter
                        .critical_updates_pending(pool, software_update_url, runtime_version)
                        .await?,
                ),
            );
        }
        root.insert(
            "push_subscription".to_owned(),
            presenter
                .push_subscription
                .as_ref()
                .map(crate::app::serializers::ap_serializer::render_rest)
                .unwrap_or(Value::Null),
        );
        root.insert(
            "role".to_owned(),
            presenter
                .role_doc()
                .as_ref()
                .map(crate::app::serializers::ap_serializer::render_rest)
                .unwrap_or(Value::Null),
        );
        Ok(Value::Object(root))
    }

    fn meta(&self, presenter: &InitialStatePresenter) -> Value {
        let mut store = Map::new();
        store.insert(
            "access_token".to_owned(),
            presenter
                .token
                .clone()
                .map(Value::String)
                .unwrap_or(Value::Null),
        );
        store.insert(
            "activity_api_enabled".to_owned(),
            Value::Bool(self.meta.activity_api_enabled),
        );
        store.insert("admin".to_owned(), string_id(presenter.admin_account_id));
        store.insert("domain".to_owned(), Value::String(self.meta.domain.clone()));
        store.insert(
            "limited_federation_mode".to_owned(),
            Value::Bool(self.meta.limited_federation_mode),
        );
        store.insert("locale".to_owned(), Value::String(self.meta.locale.clone()));
        store.insert(
            "mascot".to_owned(),
            self.meta
                .mascot
                .clone()
                .map(Value::String)
                .unwrap_or(Value::Null),
        );
        store.insert(
            "profile_directory".to_owned(),
            Value::Bool(self.meta.profile_directory),
        );
        store.insert(
            "registrations_open".to_owned(),
            Value::Bool(self.meta.registrations_open),
        );
        store.insert(
            "repository".to_owned(),
            Value::String(self.meta.repository.clone()),
        );
        store.insert(
            "search_enabled".to_owned(),
            Value::Bool(self.meta.search_enabled),
        );
        store.insert(
            "single_user_mode".to_owned(),
            Value::Bool(self.meta.single_user_mode),
        );
        store.insert(
            "source_url".to_owned(),
            Value::String(self.meta.source_url.clone()),
        );
        store.insert(
            "sso_redirect".to_owned(),
            self.meta
                .sso_redirect
                .clone()
                .map(Value::String)
                .unwrap_or(Value::Null),
        );
        store.insert(
            "status_page_url".to_owned(),
            Value::String(self.meta.status_page_url.clone()),
        );
        store.insert(
            "streaming_api_base_url".to_owned(),
            Value::String(self.meta.streaming_api_base_url.clone()),
        );
        store.insert("title".to_owned(), Value::String(self.meta.title.clone()));
        store.insert(
            "custom_app_icon".to_owned(),
            serde_json::json!(self.meta.custom_app_icon),
        );
        store.insert(
            "landing_page".to_owned(),
            Value::String(self.meta.landing_page.clone()),
        );
        store.insert(
            "trends_enabled".to_owned(),
            Value::Bool(self.meta.trends_enabled),
        );
        store.insert(
            "version".to_owned(),
            Value::String(self.meta.version.clone()),
        );
        store.insert(
            "terms_of_service_enabled".to_owned(),
            Value::Bool(self.meta.terms_of_service_enabled),
        );
        store.insert(
            "local_live_feed_access".to_owned(),
            Value::String(self.meta.local_live_feed_access.clone()),
        );
        store.insert(
            "remote_live_feed_access".to_owned(),
            Value::String(self.meta.remote_live_feed_access.clone()),
        );
        store.insert(
            "local_topic_feed_access".to_owned(),
            Value::String(self.meta.local_topic_feed_access.clone()),
        );
        store.insert(
            "remote_topic_feed_access".to_owned(),
            Value::String(self.meta.remote_topic_feed_access.clone()),
        );

        if let Some(preferences) = presenter
            .current_account_id
            .and(self.account_preferences.as_ref())
        {
            store.insert("me".to_owned(), string_id(presenter.current_account_id));
            store.insert(
                "boost_modal".to_owned(),
                Value::Bool(preferences.boost_modal),
            );
            store.insert(
                "quick_boosting".to_owned(),
                Value::Bool(preferences.quick_boosting),
            );
            store.insert(
                "delete_modal".to_owned(),
                Value::Bool(preferences.delete_modal),
            );
            store.insert(
                "missing_alt_text_modal".to_owned(),
                Value::Bool(preferences.missing_alt_text_modal),
            );
            store.insert(
                "auto_play_gif".to_owned(),
                Value::Bool(preferences.auto_play_gif),
            );
            store.insert(
                "display_media".to_owned(),
                Value::String(preferences.display_media.clone()),
            );
            store.insert(
                "expand_spoilers".to_owned(),
                Value::Bool(preferences.expand_spoilers),
            );
            store.insert(
                "reduce_motion".to_owned(),
                Value::Bool(preferences.reduce_motion),
            );
            store.insert(
                "disable_swiping".to_owned(),
                Value::Bool(preferences.disable_swiping),
            );
            store.insert(
                "disable_hover_cards".to_owned(),
                Value::Bool(preferences.disable_hover_cards),
            );
            store.insert(
                "advanced_layout".to_owned(),
                Value::Bool(preferences.advanced_layout),
            );
            store.insert(
                "use_blurhash".to_owned(),
                Value::Bool(preferences.use_blurhash),
            );
            store.insert(
                "use_pending_items".to_owned(),
                Value::Bool(preferences.use_pending_items),
            );
            store.insert(
                "show_trends".to_owned(),
                Value::Bool(self.meta.trends_enabled && preferences.show_trends),
            );
            store.insert(
                "emoji_style".to_owned(),
                Value::String(preferences.emoji_style.clone()),
            );
            store.insert(
                "display_own_boosts".to_owned(),
                Value::Bool(preferences.display_own_boosts),
            );
            store.insert(
                "display_own_posts".to_owned(),
                Value::Bool(preferences.display_own_posts),
            );
            store.insert(
                "show_stats_in_feed".to_owned(),
                Value::Bool(preferences.show_stats_in_feed),
            );
            store.insert(
                "wrapstodon".to_owned(),
                preferences
                    .wrapstodon
                    .as_ref()
                    .map(|wrapstodon| {
                        serde_json::json!({
                            "year": wrapstodon.year,
                            "state": wrapstodon.state
                        })
                    })
                    .unwrap_or(Value::Null),
            );
        } else {
            store.insert(
                "auto_play_gif".to_owned(),
                Value::Bool(self.guest_preferences.auto_play_gif),
            );
            store.insert(
                "display_media".to_owned(),
                Value::String(self.guest_preferences.display_media.clone()),
            );
            store.insert(
                "reduce_motion".to_owned(),
                Value::Bool(self.guest_preferences.reduce_motion),
            );
            store.insert(
                "use_blurhash".to_owned(),
                Value::Bool(self.guest_preferences.use_blurhash),
            );
        }

        if presenter.disabled_account_id.is_some() {
            store.insert(
                "disabled_account_id".to_owned(),
                string_id(presenter.disabled_account_id),
            );
        }
        if presenter.moved_to_account_id.is_some() {
            store.insert(
                "moved_to_account_id".to_owned(),
                string_id(presenter.moved_to_account_id),
            );
        }
        if self.meta.single_user_mode {
            store.insert("owner".to_owned(), string_id(presenter.owner_account_id));
        }

        Value::Object(store)
    }

    fn compose(&self, presenter: &InitialStatePresenter) -> Value {
        let mut store = Map::new();
        if let Some(preferences) = presenter
            .current_account_id
            .and(self.account_preferences.as_ref())
        {
            store.insert("me".to_owned(), string_id(presenter.current_account_id));
            store.insert(
                "default_privacy".to_owned(),
                Value::String(
                    presenter
                        .visibility
                        .clone()
                        .unwrap_or_else(|| preferences.default_privacy.clone()),
                ),
            );
            store.insert(
                "default_sensitive".to_owned(),
                Value::Bool(preferences.default_sensitive),
            );
            store.insert(
                "default_language".to_owned(),
                preferences
                    .default_language
                    .clone()
                    .map(Value::String)
                    .unwrap_or(Value::Null),
            );
            store.insert(
                "default_quote_policy".to_owned(),
                Value::String(preferences.default_quote_policy.clone()),
            );
        }
        if let Some(text) = &presenter.text {
            store.insert("text".to_owned(), Value::String(text.clone()));
        }
        Value::Object(store)
    }

    fn accounts(&self, presenter: &InitialStatePresenter) -> AppResult<Value> {
        let mut store = Map::new();
        for id in [
            presenter.current_account_id,
            presenter.admin_account_id,
            presenter.owner_account_id,
            presenter.disabled_account_id,
            presenter.moved_to_account_id,
        ]
        .into_iter()
        .flatten()
        {
            let document = self.accounts.get(&id).ok_or_else(|| {
                AppError::Internal(format!("missing initial-state account document {id}"))
            })?;
            store.insert(
                id.to_string(),
                crate::app::serializers::ap_serializer::render_rest(document),
            );
        }
        Ok(Value::Object(store))
    }
}

fn string_id(id: Option<i64>) -> Value {
    id.map(|id| Value::String(id.to_string()))
        .unwrap_or(Value::Null)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn anonymous_and_account_state_follow_the_ruby_branches() {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .connect_lazy("postgres://localhost/mastodon")
            .unwrap();
        let version = crate::support::version::GemVersion::parse("4.6.3");
        let serializer = InitialStateSerializer {
            meta: MetaConfig {
                domain: "example.com".to_owned(),
                locale: "en".to_owned(),
                trends_enabled: true,
                single_user_mode: true,
                ..Default::default()
            },
            guest_preferences: GuestPreferences {
                auto_play_gif: true,
                display_media: "default".to_owned(),
                reduce_motion: false,
                use_blurhash: true,
            },
            ..Default::default()
        };
        let guest = InitialStatePresenter {
            settings: serde_json::json!({}),
            text: Some(String::new()),
            ..Default::default()
        };
        let value = serializer
            .serialize(&guest, &pool, "", &version)
            .await
            .unwrap();
        assert_eq!(value["meta"]["auto_play_gif"], true);
        assert_eq!(value["meta"]["owner"], Value::Null);
        assert_eq!(value["compose"]["text"], "");
        assert_eq!(value["push_subscription"], Value::Null);
        assert_eq!(value["role"], Value::Null);
        assert!(value.get("critical_updates_pending").is_none());
        // Mastodon 5 withholds HEIC, HEIF and AVIF: three extensions and three MIME types fewer.
        assert_eq!(
            value["media_attachments"]["accept_content_types"]
                .as_array()
                .unwrap()
                .len(),
            44
        );

        let mut accounts = HashMap::new();
        accounts.insert(7, Doc::new().attr("id", "7"));
        let serializer = InitialStateSerializer {
            meta: MetaConfig {
                trends_enabled: false,
                ..Default::default()
            },
            account_preferences: Some(AccountPreferences {
                display_media: "show_all".to_owned(),
                emoji_style: "native".to_owned(),
                default_privacy: "private".to_owned(),
                default_language: Some("fr".to_owned()),
                default_quote_policy: "followers".to_owned(),
                show_trends: true,
                ..Default::default()
            }),
            accounts,
            ..Default::default()
        };
        let account = InitialStatePresenter {
            settings: serde_json::json!({ "theme": "default" }),
            current_account_id: Some(7),
            visibility: Some("direct".to_owned()),
            ..Default::default()
        };
        let value = serializer
            .serialize(&account, &pool, "", &version)
            .await
            .unwrap();
        assert_eq!(value["meta"]["me"], "7");
        assert_eq!(value["meta"]["show_trends"], false);
        assert_eq!(value["compose"]["default_privacy"], "direct");
        assert_eq!(value["compose"]["default_language"], "fr");
        assert_eq!(value["accounts"]["7"]["id"], "7");
        assert_eq!(value["settings"]["theme"], "default");
    }
}
