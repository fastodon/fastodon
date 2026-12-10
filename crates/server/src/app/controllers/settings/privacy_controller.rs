use axum::extract::{ConnectInfo, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};

use crate::app::controllers::application_controller::{halt, Guards, Web};
use crate::app::controllers::settings::base_controller::{
    begin_page, finish_page, finish_redirect,
};
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::page;
use crate::app::views::settings::privacy::show::{self as show_view, EmailSubscriptions, Show};
use crate::app::views::shared::error_messages;
use crate::app::views::views_i18n::t;
use crate::error::{AppError, AppResult};
use crate::models::user_settings::{Type, UserSettings, Value as SettingValue};
use crate::vendor::action_controller::{self, Parameters};
use crate::AppState;

pub const PRIVACY_PATH: &str = "/settings/privacy";

pub fn routes() -> Router<AppState> {
    Router::new().route(PRIVACY_PATH, get(show).patch(update).put(update))
}

struct Fields {
    discoverable: Option<bool>,
    unlocked: Option<bool>,
    indexable: Option<bool>,
    show_collections: Option<bool>,
    settings: Vec<(String, SettingValue)>,
}

fn account_params(params: &Parameters, settings: &UserSettings) -> Result<Fields, AppError> {
    params.require("account")?;

    let boolean = |name: &str| {
        params
            .dig(&["account", name])
            .and_then(action_controller::to_param_string)
            .map(|value| crate::vendor::active_model::truthy(Some(value.as_str())))
    };

    let mut attributes = Vec::new();
    if let Some(serde_json::Value::Object(map)) = params.dig(&["account", "settings"]) {
        for key in settings.keys() {
            if let Some(value) = map.get(key) {
                if let Some(raw) = action_controller::to_param_string(value) {
                    attributes.push((
                        key.to_owned(),
                        match settings.type_for_attribute(key) {
                            Some(Type::Boolean) => SettingValue::Bool(
                                crate::vendor::active_model::truthy(Some(raw.as_str())),
                            ),
                            _ => SettingValue::Str(raw),
                        },
                    ));
                }
            }
        }
    }

    Ok(Fields {
        discoverable: boolean("discoverable"),
        unlocked: boolean("unlocked"),
        indexable: boolean("indexable"),
        show_collections: boolean("show_collections"),
        settings: attributes,
    })
}

pub async fn show(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers, Guards::default()).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let rendered = render_show(&state, &mut web, &[]).await;
    finish_page(&mut web, rendered)
}

pub async fn update(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    request: axum::extract::Request,
) -> Response {
    let params = match Parameters::from_request(request).await {
        Ok(params) => params,
        Err(error) => return halt(&state, error, None),
    };
    let mut web = match begin_page(&state, peer, &headers, Guards::default()).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let Some(current) = web.current.clone() else {
            return Err(AppError::Internal("missing user".to_owned()));
        };

        let mut settings = match UserSettings::load_for_user(state.reading(), current.user.id).await
        {
            Ok(settings) => settings,
            Err(error) => return Err(AppError::Internal(error.to_string())),
        };
        let fields = account_params(&params, &settings)?;

        let mut redis = state.redis.clone();
        let mut account =
            crate::models::account::find(state.writing(), current.user.account_id).await?;

        let attributes = crate::models::account::AccountAttributes {
            discoverable: fields.discoverable.map(Some),
            locked: fields.unlocked.map(|value| !value),
            indexable: fields.indexable,
            hide_collections: fields.show_collections.map(|value| Some(!value)),
            ..crate::models::account::AccountAttributes::default()
        };

        match crate::app::services::update_account_service::call(
            state.writing(),
            &mut redis,
            &mut account,
            &attributes,
        )
        .await
        {
            Ok(()) => {}
            Err(AppError::Validation(message)) => {
                let errors = vec![message];
                let rendered = render_show(&state, &mut web, &errors).await;
                return Ok(finish_page(&mut web, rendered));
            }
            Err(error) => return Err(error),
        }

        if let Err(error) = settings.update(&fields.settings) {
            return Err(AppError::Internal(format!("{error:?}")));
        }
        if let Err(error) = settings
            .save_for_user(state.writing(), &mut state.redis.clone(), current.user.id)
            .await
        {
            return Err(AppError::Internal(error.to_string()));
        }

        crate::app::workers::activitypub::update_distribution_worker::enqueue_debounced(
            &mut redis, account.id,
        )
        .await?;

        let locale = web.locale();
        web.flash.set(
            "notice",
            serde_json::Value::String(t(&locale, "generic.changes_saved_msg").to_owned()),
        );
        Ok(finish_redirect(&mut web, PRIVACY_PATH))
    }
    .await;
    web.respond(result)
}

async fn render_show(
    state: &AppState,
    web: &mut Web,
    errors: &[String],
) -> AppResult<page::Rendered> {
    let current = web
        .current
        .clone()
        .ok_or_else(|| AppError::Internal("missing user".to_owned()))?;
    let locale = web.locale();
    let account = crate::models::account::find(state.reading(), current.user.account_id).await?;
    let settings = UserSettings::load_for_user(state.reading(), current.user.id)
        .await
        .map_err(|error| AppError::Internal(error.to_string()))?;

    let count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM email_subscriptions \
         WHERE account_id = $1 AND confirmed_at IS NOT NULL",
    )
    .bind(account.id)
    .fetch_one(state.reading())
    .await?;

    let boolean = |key: &str| {
        settings
            .get(key)
            .ok()
            .and_then(|value| value.as_bool())
            .unwrap_or(false)
    };

    let subscriptions_available = crate::config::email_subscriptions::enabled(&state.env)
        && state
            .runtime
            .settings
            .read_bool(
                state.reading(),
                &mut state.redis.clone(),
                "email_subscriptions",
            )
            .await?
        && current.role.has(
            crate::models::user_role::Privilege::ManageEmailSubscriptions,
            current.everyone_permissions,
        );

    let token = web.csrf_token();
    let messages = error_messages::render(&locale, errors.len(), &[]);
    let body = show_view::render(&Show {
        locale: &locale,
        url: PRIVACY_PATH,
        account_id: account.id,
        authenticity_token: Some(&token),
        error_messages: &messages,
        discoverable: account.discoverable.unwrap_or(false),
        unlocked: !account.locked,
        indexable: account.indexable,
        setting_indexable: boolean("indexable"),
        show_application: boolean("show_application"),
        opt_in_relays: crate::models::relay::Relay::any_opt_in_enabled(state.reading()).await?,
        assets: &state.web.assets,
        email_subscriptions: subscriptions_available.then(|| EmailSubscriptions {
            enabled: boolean("email_subscriptions"),
            count,
            setting: boolean("email_subscriptions"),
            locale: &locale,
        }),
    });
    let title = show_view::page_title(&locale);
    let heading = show_view::heading(&locale);

    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: &title,
            heading: Some(&heading),
            heading_actions: None,
            body: &body,
            current_path: PRIVACY_PATH.to_owned(),
        },
    )
    .await
}
