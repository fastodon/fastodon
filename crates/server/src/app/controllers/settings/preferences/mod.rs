pub mod base_controller;
pub mod posting_defaults_controller;

use axum::extract::{ConnectInfo, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};

use crate::app::controllers::application_controller::{redirect_to, Guards, Web};
use crate::app::controllers::settings::base_controller::{
    begin_page, finish_error, finish_page, finish_redirect,
};
use crate::app::helpers::{languages_helper, settings_helper, theme_helper};
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::page;
use crate::app::views::settings::preferences::{
    appearance, notifications, other, posting_defaults,
};
use crate::app::views::shared::error_messages;
use crate::app::views::views_i18n::t;
use crate::error::{AppError, AppResult};
use crate::models::user_settings::UserSettings;
use crate::vendor::action_controller::Parameters;
use crate::AppState;

pub const PREFERENCES_PATH: &str = "/settings/preferences";

pub const APPEARANCE_PATH: &str = "/settings/preferences/appearance";

pub const NOTIFICATIONS_PATH: &str = "/settings/preferences/notifications";

pub const OTHER_PATH: &str = "/settings/preferences/other";

pub const POSTING_DEFAULTS_PATH: &str = "/settings/preferences/posting_defaults";

pub const DEFAULT_TIME_ZONE: &str = "Etc/UTC";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Appearance,
    Notifications,
    Other,
    PostingDefaults,
}

impl Kind {
    pub fn path(self) -> &'static str {
        match self {
            Self::Appearance => APPEARANCE_PATH,
            Self::Notifications => NOTIFICATIONS_PATH,
            Self::Other => OTHER_PATH,
            Self::PostingDefaults => POSTING_DEFAULTS_PATH,
        }
    }
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(PREFERENCES_PATH, get(preferences))
        .route(
            APPEARANCE_PATH,
            get(show_appearance)
                .patch(update_appearance)
                .put(update_appearance),
        )
        .route(
            NOTIFICATIONS_PATH,
            get(show_notifications)
                .patch(update_notifications)
                .put(update_notifications),
        )
        .route(
            OTHER_PATH,
            get(show_other).patch(update_other).put(update_other),
        )
        .route(
            POSTING_DEFAULTS_PATH,
            get(show_posting_defaults)
                .patch(update_posting_defaults)
                .put(update_posting_defaults),
        )
}

async fn preferences() -> Response {
    redirect_to(APPEARANCE_PATH, None)
}

macro_rules! actions {
    ($show:ident, $update:ident, $kind:expr) => {
        pub async fn $show(
            State(state): State<AppState>,
            peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
            headers: HeaderMap,
        ) -> Response {
            show(state, peer, headers, $kind).await
        }

        pub async fn $update(
            State(state): State<AppState>,
            peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
            headers: HeaderMap,
            request: axum::extract::Request,
        ) -> Response {
            update(state, peer, headers, request, $kind).await
        }
    };
}

actions!(show_appearance, update_appearance, Kind::Appearance);
actions!(
    show_notifications,
    update_notifications,
    Kind::Notifications
);
actions!(show_other, update_other, Kind::Other);
actions!(
    show_posting_defaults,
    update_posting_defaults,
    Kind::PostingDefaults
);

async fn show(
    state: AppState,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    kind: Kind,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers, Guards::default()).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let rendered = render(&state, &mut web, kind, &[]).await;
    finish_page(&mut web, rendered)
}

async fn update(
    state: AppState,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    request: axum::extract::Request,
    kind: Kind,
) -> Response {
    let params = match Parameters::from_request(request).await {
        Ok(params) => params,
        Err(error) => {
            return crate::app::controllers::application_controller::halt(&state, error, None);
        }
    };
    let mut web = match begin_page(&state, peer, &headers, Guards::default()).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let settings = load_settings(&state, &web).await?;
        let fields = if kind == Kind::PostingDefaults {
            posting_defaults_controller::user_params(&params, &settings)?
        } else {
            base_controller::user_params(&params, &settings)?
        };
        Ok(
            match base_controller::update(&state, &mut web, &fields).await {
                Ok(Ok(locale)) => {
                    web.flash.set(
                        "notice",
                        serde_json::Value::String(
                            t(&locale, "generic.changes_saved_msg").to_owned(),
                        ),
                    );
                    finish_redirect(&mut web, kind.path())
                }
                Ok(Err(errors)) => {
                    let rendered = render(&state, &mut web, kind, &errors).await;
                    finish_page(&mut web, rendered)
                }
                Err(error) => finish_error(&mut web, error),
            },
        )
    }
    .await;
    web.respond(result)
}

/// `Mastodon::Feature.moderation_subscriptions_enabled?`.
fn moderation_subscriptions_enabled(state: &AppState) -> bool {
    crate::support::mastodon::feature::moderation_subscriptions_enabled(
        state.runtime.config.experimental_features.as_deref(),
    )
}

async fn load_settings(state: &AppState, web: &Web) -> AppResult<UserSettings> {
    let current = web
        .current
        .as_ref()
        .ok_or_else(|| AppError::Internal("missing user".to_owned()))?;
    UserSettings::load_for_user(state.reading(), current.user.id)
        .await
        .map_err(|error| AppError::Internal(error.to_string()))
}

fn language_options(locale: &str, codes: &[String]) -> Vec<(String, String)> {
    let none = t(locale, "generic.none");
    codes
        .iter()
        .map(|code| {
            (
                languages_helper::native_locale_name(Some(code), none),
                code.clone(),
            )
        })
        .collect()
}

async fn render(
    state: &AppState,
    web: &mut Web,
    kind: Kind,
    errors: &[String],
) -> AppResult<page::Rendered> {
    let current = web
        .current
        .clone()
        .ok_or_else(|| AppError::Internal("missing user".to_owned()))?;
    let locale = web.locale();
    let settings = load_settings(state, web).await?;
    let token = web.csrf_token();

    let boolean = |key: &str| settings.get(key).ok().and_then(|value| value.as_bool());
    let string = |key: &str| {
        settings
            .get(key)
            .ok()
            .and_then(|value| value.as_str().map(str::to_owned))
    };
    let collection = |key: &str| settings_helper::user_settings_collection(&settings, key);

    let (body, page_title, heading_actions) = match kind {
        Kind::Other => {
            let languages = language_options(&locale, &settings_helper::filterable_languages());
            let chosen: Vec<String> = sqlx::query_scalar::<_, Option<Vec<String>>>(
                "SELECT chosen_languages FROM users WHERE id = $1",
            )
            .bind(current.user.id)
            .fetch_one(state.reading())
            .await?
            .unwrap_or_default();
            let messages = error_messages::render(&locale, errors.len(), errors);
            (
                other::render(&other::Other {
                    locale: &locale,
                    url: OTHER_PATH,
                    authenticity_token: Some(&token),
                    error_messages: &messages,
                    aggregate_reblogs: boolean("aggregate_reblogs").unwrap_or(false),
                    languages: &languages,
                    chosen_languages: &chosen,
                }),
                other::page_title(&locale),
                other::heading_actions(&locale),
            )
        }
        Kind::Notifications => {
            let events: Vec<bool> = notifications::EMAIL_EVENTS
                .iter()
                .map(|key| boolean(&format!("notification_emails.{key}")).unwrap_or(false))
                .collect();
            let privilege = |privilege| current.role.has(privilege, current.everyone_permissions);
            use crate::models::user_role::Privilege;
            let email = |required, key: &str| {
                privilege(required)
                    .then(|| boolean(&format!("notification_emails.{key}")).unwrap_or_default())
            };
            let software_update_url = &state.runtime.config.software_update_url;
            let updates_enabled =
                crate::models::software_update::SoftwareUpdate::check_enabled(software_update_url)
                    && privilege(Privilege::ViewDevops);
            let software_updates = updates_enabled
                .then(|| string("notification_emails.software_updates"))
                .flatten();
            let end_of_support = updates_enabled
                .then(|| boolean("notification_emails.end_of_support").unwrap_or(true));
            let messages = error_messages::render(&locale, errors.len(), errors);
            (
                notifications::render(&notifications::Notifications {
                    locale: &locale,
                    url: NOTIFICATIONS_PATH,
                    authenticity_token: Some(&token),
                    error_messages: &messages,
                    email_events: &events,
                    always_send_emails: boolean("always_send_emails").unwrap_or(false),
                    report: email(Privilege::ManageReports, "report"),
                    appeal: email(Privilege::ManageAppeals, "appeal"),
                    pending_account: email(Privilege::ManageUsers, "pending_account"),
                    trends: email(Privilege::ManageTaxonomies, "trends"),
                    moderation_suggestions: moderation_subscriptions_enabled(state)
                        .then(|| email(Privilege::ManageFederation, "moderation_suggestions"))
                        .flatten(),
                    end_of_support,
                    software_updates: software_updates.as_deref(),
                }),
                notifications::page_title(&locale),
                notifications::heading_actions(&locale),
            )
        }
        Kind::PostingDefaults => {
            let languages = language_options(&locale, &settings_helper::filterable_languages());
            let locked: bool = sqlx::query_scalar("SELECT locked FROM accounts WHERE id = $1")
                .bind(current.user.account_id)
                .fetch_one(state.reading())
                .await?;
            let default_privacy = string("default_privacy")
                .unwrap_or_else(|| if locked { "private" } else { "public" }.to_owned());
            let quote_policy =
                string("default_quote_policy").unwrap_or_else(|| "public".to_owned());
            let default_language = string("default_language");
            let visibilities = crate::models::status::Visibility::selectable();
            let messages = error_messages::render(&locale, errors.len(), errors);
            (
                posting_defaults::render(&posting_defaults::PostingDefaults {
                    locale: &locale,
                    url: POSTING_DEFAULTS_PATH,
                    authenticity_token: Some(&token),
                    error_messages: &messages,
                    visibilities: &visibilities,
                    default_privacy: &default_privacy,
                    split_default_privacy: posting_defaults_controller::split_default_privacy(
                        &default_privacy,
                    ),
                    split_default_privacy_discoverable:
                        posting_defaults_controller::split_default_privacy_discoverable(
                            &default_privacy,
                        ),
                    default_quote_policy: &quote_policy,
                    languages: &languages,
                    default_language: default_language.as_deref(),
                    default_sensitive: boolean("default_sensitive").unwrap_or(false),
                }),
                posting_defaults::page_title(&locale),
                posting_defaults::heading_actions(&locale),
            )
        }
        Kind::Appearance => {
            let ui_codes = settings_helper::ui_languages(&crate::config::i18n::AVAILABLE_LOCALES);
            let ui = language_options(&locale, &ui_codes);
            let zones: Vec<(String, String)> = settings_helper::time_zone_options()
                .map_err(|error| AppError::Internal(error.to_string()))?
                .into_iter()
                .map(|(label, identifier)| (label, identifier.to_owned()))
                .collect();
            let user_time_zone: Option<String> =
                sqlx::query_scalar("SELECT time_zone FROM users WHERE id = $1")
                    .bind(current.user.id)
                    .fetch_one(state.reading())
                    .await?;
            let themes: Vec<(String, Vec<String>)> = state
                .web
                .themes
                .names()
                .iter()
                .map(|name| {
                    (
                        name.clone(),
                        state.web.themes.available_theme_colors(name).to_vec(),
                    )
                })
                .collect();
            let user_theme = string("theme");
            let current_theme = theme_helper::current_theme(
                state.reading(),
                &mut state.redis.clone(),
                &state.runtime.settings,
                state.web.themes.names(),
                user_theme.as_deref(),
            )
            .await?;
            (
                appearance::render(&appearance::Appearance {
                    locale: &locale,
                    url: APPEARANCE_PATH,
                    authenticity_token: Some(&token),
                    ui_languages: &ui,
                    selected_locale: &locale,
                    time_zones: &zones,
                    selected_time_zone: user_time_zone.as_deref().unwrap_or(DEFAULT_TIME_ZONE),
                    themes: &themes,
                    theme: user_theme.as_deref().unwrap_or_default(),
                    theme_colors: state.web.themes.available_theme_colors(&current_theme),
                    theme_color: &string("web.theme_color").unwrap_or_default(),
                    color_schemes: &collection("web.color_scheme"),
                    color_scheme: &string("web.color_scheme").unwrap_or_default(),
                    contrasts: &collection("web.contrast"),
                    contrast: &string("web.contrast").unwrap_or_default(),
                    emoji_styles: &collection("web.emoji_style"),
                    emoji_style: &string("web.emoji_style").unwrap_or_default(),
                    display_medias: &collection("web.display_media"),
                    display_media: &string("web.display_media").unwrap_or_default(),
                    use_pending_items: boolean("web.use_pending_items").unwrap_or(false),
                    auto_play: boolean("web.auto_play").unwrap_or(false),
                    reduce_motion: boolean("web.reduce_motion").unwrap_or(false),
                    disable_swiping: boolean("web.disable_swiping").unwrap_or(false),
                    disable_hover_cards: boolean("web.disable_hover_cards").unwrap_or(false),
                    use_system_font: boolean("web.use_system_font").unwrap_or(false),
                    use_system_scrollbars: boolean("web.use_system_scrollbars").unwrap_or(false),
                    reblog_modal: boolean("web.reblog_modal").unwrap_or(false),
                    quick_boosting: boolean("web.quick_boosting").unwrap_or(false),
                    use_blurhash: boolean("web.use_blurhash").unwrap_or(false),
                    expand_content_warnings: boolean("web.expand_content_warnings")
                        .unwrap_or(false),
                    advanced_layout: boolean("web.advanced_layout").unwrap_or(false),
                    show_stats_in_feed: boolean("web.show_stats_in_feed").unwrap_or(false),
                    display_own_boosts: boolean("display_own_boosts").unwrap_or(false),
                    display_own_posts: boolean("display_own_posts").unwrap_or(false),
                    delete_modal: boolean("web.delete_modal").unwrap_or(false),
                    missing_alt_text_modal: boolean("web.missing_alt_text_modal").unwrap_or(false),
                    assets: &state.web.assets,
                }),
                appearance::page_title(&locale),
                appearance::heading_actions(&locale),
            )
        }
    };

    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: &page_title,
            heading: None,
            heading_actions: Some(&heading_actions),
            body: &body,
            current_path: kind.path().to_owned(),
        },
    )
    .await
}
