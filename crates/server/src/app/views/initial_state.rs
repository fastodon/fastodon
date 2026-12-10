use std::collections::HashMap;

use serde_json::Value;

use crate::app::controllers::application_controller::CurrentUser;
use crate::app::presenters::initial_state_presenter::InitialStatePresenter;
use crate::app::serializers::initial_state_serializer::{
    AccountPreferences, GuestPreferences, InitialStateSerializer, MetaConfig,
};
use crate::error::{AppError, AppResult};
use crate::models::concerns::user::has_settings::HasSettings;
use crate::models::web::push_subscription::WebPushSubscription;
use crate::{
    app::lib::inline_renderer, app::serializers::ap_serializer, app::serializers::rest_serializer,
    AppState,
};

pub struct State {
    pub presenter: InitialStatePresenter,
    pub serializer: InitialStateSerializer,
}

pub async fn load(state: &AppState, current: &CurrentUser, locale: &str) -> AppResult<State> {
    load_for(state, Some(current), locale).await
}

pub async fn load_anonymous(state: &AppState, locale: &str) -> AppResult<State> {
    load_for(state, None, locale).await
}

async fn load_for(
    state: &AppState,
    current: Option<&CurrentUser>,
    locale: &str,
) -> AppResult<State> {
    let pool = state.reading();
    let viewer = current.map(|current| current.user.account_id);
    let settings = match current {
        Some(current) => Some(
            current
                .user
                .settings(pool, locale)
                .await
                .map_err(|error| AppError::Internal(error.to_string()))?,
        ),
        None => None,
    };
    let mut redis = state.redis.clone();

    let instance_settings = &state.runtime.settings;
    let hosts = state.hosts();
    let single_user_mode = crate::config::single_user_mode::single_user_mode(&state.env);
    let contact_username = instance_settings
        .read_string(pool, &mut redis, "site_contact_username")
        .await?;
    let contact_username = crate::vendor::ruby_string::strip(&contact_username)
        .strip_prefix('@')
        .unwrap_or(crate::vendor::ruby_string::strip(&contact_username));
    let contact = if contact_username.is_empty() {
        None
    } else {
        crate::models::account::find_local(pool, contact_username).await?
    };
    let owner = if single_user_mode {
        sqlx::query_scalar::<_, i64>(
            "SELECT id FROM accounts WHERE domain IS NULL AND suspended_at IS NULL AND requested_deletion_at IS NULL AND id >= 1 ORDER BY id ASC LIMIT 1",
        )
        .fetch_optional(pool)
        .await?
    } else {
        None
    };

    let mut accounts = HashMap::new();
    if let Some(account_id) = viewer {
        let current_account = crate::models::account::find(pool, account_id).await?;
        let current_account_doc = inline_renderer::account_doc(
            pool,
            &mut redis,
            &state.runtime.renderer,
            &current_account,
            viewer,
        )
        .await?;
        accounts.insert(current_account.id, current_account_doc);
    }
    if let Some(account) = contact.as_ref() {
        accounts.insert(
            account.id,
            inline_renderer::account_doc(
                pool,
                &mut redis,
                &state.runtime.renderer,
                account,
                viewer,
            )
            .await?,
        );
    }
    if let Some(owner_id) = owner {
        if let std::collections::hash_map::Entry::Vacant(e) = accounts.entry(owner_id) {
            let account = crate::models::account::find(pool, owner_id).await?;
            e.insert(
                inline_renderer::account_doc(
                    pool,
                    &mut redis,
                    &state.runtime.renderer,
                    &account,
                    viewer,
                )
                .await?,
            );
        }
    }

    let web_settings = match current {
        Some(current) => crate::models::web::setting::Setting::find_by_user(pool, current.user.id)
            .await?
            .and_then(|record| record.data)
            .unwrap_or_else(|| serde_json::json!({})),
        None => serde_json::json!({}),
    };
    let push_subscription =
        match current.and_then(|current| current.session.web_push_subscription_id) {
            Some(id) => Some(push_subscription_doc(
                state,
                &WebPushSubscription::find(pool, id).await?,
            )),
            None => None,
        };
    let mascot = crate::app::presenters::instance_presenter::mascot(pool, &mut redis)
        .await?
        .map(|upload| upload.file_url(&state.runtime.renderer.paperclip, None))
        .filter(|url| !url.is_empty());
    let read_string = |key: &'static str| async move {
        state
            .runtime
            .settings
            .read_string(pool, &mut state.redis.clone(), key)
            .await
    };
    let read_bool = |key: &'static str| async move {
        state
            .runtime
            .settings
            .read_bool(pool, &mut state.redis.clone(), key)
            .await
    };
    let (
        registrations_mode,
        trends_enabled,
        activity_api_enabled,
        profile_directory,
        status_page_url,
        title,
        landing_page,
        local_live_feed_access,
        remote_live_feed_access,
        local_topic_feed_access,
        remote_topic_feed_access,
    ) = tokio::try_join!(
        read_string("registrations_mode"),
        read_bool("trends"),
        read_bool("activity_api_enabled"),
        read_bool("profile_directory"),
        read_string("status_page_url"),
        read_string("site_title"),
        read_string("landing_page"),
        read_string("local_live_feed_access"),
        read_string("remote_live_feed_access"),
        read_string("local_topic_feed_access"),
        read_string("remote_topic_feed_access"),
    )?;
    let wrapstodon = match crate::app::lib::annual_report::current_campaign(
        pool,
        &mut redis,
        instance_settings,
        chrono::Utc::now(),
    )
    .await?
    {
        Some(year) if viewer.is_some() => {
            let (report_state, _) = crate::app::lib::annual_report::state(
                &state.database,
                &mut redis,
                instance_settings,
                viewer.unwrap_or_default(),
                year,
                chrono::Utc::now(),
            )
            .await?;
            Some(
                crate::app::serializers::initial_state_serializer::Wrapstodon {
                    year,
                    state: Value::String(report_state.name().to_owned()),
                },
            )
        }
        _ => None,
    };
    let meta = MetaConfig {
        activity_api_enabled,
        domain: crate::vendor::idna2003::to_unicode(&hosts.local_domain),
        limited_federation_mode: state.runtime.config.limited_federation_mode,
        locale: locale.to_owned(),
        mascot,
        custom_app_icon: crate::app::presenters::instance_presenter::app_icon(pool, &mut redis)
            .await?
            .map(|upload| upload.file_url(&state.runtime.renderer.paperclip, Some("120"))),
        profile_directory,
        registrations_open: crate::app::helpers::registrations::registrations_open(
            &registrations_mode,
        ) && !single_user_mode,
        repository: state.runtime.config.source.repository.clone(),
        search_enabled: crate::config::chewy::Elasticsearch::resolve(&state.env, state.rails_env())
            .enabled,
        single_user_mode,
        source_url: crate::app::presenters::instance_presenter::source_url(&state.env),
        sso_redirect: sso_redirect(state),
        status_page_url,
        streaming_api_base_url: hosts.streaming_api_base_url,
        title,
        landing_page,
        trends_enabled,
        version: crate::app::presenters::instance_presenter::version(&state.env),
        terms_of_service_enabled: crate::models::terms_of_service::TermsOfService::current(pool)
            .await?
            .is_some(),
        local_live_feed_access,
        remote_live_feed_access,
        local_topic_feed_access,
        remote_topic_feed_access,
    };
    let token = match current {
        Some(current) => current.session.token(pool).await?,
        None => None,
    };
    let everyone_permissions = match current {
        Some(current) => current.everyone_permissions,
        None => {
            crate::models::user_role::UserRoleRow::everyone(pool)
                .await?
                .permissions
        }
    };
    let presenter = InitialStatePresenter {
        settings: web_settings,
        push_subscription,
        token,
        current_account_id: viewer,
        admin_account_id: contact.as_ref().map(|account| account.id),
        owner_account_id: owner,
        role: current.map(|current| current.role.clone()),
        everyone_permissions,
        ..Default::default()
    };
    let serializer = InitialStateSerializer {
        meta,
        guest_preferences: GuestPreferences::default(),
        account_preferences: settings
            .as_ref()
            .map(|settings| account_preferences(settings, trends_enabled, wrapstodon)),
        accounts,
        features: state
            .runtime
            .config
            .experimental_features
            .as_deref()
            .unwrap_or_default()
            .split(',')
            .map(str::trim)
            .filter(|feature| !feature.is_empty())
            .map(str::to_owned)
            .collect(),
    };
    Ok(State {
        presenter,
        serializer,
    })
}

fn account_preferences(
    settings: &HasSettings,
    trends_enabled: bool,
    wrapstodon: Option<crate::app::serializers::initial_state_serializer::Wrapstodon>,
) -> AccountPreferences {
    AccountPreferences {
        boost_modal: settings.setting_boost_modal(),
        quick_boosting: settings.setting_quick_boosting(),
        delete_modal: settings.setting_delete_modal(),
        missing_alt_text_modal: setting_bool(settings, "web.missing_alt_text_modal"),
        auto_play_gif: settings.setting_auto_play_gif(),
        display_media: settings.setting_display_media().unwrap_or_default(),
        expand_spoilers: settings.setting_expand_spoilers(),
        reduce_motion: settings.setting_reduce_motion(),
        disable_swiping: settings.setting_disable_swiping(),
        disable_hover_cards: settings.setting_disable_hover_cards(),
        advanced_layout: settings.setting_advanced_layout(),
        use_blurhash: settings.setting_use_blurhash(),
        use_pending_items: settings.setting_use_pending_items(),
        show_trends: trends_enabled && settings.setting_trends(),
        display_own_boosts: setting_bool(settings, "display_own_boosts"),
        display_own_posts: setting_bool(settings, "display_own_posts"),
        show_stats_in_feed: setting_bool(settings, "web.show_stats_in_feed"),
        emoji_style: setting_string(settings, "web.emoji_style"),
        wrapstodon,
        default_privacy: settings.setting_default_privacy(),
        default_sensitive: settings.setting_default_sensitive(),
        default_language: settings.preferred_posting_language(),
        default_quote_policy: settings.setting_default_quote_policy(),
    }
}

fn setting_bool(settings: &HasSettings, key: &str) -> bool {
    settings
        .settings
        .get(key)
        .ok()
        .and_then(|value| value.as_bool())
        .unwrap_or(false)
}

fn setting_string(settings: &HasSettings, key: &str) -> String {
    settings
        .settings
        .get(key)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_default()
}

fn push_subscription_doc(state: &AppState, record: &WebPushSubscription) -> ap_serializer::Doc {
    let data = record.data_value();
    rest_serializer::web_push_subscription(&rest_serializer::WebPushSubscription {
        id: record.id,
        endpoint: Some(record.endpoint.clone()),
        standard: record.standard,
        alerts: data
            .and_then(|data| data.get("alerts").cloned())
            .unwrap_or(Value::Null),
        server_key: crate::config::env::get(&state.env, "VAPID_PUBLIC_KEY")
            .unwrap_or_default()
            .to_owned(),
        policy: data
            .and_then(|data| data.get("policy"))
            .and_then(crate::vendor::action_controller::to_param_string),
    })
}

fn sso_redirect(state: &AppState) -> Option<String> {
    if !crate::app::controllers::concerns::web_app_controller_concern::single_sign_on_login(
        &state.env,
    ) {
        return None;
    }
    let provider = crate::app::lib::content_security_policy::omniauth_providers(&state.env)
        .into_iter()
        .next()?;
    let name = match provider {
        crate::app::lib::content_security_policy::OmniauthProvider::Cas(_) => "cas",
        crate::app::lib::content_security_policy::OmniauthProvider::Saml { .. } => "saml",
        crate::app::lib::content_security_policy::OmniauthProvider::OpenidConnect { .. } => {
            "openid_connect"
        }
    };
    Some(format!("/auth/auth/{name}"))
}
