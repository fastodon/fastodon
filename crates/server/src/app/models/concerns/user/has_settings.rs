use sqlx::PgPool;

use crate::models::user_settings::{PersistenceError, UserSettings, Value};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Persistence(#[from] PersistenceError),
    #[error(transparent)]
    Database(#[from] sqlx::Error),
    #[error("{0:?}")]
    Setting(crate::models::user_settings::Error),
}

pub struct HasSettings {
    pub settings: UserSettings,
    locale: Option<String>,
    i18n_locale: String,
    account_locked: bool,
}

impl HasSettings {
    pub async fn load(pool: &PgPool, user_id: i64, i18n_locale: &str) -> Result<Self, Error> {
        let (locale, account_locked): (Option<String>, bool) = sqlx::query_as(
            "SELECT users.locale,accounts.locked FROM users JOIN accounts ON accounts.id=users.account_id WHERE users.id=$1",
        )
        .bind(user_id)
        .fetch_one(pool)
        .await?;
        Ok(Self {
            settings: UserSettings::load_for_user(pool, user_id).await?,
            locale,
            i18n_locale: i18n_locale.to_owned(),
            account_locked,
        })
    }

    pub async fn update(
        &mut self,
        pool: &PgPool,
        redis: &mut redis::aio::ConnectionManager,
        user_id: i64,
        attributes: &[(String, Value)],
    ) -> Result<(), Error> {
        self.settings.update(attributes).map_err(Error::Setting)?;
        self.settings.save_for_user(pool, redis, user_id).await?;
        Ok(())
    }

    pub fn b(&self, key: &str) -> bool {
        self.settings
            .get(key)
            .ok()
            .and_then(|value| value.as_bool())
            .unwrap_or(false)
    }

    pub fn s(&self, key: &str) -> Option<String> {
        self.settings
            .get(key)
            .ok()
            .and_then(|value| value.as_str().map(str::to_owned))
    }

    pub fn prefers_noindex(&self) -> bool {
        self.b("noindex")
    }
    pub fn email_subscriptions_enabled(&self) -> bool {
        self.b("email_subscriptions")
    }
    pub fn preferred_posting_language(&self) -> Option<String> {
        crate::app::helpers::languages_helper::valid_locale_cascade([
            self.s("default_language").as_deref(),
            self.locale.as_deref(),
            Some(&self.i18n_locale),
        ])
    }
    pub fn setting_auto_play_gif(&self) -> bool {
        self.b("web.auto_play")
    }
    pub fn setting_display_own_boosts(&self) -> bool {
        self.b("display_own_boosts")
    }
    pub fn setting_display_own_posts(&self) -> bool {
        self.b("display_own_posts")
    }
    pub fn setting_default_sensitive(&self) -> bool {
        self.b("default_sensitive")
    }
    pub fn setting_boost_modal(&self) -> bool {
        self.b("web.reblog_modal")
    }
    pub fn setting_quick_boosting(&self) -> bool {
        self.b("web.quick_boosting")
    }
    pub fn setting_delete_modal(&self) -> bool {
        self.b("web.delete_modal")
    }
    pub fn setting_reduce_motion(&self) -> bool {
        self.b("web.reduce_motion")
    }
    pub fn setting_display_media(&self) -> Option<String> {
        self.s("web.display_media")
    }
    pub fn setting_expand_spoilers(&self) -> bool {
        self.b("web.expand_content_warnings")
    }
    pub fn setting_default_language(&self) -> Option<String> {
        self.s("default_language")
    }
    pub fn setting_aggregate_reblogs(&self) -> bool {
        self.b("aggregate_reblogs")
    }
    pub fn setting_advanced_layout(&self) -> bool {
        self.b("web.advanced_layout")
    }
    pub fn setting_use_blurhash(&self) -> bool {
        self.b("web.use_blurhash")
    }
    pub fn setting_use_pending_items(&self) -> bool {
        self.b("web.use_pending_items")
    }
    pub fn setting_trends(&self) -> bool {
        self.b("web.trends")
    }
    pub fn setting_disable_swiping(&self) -> bool {
        self.b("web.disable_swiping")
    }
    pub fn setting_disable_hover_cards(&self) -> bool {
        self.b("web.disable_hover_cards")
    }
    pub fn setting_default_privacy(&self) -> String {
        self.s("default_privacy").unwrap_or_else(|| {
            if self.account_locked {
                "private"
            } else {
                "public"
            }
            .to_owned()
        })
    }
    pub fn setting_default_quote_policy(&self) -> String {
        self.s("default_quote_policy")
            .unwrap_or_else(|| "public".to_owned())
    }
    pub fn allows_report_emails(&self) -> bool {
        self.b("notification_emails.report")
    }
    pub fn allows_appeal_emails(&self) -> bool {
        self.b("notification_emails.appeal")
    }
    pub fn allows_trends_review_emails(&self) -> bool {
        self.b("notification_emails.trends")
    }
    pub fn show_all_media(&self) -> bool {
        self.s("web.display_media").as_deref() == Some("show_all")
    }
    pub fn hide_all_media(&self) -> bool {
        self.s("web.display_media").as_deref() == Some("hide_all")
    }
}
