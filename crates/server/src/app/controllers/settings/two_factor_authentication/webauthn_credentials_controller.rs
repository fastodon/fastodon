use axum::extract::{ConnectInfo, Path, RawQuery, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get};
use axum::{Extension, Json, Router};

use crate::app::controllers::application_controller::{halt, Web};
use crate::app::controllers::settings::base_controller::{
    begin_page, finish_error, finish_page, finish_redirect,
};
use crate::app::controllers::settings::two_factor_authentication_methods_controller as methods;
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::page;
use crate::app::views::settings::two_factor_authentication::webauthn_credentials::{
    index::{self as index_view, Credential, Index},
    new::{self as new_view, New},
};
use crate::app::views::views_i18n::t;
use crate::error::{AppError, AppResult};
use crate::models::webauthn_credential::{NewWebauthnCredential, WebauthnCredential};
use crate::vendor::action_controller::Parameters;
use crate::AppState;

pub const PATH_ROOT: &str = "/settings/security_keys";
pub const NEW_PATH: &str = "/settings/security_keys/new";
pub const OPTIONS_PATH: &str = "/settings/security_keys/options";
pub const ENTRYPOINT: &str = "two_factor_authentication.ts";
pub const CHALLENGE_KEY: &str = "webauthn_challenge";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(PATH_ROOT, get(index).post(create))
        .route(NEW_PATH, get(new))
        .route(OPTIONS_PATH, get(options))
        .route(&format!("{PATH_ROOT}/{{id}}"), delete(destroy))
}

pub async fn index(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
) -> Response {
    let mut web = match begin_page(
        &state,
        peer,
        &headers,
        crate::app::controllers::application_controller::Guards::SKIP_SELF_DESTRUCT_AND_FUNCTIONAL,
    )
    .await
    {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    if let Some(response) = redirect_invalid_webauthn(&state, &mut web).await {
        return response;
    }
    let rendered = render_index(&state, &mut web).await;
    finish_page(&mut web, rendered)
}

pub async fn new(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    RawQuery(raw): RawQuery,
) -> Response {
    let mut web = match begin_page(
        &state,
        peer,
        &headers,
        crate::app::controllers::application_controller::Guards::SKIP_SELF_DESTRUCT_AND_FUNCTIONAL,
    )
    .await
    {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let query = Parameters::query_strings(raw.as_deref())?;
        if let Some(response) = methods::challenge(
            &state,
            &mut web,
            &Parameters::default(),
            &query,
            NEW_PATH,
            "get",
        )
        .await?
        {
            return Ok(response);
        }
        let rendered = render_new(&state, &mut web).await;
        Ok(finish_page(&mut web, rendered))
    }
    .await;
    web.respond(result)
}

pub async fn options(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
) -> Response {
    let mut web = match begin_page(
        &state,
        peer,
        &headers,
        crate::app::controllers::application_controller::Guards::SKIP_SELF_DESTRUCT_AND_FUNCTIONAL,
    )
    .await
    {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let Some(current) = web.current.clone() else {
            return Err(AppError::Internal("missing user".to_owned()));
        };
        let generated_id = crate::vendor::webauthn::generate_user_id();
        let row: (String, String) = sqlx::query_as(
            "WITH updated AS (UPDATE users SET \
             webauthn_id=COALESCE(webauthn_id,$2),\
             updated_at=CASE WHEN webauthn_id IS NULL THEN now() ELSE updated_at END \
             WHERE id=$1 RETURNING account_id,webauthn_id) \
             SELECT a.username,u.webauthn_id FROM updated u JOIN accounts a ON a.id=u.account_id",
        )
        .bind(current.user.id)
        .bind(generated_id)
        .fetch_one(state.writing())
        .await?;
        let exclude: Vec<String> = sqlx::query_scalar(
            "SELECT external_id FROM webauthn_credentials WHERE user_id=$1 ORDER BY id ASC",
        )
        .bind(current.user.id)
        .fetch_all(state.reading())
        .await?;
        let options = crate::vendor::webauthn::options_for_create(&row.0, &row.1, exclude);
        web.rails_session.set(
            CHALLENGE_KEY,
            serde_json::Value::String(options.challenge.clone()),
        );
        Ok(web.finish(Json(options.as_json()).into_response()))
    }
    .await;
    web.respond(result)
}

pub async fn create(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    request: axum::extract::Request,
) -> Response {
    let params = match Parameters::from_request(request).await {
        Ok(params) => params,
        Err(error) => return halt(&state, error, None),
    };
    let mut web = match begin_page(
        &state,
        peer,
        &headers,
        crate::app::controllers::application_controller::Guards::SKIP_SELF_DESTRUCT_AND_FUNCTIONAL,
    )
    .await
    {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let Some(current) = web.current.clone() else {
            return Err(AppError::Internal("missing user".to_owned()));
        };
        // `JSON.parse(params.require(:credential))`; a malformed credential, like one that
        // fails verification (`WebAuthn::Error`), re-renders the form.
        let credential = match params.require("credential")? {
            serde_json::Value::String(text) => match serde_json::from_str(text) {
                Ok(credential) => credential,
                Err(_) => {
                    return render_creation_error(
                        &state,
                        &mut web,
                        StatusCode::UNPROCESSABLE_ENTITY,
                    )
                    .await
                }
            },
            other => {
                return Err(AppError::Internal(format!(
                    "no implicit conversion of {other} into String"
                )))
            }
        };
        let challenge = web
            .rails_session
            .get_str(CHALLENGE_KEY)
            .unwrap_or_default()
            .to_owned();
        let nickname = params.string("nickname");
        let hosts = state.hosts();
        let origin = format!(
            "{}://{}",
            if hosts.use_https { "https" } else { "http" },
            hosts.web_domain
        );
        let origins = vec![origin];
        let Ok(registration) = crate::vendor::webauthn::verify_registration(
            &credential,
            &challenge,
            &origins,
            &crate::vendor::webauthn::rp_id(&hosts.web_domain),
        ) else {
            return render_creation_error(&state, &mut web, StatusCode::UNPROCESSABLE_ENTITY).await;
        };
        let saved = WebauthnCredential::create(
            state.writing(),
            NewWebauthnCredential {
                external_id: Some(registration.id),
                nickname: nickname.clone(),
                public_key: Some(registration.public_key),
                sign_count: Some(i128::from(registration.sign_count)),
                user_id: Some(current.user.id),
            },
        )
        .await;
        let saved = match saved {
            Ok(saved) => saved,
            Err(error) if credential_validation_error(&error) => {
                return render_creation_error(&state, &mut web, StatusCode::UNPROCESSABLE_ENTITY)
                    .await;
            }
            Err(error) => return Err(error),
        };

        let factors = methods::second_factors(&state, &web).await?;
        let recovery_codes = if factors.recovery_codes {
            None
        } else {
            let user =
                crate::models::user::PersistedUser::find(state.reading(), current.user.id).await?;
            Some(
                user.generate_otp_backup_codes(
                    state.writing(),
                    None,
                    crate::vendor::devise::stretches(state.rails_env()),
                )
                .await?,
            )
        };

        let locale = web.locale();
        let credential_count: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM webauthn_credentials WHERE user_id=$1")
                .bind(current.user.id)
                .fetch_one(state.writing())
                .await?;
        let action = if credential_count == 1 {
            crate::app::workers::user_mail_delivery::Action::WebauthnEnabled
        } else {
            crate::app::workers::user_mail_delivery::Action::WebauthnCredentialAdded {
                credential_id: saved.id,
            }
        };
        crate::app::workers::user_mail_delivery::enqueue(
            &mut state.redis.clone(),
            current.user.id,
            action,
            &locale,
            None,
        )
        .await?;

        let success =
            serde_json::Value::String(t(&locale, "webauthn_credentials.create.success").to_owned());
        match recovery_codes {
            Some(codes) => {
                web.flash.set_now("success", success);
                let rendered = super::recovery_codes_controller::render_index(
                    &state,
                    &mut web,
                    &codes,
                    &std::collections::HashMap::new(),
                )
                .await?;
                Ok(finish_page(&mut web, Ok(rendered)))
            }
            None => {
                web.flash.set("success", success);
                Ok(finish_redirect(&mut web, methods::METHODS_PATH))
            }
        }
    }
    .await;
    web.respond(result)
}

/// `render_creation_error`: the form again, with the error flash.
async fn render_creation_error(
    state: &AppState,
    web: &mut Web,
    status: StatusCode,
) -> AppResult<Response> {
    web.flash.set_now(
        "error",
        serde_json::Value::String(t(&web.locale(), "webauthn_credentials.create.error").to_owned()),
    );
    let rendered = render_new(state, web).await;
    let mut response = finish_page(web, rendered);
    *response.status_mut() = status;
    Ok(response)
}

pub async fn destroy(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let mut web = match begin_page(
        &state,
        peer,
        &headers,
        crate::app::controllers::application_controller::Guards::SKIP_SELF_DESTRUCT_AND_FUNCTIONAL,
    )
    .await
    {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        if let Some(response) = redirect_invalid_webauthn(&state, &mut web).await {
            return Ok(response);
        }
        let Some(current) = web.current.clone() else {
            return Err(AppError::Internal("missing user".to_owned()));
        };
        let id = id.parse::<i64>().map_err(|_| AppError::NotFound)?;
        let credential = sqlx::query_as::<_, WebauthnCredential>(sqlx::AssertSqlSafe(format!(
            "SELECT {} FROM webauthn_credentials WHERE id=$1 AND user_id=$2",
            crate::models::webauthn_credential::COLUMNS
        )))
        .bind(id)
        .bind(current.user.id)
        .fetch_optional(state.reading())
        .await?;
        let locale = web.locale();
        let Some(credential) = credential else {
            web.flash.set(
                "error",
                serde_json::Value::String(
                    t(&locale, "webauthn_credentials.destroy.error").to_owned(),
                ),
            );
            return Ok(finish_redirect(&mut web, methods::METHODS_PATH));
        };
        let credential_id = credential.id;
        credential.destroy(state.writing()).await?;
        web.flash.set(
            "success",
            serde_json::Value::String(
                t(&locale, "webauthn_credentials.destroy.success").to_owned(),
            ),
        );
        // The last security key without OTP leaves no second factor: disable it altogether.
        let factors = methods::second_factors(&state, &web).await?;
        let action = if !factors.otp && !factors.webauthn {
            crate::models::user::PersistedUser::find(state.reading(), current.user.id)
                .await?
                .disable_two_factor(state.writing())
                .await?;
            crate::app::workers::user_mail_delivery::Action::TwoFactorDisabled
        } else if !factors.webauthn {
            crate::app::workers::user_mail_delivery::Action::WebauthnDisabled
        } else {
            crate::app::workers::user_mail_delivery::Action::WebauthnCredentialDeleted {
                credential_id,
            }
        };
        crate::app::workers::user_mail_delivery::enqueue(
            &mut state.redis.clone(),
            current.user.id,
            action,
            &locale,
            None,
        )
        .await?;
        Ok(finish_redirect(&mut web, methods::METHODS_PATH))
    }
    .await;
    web.respond(result)
}

/// `redirect_invalid_webauthn`, unless `webauthn_enabled?`.
async fn redirect_invalid_webauthn(state: &AppState, web: &mut Web) -> Option<Response> {
    let factors = match methods::second_factors(state, web).await {
        Ok(factors) => factors,
        Err(error) => return Some(finish_error(web, error)),
    };
    if factors.webauthn {
        return None;
    }
    let locale = web.locale();
    web.flash.set(
        "error",
        serde_json::Value::String(t(&locale, "webauthn_credentials.not_enabled").to_owned()),
    );
    Some(finish_redirect(web, methods::METHODS_PATH))
}

fn credential_validation_error(error: &AppError) -> bool {
    match error {
        AppError::Validation(_) => true,
        AppError::Db(error) => crate::error::is_unique_violation(error),
        _ => false,
    }
}

async fn render_index(state: &AppState, web: &mut Web) -> AppResult<page::Rendered> {
    let current = web
        .current
        .clone()
        .ok_or_else(|| AppError::Internal("missing user".to_owned()))?;
    let locale = web.locale();
    let records = WebauthnCredential::for_user(state.reading(), current.user.id).await?;
    let links: Vec<String> = records
        .iter()
        .map(|credential| {
            crate::app::helpers::admin_helpers::filter_helper::table_link_to(
                &state.web.assets,
                "delete",
                t(&locale, "webauthn_credentials.delete"),
                &format!("{PATH_ROOT}/{}", credential.id),
                &[
                    ("method", "delete"),
                    (
                        "data-confirm",
                        t(&locale, "webauthn_credentials.delete_confirmation"),
                    ),
                ],
            )
        })
        .collect();
    let credentials: Vec<Credential<'_>> = records
        .iter()
        .zip(&links)
        .map(|(credential, delete_link)| Credential {
            nickname: &credential.nickname,
            created_at: credential.created_at,
            delete_link,
        })
        .collect();
    let body = index_view::render(&Index {
        locale: &locale,
        credentials: &credentials,
        new_path: NEW_PATH,
    });
    let title = index_view::page_title(&locale);
    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: &title,
            heading: None,
            heading_actions: None,
            body: &body,
            current_path: PATH_ROOT.to_owned(),
        },
    )
    .await
}

async fn render_new(state: &AppState, web: &mut Web) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let token = web.csrf_token();
    let script = page::typescript_tag(state, ENTRYPOINT);
    let body = new_view::render(&New {
        locale: &locale,
        action_path: PATH_ROOT,
        authenticity_token: Some(&token),
        script_tag: &script,
    });
    let title = new_view::page_title(&locale);
    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: &title,
            heading: None,
            heading_actions: None,
            body: &body,
            current_path: NEW_PATH.to_owned(),
        },
    )
    .await
}
