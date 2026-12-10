use axum::extract::{Request, State};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::Value;

use crate::auth::CurrentUser;
use crate::error::AppError;
use crate::error::AppResult;
use crate::models::account::{self, AccountAttributes, AccountRow, MediaKind, StagedMedia};
use crate::models::concerns::attachmentable::Storage;
use crate::models::concerns::user::has_settings::HasSettings;
use crate::models::user_role::UserRoleRow;
use crate::vendor::action_controller::Parameters;
use crate::{app::serializers::ap_serializer, app::serializers::rest_serializer as rest, AppState};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/accounts/verify_credentials", get(show))
        .route(
            "/api/v1/accounts/update_credentials",
            axum::routing::patch(update),
        )
}

/// `skip_before_action :require_functional!, only: [:show]` and `require_potential_user!`.
pub async fn show(
    State(state): State<AppState>,
    parts: axum::http::request::Parts,
) -> AppResult<Response> {
    let remote_ip =
        crate::app::controllers::api::base_controller::remote_ip_of(&parts, &state.env)?;
    let user =
        CurrentUser::authenticate_skipping_functional(&parts.headers, &state, Some(&remote_ip))
            .await?;
    user.require_scope(&["profile", "read", "read:accounts"])?;
    require_potential_user(&user, parts.uri.query())?;
    let account = account::find(state.reading(), user.account_id).await?;
    Ok(Json(credential_account(&state, &user, &account).await?).into_response())
}

/// Laxer version of `require_user!` to allow apps know about unconfirmed accounts.
fn require_potential_user(user: &CurrentUser, query: Option<&str>) -> AppResult<()> {
    let query = Parameters::query_strings(query)?;
    if !crate::vendor::active_model::truthy(query.get("allow_nonfunctional").map(String::as_str)) {
        return user.require_user();
    }
    if user.user_id == 0 {
        return Err(AppError::RawValidation(
            crate::app::controllers::api::base_controller::UNAUTHENTICATED_MESSAGE.to_owned(),
        ));
    }
    Ok(())
}

pub async fn update(
    State(state): State<AppState>,
    user: CurrentUser,
    request: Request,
) -> AppResult<Response> {
    user.require_scope(&["write", "write:accounts"])?;

    let mut account = account::find(state.writing(), user.account_id).await?;
    let params = Parameters::from_request(request).await?;

    match apply(&state, &mut account, &params, false).await {
        Ok(()) => {}
        Err(AppError::RecordInvalid(error)) => {
            return Ok(
                crate::app::controllers::api::v1::collections_controller::validation_body(&error),
            );
        }
        Err(other) => return Err(other),
    }

    update_settings(&state, &user, &params).await?;

    let mut redis = state.redis.clone();
    crate::app::workers::activitypub::update_distribution_worker::enqueue_debounced(
        &mut redis, account.id,
    )
    .await?;

    Ok(Json(credential_account(&state, &user, &account).await?).into_response())
}

pub async fn update_settings(
    state: &AppState,
    user: &CurrentUser,
    params: &Parameters,
) -> AppResult<Option<()>> {
    use crate::models::user_settings::{UserSettings, Value as SettingValue};

    let Some(source) = params.get("source").and_then(Value::as_object) else {
        return Ok(None);
    };

    let locale = crate::app::controllers::concerns::localized::current_locale(&state.env);
    let current = HasSettings::load(state.reading(), user.user_id, &locale)
        .await
        .map_err(|error| AppError::Internal(error.to_string()))?;

    let mut settings = UserSettings::load_for_user(state.writing(), user.user_id)
        .await
        .map_err(|error| AppError::Internal(error.to_string()))?;

    let assign = |settings: &mut UserSettings, key: &str, value: SettingValue| {
        settings
            .set(key, value)
            .map_err(|error| AppError::Validation(format!("{error:?}")))
    };

    assign(
        &mut settings,
        "default_privacy",
        match source.get("privacy") {
            Some(Value::String(value)) => SettingValue::Str(value.clone()),
            _ => SettingValue::Str(current.setting_default_privacy()),
        },
    )?;
    assign(
        &mut settings,
        "default_sensitive",
        match source.get("sensitive") {
            Some(value) => SettingValue::Bool(crate::vendor::active_model::truthy_json(value)),
            None => SettingValue::Bool(current.setting_default_sensitive()),
        },
    )?;
    assign(
        &mut settings,
        "default_language",
        match source.get("language") {
            Some(Value::String(value)) => SettingValue::Str(value.clone()),
            _ => match current.setting_default_language() {
                Some(value) => SettingValue::Str(value),
                None => SettingValue::Absent,
            },
        },
    )?;
    assign(
        &mut settings,
        "default_quote_policy",
        match source.get("quote_policy") {
            Some(Value::String(value)) => SettingValue::Str(value.clone()),
            _ => SettingValue::Str(current.setting_default_quote_policy()),
        },
    )?;

    settings
        .save_for_user(state.writing(), &mut state.redis.clone(), user.user_id)
        .await
        .map_err(|error| AppError::Internal(error.to_string()))?;

    Ok(Some(()))
}

pub async fn apply(
    state: &AppState,
    account: &mut AccountRow,
    params: &Parameters,
    allow_profile_only: bool,
) -> Result<(), AppError> {
    let backend = state.runtime.storage_backend()?;
    let storage = Storage {
        options: &state.runtime.renderer.paperclip,
        store: &backend,
    };

    let mut staged: Vec<StagedMedia> = Vec::new();
    for (key, kind) in [("avatar", MediaKind::Avatar), ("header", MediaKind::Header)] {
        if let Some(file) = params.file(key) {
            staged.push(
                account::assign_local_media(account, kind, &file.bytes, &file.original_filename)
                    .await?,
            );
        }
    }

    let attributes = attributes_from(params, allow_profile_only);
    let mut redis = state.redis.clone();
    if staged.is_empty() {
        crate::app::services::update_account_service::call(
            state.writing(),
            &mut redis,
            account,
            &attributes,
        )
        .await?;
    } else {
        crate::app::services::update_account_service::call_preassigned(
            state.writing(),
            &mut redis,
            account,
            &attributes,
        )
        .await?;
    }

    for entry in &staged {
        account::write_staged_media(account, entry, &storage)
            .await
            .map_err(|error| AppError::Internal(format!("{error:?}")))?;
    }

    Ok(())
}

fn attributes_from(params: &Parameters, allow_profile_only: bool) -> AccountAttributes {
    let bot = params.bool("bot");
    AccountAttributes {
        display_name: params.string("display_name"),
        note: params.string("note"),
        actor_type: bot.map(|bot| Some(if bot { "Service" } else { "Person" }.to_owned())),
        locked: params.bool("locked"),
        discoverable: params
            .get("discoverable")
            .map(|_| params.bool("discoverable")),
        indexable: params.bool("indexable"),
        hide_collections: params
            .get("hide_collections")
            .map(|_| params.bool("hide_collections")),
        avatar_description: params.string("avatar_description"),
        header_description: params.string("header_description"),
        show_media: allow_profile_only
            .then(|| params.bool("show_media"))
            .flatten(),
        show_media_replies: allow_profile_only
            .then(|| params.bool("show_media_replies"))
            .flatten(),
        show_featured: allow_profile_only
            .then(|| params.bool("show_featured"))
            .flatten(),
        fields: fields_attributes(params),
        attribution_domains: params
            .get("attribution_domains")
            .map(|_| Some(params.array("attribution_domains"))),
        ..AccountAttributes::default()
    }
}

fn fields_attributes(params: &Parameters) -> Option<Value> {
    let raw = params.get("fields_attributes")?;
    let entries: Vec<&Value> = match raw {
        Value::Array(items) => items.iter().collect(),
        Value::Object(map) => map.values().collect(),
        _ => return None,
    };
    Some(Value::Array(
        entries
            .into_iter()
            .filter_map(|entry| entry.as_object())
            .map(|entry| {
                serde_json::json!({
                    "name": entry.get("name").and_then(Value::as_str).unwrap_or_default(),
                    "value": entry.get("value").and_then(Value::as_str).unwrap_or_default(),
                })
            })
            .collect(),
    ))
}

pub async fn credential_account(
    state: &AppState,
    user: &CurrentUser,
    account: &AccountRow,
) -> AppResult<Value> {
    let mut redis = state.redis.clone();
    let renderer = &state.runtime.renderer;
    let base = crate::app::lib::inline_renderer::account_doc(
        state.reading(),
        &mut redis,
        renderer,
        account,
        Some(account.id),
    )
    .await?;

    let locale = crate::app::controllers::concerns::localized::current_locale(&state.env);
    let settings = HasSettings::load(state.reading(), user.user_id, &locale)
        .await
        .map_err(|error| AppError::Internal(error.to_string()))?;

    let follow_requests_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM (SELECT 1 FROM follow_requests \
         INNER JOIN accounts ON accounts.id = follow_requests.account_id \
         WHERE follow_requests.target_account_id = $1 AND accounts.suspended_at IS NULL AND accounts.requested_deletion_at IS NULL LIMIT 40) AS capped",
    )
    .bind(account.id)
    .fetch_one(state.reading())
    .await?;

    let source = rest::credential_source(&rest::CredentialSource {
        privacy: Value::String(settings.setting_default_privacy()),
        sensitive: Value::Bool(settings.setting_default_sensitive()),
        language: settings
            .setting_default_language()
            .map_or(Value::Null, Value::String),
        note: Some(account.note.clone()),
        fields: account
            .fields()
            .iter()
            .map(crate::models::account_field::Field::to_h)
            .collect(),
        follow_requests_count,
        hide_collections: account.hide_collections.map_or(Value::Null, Value::Bool),
        discoverable: account.discoverable.map_or(Value::Null, Value::Bool),
        indexable: Value::Bool(account.indexable),
        attribution_domains: Value::from(account.attribution_domains.clone().unwrap_or_default()),
        quote_policy: Value::String(settings.setting_default_quote_policy()),
    });

    let role = match user.user.role_id {
        Some(role_id) => {
            let row = UserRoleRow::find(state.reading(), role_id).await?;
            Some(rest::role(&rest::Role {
                id: row.id,
                name: Some(row.name.clone()),
                permissions: row.permissions.to_string(),
                color: Some(row.color.clone()),
                highlighted: row.highlighted,
                collection_limit: i64::from(row.collection_limit),
            }))
        }
        None => None,
    };

    let standing = crate::models::user::AccountStanding {
        deleted: account.requested_deletion_at.is_some() && !account.is_instance_actor(),
        suspended: account.suspended_at.is_some() && !account.is_instance_actor(),
        memorial: account.memorial,
    };
    let reason = user
        .user
        .nonfunctional_reason(standing, user.role_requires_2fa);
    let state = rest::credential_state(&rest::CredentialState {
        functional: reason.is_none() && account.moved_to_account_id.is_none(),
        confirmed: user.user.confirmed,
        approved: user.user.approved,
        error_code: reason.map(|reason| reason.code().to_owned()),
        error: reason.map(|reason| {
            crate::app::views::views_i18n::t(
                &locale,
                &format!("accounts.api_errors.{}", reason.code()),
            )
            .to_owned()
        }),
    });

    Ok(ap_serializer::render_rest(&rest::credential_account(
        &base, source, state, role,
    )))
}
