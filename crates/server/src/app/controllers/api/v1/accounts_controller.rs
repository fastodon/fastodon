use crate::vendor::ruby_string::is_blank;
use axum::extract::{Path, RawQuery, State};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::Value;

use crate::app::controllers::concerns::api::caching_concern;
use crate::app::controllers::concerns::api::pagination::{query_pairs, DEFAULT_ACCOUNTS_LIMIT};
use crate::auth::{CurrentUser, OptionalCurrentUser};
use crate::error::{AppError, AppResult};
use crate::models::account::{self, AccountRow};
use crate::{
    app::lib::inline_renderer, app::serializers::ap_serializer, app::serializers::rest_serializer,
    AppState,
};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/api/v1/accounts",
            get(index).merge(
                axum::routing::post(create)
                    .layer(axum::middleware::map_response(registration_deprecation)),
            ),
        )
        .route("/api/v1/accounts/{id}", get(show))
        .route("/api/v1/accounts/{id}/follow", post(follow))
        .route("/api/v1/accounts/{id}/unfollow", post(unfollow))
        .route(
            "/api/v1/accounts/{id}/remove_from_followers",
            post(remove_from_followers),
        )
        .route("/api/v1/accounts/{id}/block", post(block))
        .route("/api/v1/accounts/{id}/unblock", post(unblock))
        .route("/api/v1/accounts/{id}/mute", post(mute))
        .route("/api/v1/accounts/{id}/unmute", post(unmute))
}

fn account_ids(raw: Option<&str>) -> Vec<i64> {
    let mut ids = Vec::new();
    for (key, value) in query_pairs(raw) {
        if key == "id[]" || key == "id" {
            let id = crate::vendor::ruby_coerce::to_i(&value);
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
    }
    ids
}

pub async fn index(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    RawQuery(raw): RawQuery,
) -> AppResult<Response> {
    user.require_scope(&["read", "read:accounts"])?;

    let ids = account_ids(raw.as_deref());
    if ids.len() as i64 > DEFAULT_ACCOUNTS_LIMIT {
        return Err(AppError::RawValidation(
            crate::app::controllers::api::v1::statuses_controller::MASTODON_VALIDATION_ERROR
                .to_owned(),
        ));
    }

    let rows = sqlx::query_scalar::<_, i64>(
        "SELECT accounts.id FROM accounts \
         LEFT JOIN users ON users.account_id = accounts.id \
         WHERE accounts.id = ANY($1) \
           AND accounts.requested_deletion_at IS NULL \
           AND (accounts.domain IS NOT NULL OR users.approved = TRUE) \
         ORDER BY accounts.id",
    )
    .bind(&ids)
    .fetch_all(state.reading())
    .await?;

    let viewer_account_id = user
        .0
        .as_ref()
        .filter(|user| user.user_id != 0)
        .map(|user| user.account_id);
    let mut redis = state.redis.clone();
    let mut documents = Vec::with_capacity(rows.len());
    let visible: Vec<i64> = ids.iter().copied().filter(|id| rows.contains(id)).collect();
    for row in account::find_many(state.reading(), &visible).await? {
        documents.push(ap_serializer::render_rest(
            &inline_renderer::account_doc(
                state.reading(),
                &mut redis,
                &state.runtime.renderer,
                &row,
                viewer_account_id,
            )
            .await?,
        ));
    }

    Ok(Json(Value::Array(documents)).into_response())
}

pub async fn show(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    Path(id): Path<String>,
) -> AppResult<Response> {
    user.require_scope(&["read", "read:accounts"])?;
    let id = crate::auth::parse_id(&id)?;

    let row = visible_account(&state, id).await?;
    let viewer_account_id = user
        .0
        .as_ref()
        .filter(|user| user.user_id != 0)
        .map(|user| user.account_id);

    let mut redis = state.redis.clone();
    let document = ap_serializer::render_rest(
        &inline_renderer::account_doc(
            state.reading(),
            &mut redis,
            &state.runtime.renderer,
            &row,
            viewer_account_id,
        )
        .await?,
    );

    let mut response = Json(document).into_response();
    if viewer_account_id.is_none() {
        caching_concern::cache_if_unauthenticated(&mut response);
    }
    Ok(response)
}

async fn visible_account(state: &AppState, id: i64) -> AppResult<AccountRow> {
    let row = account::find_available(state.reading(), id).await?;
    if row.is_local() {
        let user: Option<(bool, Option<chrono::NaiveDateTime>)> =
            sqlx::query_as("SELECT approved, confirmed_at FROM users WHERE account_id = $1")
                .bind(row.id)
                .fetch_optional(state.reading())
                .await?;
        match user {
            Some((approved, confirmed_at)) => {
                if !approved || confirmed_at.is_none() {
                    return Err(AppError::NotFound);
                }
            }
            None => return Err(AppError::NotFound),
        }
    }
    Ok(row)
}

async fn target(
    state: &AppState,
    user: &CurrentUser,
    id: i64,
) -> AppResult<(AccountRow, AccountRow)> {
    user.require_user()?;
    let target = visible_account(state, id).await?;
    let source = account::find(state.reading(), user.account_id).await?;
    Ok((source, target))
}

pub async fn follow(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
    request: axum::extract::Request,
) -> AppResult<Response> {
    user.require_scope(&["follow", "write", "write:follows"])?;
    let id = crate::auth::parse_id(&id)?;
    let (source, target_row) = target(&state, &user, id).await?;

    if source.id == target_row.id {
        let locale = crate::app::controllers::concerns::localized::LocaleRequest::from_uri_headers(
            request.uri(),
            request.headers(),
        )
        .resolve(&state.env, user.locale.as_deref());
        return Err(AppError::Forbidden(
            crate::app::controllers::controllers_i18n::t(&locale, "accounts.self_follow_error")
                .to_owned(),
        ));
    }

    let params = crate::vendor::action_controller::Parameters::from_request(request).await?;
    let options = crate::app::services::follow_service::Options {
        reblogs: params
            .get("reblogs")
            .map(crate::vendor::active_model::truthy_json),
        notify: params
            .get("notify")
            .map(crate::vendor::active_model::truthy_json),
        languages: params.get("languages").map(|_| params.array("languages")),
        with_rate_limit: true,
        // `ref: params[:ref]`: a non-string never matches `REF_VALUES`.
        reference: params
            .get("ref")
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned),
        ..crate::app::services::follow_service::Options::default()
    };

    let renderer = &state.runtime.renderer;
    let mut redis = state.redis.clone();
    crate::app::services::follow_service::call(
        state.writing(),
        &mut redis,
        &state.runtime.config,
        &source,
        Some(&target_row),
        &options,
        &|request| {
            ap_serializer::render(&ap_serializer::follow(
                &renderer.ctx,
                &ap_serializer::Relation {
                    uri: request.uri.clone(),
                    id: request.id,
                    account: inline_renderer::account_ref(&source),
                    target_account: inline_renderer::account_ref(&target_row),
                },
            ))
            .to_string()
        },
    )
    .await?;

    render_relationship(&state, &user, id).await
}

pub async fn unfollow(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
) -> AppResult<Response> {
    user.require_scope(&["follow", "write", "write:follows"])?;
    let id = crate::auth::parse_id(&id)?;
    let (source, target_row) = target(&state, &user, id).await?;

    let renderer = &state.runtime.renderer;
    let mut redis = state.redis.clone();
    crate::app::services::unfollow_service::call(
        state.writing(),
        &mut redis,
        &source,
        &target_row,
        false,
        |follow_id| {
            relation_payload(
                renderer,
                &source,
                &target_row,
                follow_id,
                None,
                ap_serializer::undo_follow,
            )
        },
        |request_id| {
            relation_payload(
                renderer,
                &target_row,
                &source,
                request_id,
                None,
                ap_serializer::reject_follow,
            )
        },
    )
    .await?;

    render_relationship(&state, &user, id).await
}

pub async fn remove_from_followers(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
) -> AppResult<Response> {
    user.require_scope(&["follow", "write", "write:follows"])?;
    let id = crate::auth::parse_id(&id)?;
    let (source, target_row) = target(&state, &user, id).await?;

    let mut redis = state.redis.clone();
    crate::app::services::remove_from_followers_service::call(
        state.writing(),
        &mut redis,
        &source,
        &[target_row.id],
        &state.runtime.renderer.ctx,
    )
    .await?;

    render_relationship(&state, &user, id).await
}

pub async fn block(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
) -> AppResult<Response> {
    user.require_scope(&["follow", "write", "write:blocks"])?;
    let id = crate::auth::parse_id(&id)?;
    let (source, target_row) = target(&state, &user, id).await?;

    let mut redis = state.redis.clone();
    let payload_context = crate::app::serializers::ap_hydrate::PayloadContext {
        loader: &crate::vendor::json_ld::context::NoRemoteContexts,
        authorized_fetch_mode: state.authorized_fetch_mode().await?,
        created: &crate::app::services::activitypub_context::signature_created(chrono::Utc::now()),
    };
    crate::app::services::block_service::call(
        state.writing(),
        &mut redis,
        &source,
        &target_row,
        &state.runtime.renderer,
        &payload_context,
        None,
    )
    .await?;

    render_relationship(&state, &user, id).await
}

pub async fn unblock(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
) -> AppResult<Response> {
    user.require_scope(&["follow", "write", "write:blocks"])?;
    let id = crate::auth::parse_id(&id)?;
    let (source, target_row) = target(&state, &user, id).await?;

    let renderer = &state.runtime.renderer;
    let mut redis = state.redis.clone();
    crate::app::services::unblock_service::call(
        state.writing(),
        &mut redis,
        &source,
        &target_row,
        |block| {
            relation_payload(
                renderer,
                &source,
                &target_row,
                block.id,
                block.uri.clone(),
                ap_serializer::undo_block,
            )
        },
    )
    .await?;

    render_relationship(&state, &user, id).await
}

pub async fn mute(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
    request: axum::extract::Request,
) -> AppResult<Response> {
    user.require_scope(&["follow", "write", "write:mutes"])?;
    let id = crate::auth::parse_id(&id)?;
    let (source, target_row) = target(&state, &user, id).await?;

    let params = crate::vendor::action_controller::Parameters::from_request(request).await?;
    let notifications = params
        .get("notifications")
        .map(crate::vendor::active_model::truthy_json);
    let duration = params
        .string("duration")
        .as_deref()
        .map(crate::vendor::ruby_coerce::to_i)
        .unwrap_or(0);

    let mut redis = state.redis.clone();
    crate::app::services::mute_service::call(
        state.writing(),
        &mut redis,
        &source,
        target_row.id,
        notifications,
        duration,
    )
    .await?;

    render_relationship(&state, &user, id).await
}

pub async fn unmute(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
) -> AppResult<Response> {
    user.require_scope(&["follow", "write", "write:mutes"])?;
    let id = crate::auth::parse_id(&id)?;
    let (source, target_row) = target(&state, &user, id).await?;

    let mut redis = state.redis.clone();
    crate::app::services::unmute_service::call(state.writing(), &mut redis, &source, target_row.id)
        .await?;

    render_relationship(&state, &user, id).await
}

fn relation_payload(
    renderer: &inline_renderer::Renderer,
    account: &AccountRow,
    target_account: &AccountRow,
    id: i64,
    uri: Option<String>,
    build: impl Fn(&ap_serializer::Ctx, &ap_serializer::Relation) -> ap_serializer::Doc,
) -> String {
    ap_serializer::render(&build(
        &renderer.ctx,
        &ap_serializer::Relation {
            uri,
            id,
            account: inline_renderer::account_ref(account),
            target_account: inline_renderer::account_ref(target_account),
        },
    ))
    .to_string()
}

async fn render_relationship(
    state: &AppState,
    user: &CurrentUser,
    account_id: i64,
) -> AppResult<Response> {
    let row: Option<(i64, Option<String>)> =
        sqlx::query_as("SELECT id, domain FROM accounts WHERE id = $1")
            .bind(account_id)
            .fetch_optional(state.reading())
            .await?;
    let accounts: Vec<_> = row
        .into_iter()
        .map(|(id, domain)| {
            crate::app::presenters::account_relationships_presenter::AccountReference { id, domain }
        })
        .collect();

    let mut redis = state.redis.clone();
    let relationships = crate::app::presenters::account_relationships_presenter::AccountRelationships::load(
        state.reading(),
        &mut redis,
        &accounts,
        user.account_id,
        crate::app::presenters::account_relationships_presenter::AccountRelationshipOverrides::default(),
    )
    .await?;

    Ok(
        Json(ap_serializer::render_rest(&rest_serializer::relationship(
            &relationships.relationship(account_id),
        )))
        .into_response(),
    )
}

async fn registration_deprecation(mut response: Response) -> Response {
    crate::app::controllers::concerns::deprecation_concern::deprecate_api(
        &mut response,
        chrono::NaiveDate::from_ymd_opt(2026, 10, 1).unwrap(),
        None,
    );
    response
}

pub async fn create(
    State(state): State<AppState>,
    user: OptionalCurrentUser,
    env: crate::support::action_dispatch::request::RequestEnv,
) -> AppResult<Response> {
    let user = user
        .0
        .ok_or_else(|| AppError::Unauthorized("The access token is invalid".to_owned()))?;
    user.require_scope(&["write", "write:accounts"])?;
    if user.user_id != 0 {
        return Err(AppError::Forbidden(
            "This method requires an client credentials authentication".to_owned(),
        ));
    }
    if crate::config::env::get(&state.env, "SSO_ACCOUNT_SIGN_UP")
        .is_some_and(|value| !is_blank(value))
    {
        return Err(AppError::NotPermitted);
    }

    let params = crate::vendor::action_controller::Parameters::from_body(
        env.header("content-type").unwrap_or_default(),
        &env.body,
        &env.query_string,
    )?;

    let application_id = user
        .application_id
        .ok_or_else(|| AppError::Forbidden("Not authorized".to_owned()))?;
    let scopes: String = sqlx::query_scalar("SELECT scopes FROM oauth_applications WHERE id = $1")
        .bind(application_id)
        .fetch_one(state.reading())
        .await?;

    let remote_ip: std::net::IpAddr = env
        .remote_ip(&state.env)?
        .parse()
        .map_err(|_| AppError::NotPermitted)?;

    let mut redis = state.redis.clone();
    let registrations_mode = state
        .runtime
        .settings
        .read_string(state.reading(), &mut redis, "registrations_mode")
        .await?;
    let require_invite_text = state
        .runtime
        .settings
        .read_bool(state.reading(), &mut redis, "require_invite_text")
        .await?;
    let postpone_confirmation_emails = state
        .runtime
        .settings
        .read_bool(state.reading(), &mut redis, "postpone_confirmation_emails")
        .await?;

    let sign_up = crate::models::user::SignUp {
        email: params.string("email"),
        password: params.string("password"),
        password_confirmation: params.string("password"),
        agreement: params.bool("agreement").unwrap_or(false),
        locale: params.string("locale"),
        time_zone: params.string("time_zone"),
        invite_code: params.string("invite_code"),
        date_of_birth: params
            .string("date_of_birth")
            .as_deref()
            .and_then(|value| crate::vendor::ruby_date::to_date(value).ok().flatten()),
        username: params.string("username"),
        reason: params.string("reason"),
        confirm_password: None,
        external: false,
        bypass_registration_checks: false,
        sign_up_ip: Some(remote_ip),
        created_by_application_id: Some(application_id),
        registration_form_time: None,
        website: None,
    };

    let registration = crate::app::services::app_sign_up_service::Registration {
        single_user_mode: crate::config::single_user_mode::single_user_mode(&state.env),
        omniauth_only: crate::app::helpers::registrations::omniauth_only(crate::config::env::get(
            &state.env,
            "OMNIAUTH_ONLY",
        )),
        registrations_mode,
        access_token_expires_in: None,
        use_refresh_token: false,
    };

    let registrations_mode_for_context = registration.registrations_mode.clone();
    let email_allowlist = crate::config::env::get(&state.env, "EMAIL_DOMAIN_ALLOWLIST")
        .unwrap_or_default()
        .to_owned();
    let email_denylist = crate::config::env::get(&state.env, "EMAIL_DOMAIN_DENYLIST")
        .unwrap_or_default()
        .to_owned();
    let min_age = state
        .runtime
        .settings
        .read_min_age(state.reading(), &mut redis)
        .await?
        .filter(|value| *value > 0);
    let token_id = crate::app::services::app_sign_up_service::call(
        state.writing(),
        &mut redis,
        &crate::app::services::app_sign_up_service::Application {
            id: application_id,
            scopes: scopes.clone(),
        },
        remote_ip,
        &sign_up,
        &registration,
        &crate::models::user::SignUpContext {
            registrations_mode: &registrations_mode_for_context,
            require_invite_text,
            email_allowlist: &email_allowlist,
            email_denylist: &email_denylist,
            min_age,
            postpone_confirmation_emails,
            rails_env: state.rails_env(),
            pepper: None,
        },
    )
    .await
    .map_err(|error| match error {
        AppError::RecordInvalid(error) => AppError::DetailedValidation(error.with_aliases(vec![
            ("account.username".to_owned(), "username".to_owned()),
            ("invite_request.text".to_owned(), "reason".to_owned()),
        ])),
        other => other,
    })?;

    let token: (
        String,
        Option<String>,
        Option<i32>,
        String,
        chrono::NaiveDateTime,
    ) = sqlx::query_as(
        "SELECT token, refresh_token, expires_in, scopes, created_at \
             FROM oauth_access_tokens WHERE id = $1",
    )
    .bind(token_id)
    .fetch_one(state.reading())
    .await?;

    let mut document = serde_json::Map::new();
    document.insert("access_token".to_owned(), Value::String(token.0));
    document.insert("token_type".to_owned(), Value::String("Bearer".to_owned()));
    if let Some(expires_in) = token.2 {
        document.insert("expires_in".to_owned(), Value::from(expires_in));
    }
    if let Some(refresh_token) = token.1.filter(|value| !value.is_empty()) {
        document.insert("refresh_token".to_owned(), Value::String(refresh_token));
    }
    if !token.3.is_empty() {
        document.insert("scope".to_owned(), Value::String(token.3));
    }
    document.insert(
        "created_at".to_owned(),
        Value::from(token.4.and_utc().timestamp()),
    );

    let mut response = Json(Value::Object(document)).into_response();
    response.headers_mut().insert(
        axum::http::header::CACHE_CONTROL,
        axum::http::HeaderValue::from_static("no-store, no-cache"),
    );
    response.headers_mut().insert(
        axum::http::header::PRAGMA,
        axum::http::HeaderValue::from_static("no-cache"),
    );
    Ok(response)
}
