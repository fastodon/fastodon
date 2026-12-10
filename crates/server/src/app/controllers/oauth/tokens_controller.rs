use axum::extract::{Request, State};
use axum::http::{header, HeaderMap, HeaderName, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::Router;
use chrono::{NaiveDateTime, Utc};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::HashMap;

use crate::app::lib::access_token_extension;
use crate::error::AppResult;
use crate::vendor::doorkeeper::{self, application::COLUMNS};
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/oauth/token", post(create))
        .route("/oauth/token/info", get(info))
        .route("/oauth/revoke", post(revoke))
        .route("/oauth/introspect", post(introspect))
}

#[derive(sqlx::FromRow)]
struct TokenInfo {
    resource_owner_id: Option<i64>,
    scopes: Option<String>,
    expires_in: Option<i32>,
    created_at: NaiveDateTime,
    application_uid: Option<String>,
}

async fn info(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let token = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split_once(' '))
        .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("bearer"))
        .map(|(_, token)| token);
    let row = match token {
        Some(token) => {
            sqlx::query_as::<_, TokenInfo>(
                "SELECT t.resource_owner_id, t.scopes, t.expires_in, t.created_at, \
             a.uid AS application_uid FROM oauth_access_tokens t \
             LEFT JOIN oauth_applications a ON a.id = t.application_id \
             WHERE t.token = $1 AND t.revoked_at IS NULL AND \
             (t.expires_in IS NULL OR t.created_at + t.expires_in * INTERVAL '1 second' > now())",
            )
            .bind(token)
            .fetch_optional(state.reading())
            .await
        }
        None => Ok(None),
    };
    let row = match row {
        Ok(Some(row)) => row,
        Ok(None) => {
            return json_response(
                StatusCode::UNAUTHORIZED,
                json!({
                    "error": "invalid_token",
                    "error_description": "The access token is invalid"
                }),
                &[
                    ("cache-control", "no-store, no-cache"),
                    (
                        "www-authenticate",
                        "Bearer realm=\"Doorkeeper\", error=\"invalid_token\", error_description=\"The access token is invalid\"",
                    ),
                ],
            );
        }
        Err(error) => return crate::error::AppError::from(error).into_response(),
    };
    let expires_in = row.expires_in.map(|seconds| {
        let expires_at = row.created_at + chrono::Duration::seconds(i64::from(seconds));
        (expires_at - Utc::now().naive_utc()).num_seconds().max(0)
    });
    json_response(
        StatusCode::OK,
        json!({
            "resource_owner_id": row.resource_owner_id,
            "scope": row.scopes.unwrap_or_default().split_whitespace().collect::<Vec<_>>(),
            "expires_in": expires_in,
            "application": { "uid": row.application_uid },
            "created_at": row.created_at.and_utc().timestamp()
        }),
        &[],
    )
}

fn json_response(
    status: StatusCode,
    body: serde_json::Value,
    headers: &[(&str, &str)],
) -> Response {
    let mut map = HeaderMap::new();
    map.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json; charset=utf-8"),
    );
    for (name, value) in headers {
        map.insert(
            HeaderName::from_bytes(name.as_bytes()).unwrap(),
            HeaderValue::from_str(value).unwrap(),
        );
    }
    (status, map, body.to_string()).into_response()
}

fn error_response(status: StatusCode, error: &str, description: &str) -> Response {
    let challenge = format!(
        "Bearer realm=\"Doorkeeper\", error=\"{error}\", error_description=\"{description}\""
    );
    json_response(
        status,
        json!({"error": error, "error_description": description}),
        &[
            ("cache-control", "no-store"),
            ("www-authenticate", &challenge),
        ],
    )
}

fn credentials(params: &HashMap<String, String>, headers: &HeaderMap) -> Option<(String, String)> {
    if let Some(value) = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
    {
        if let Some(encoded) = value
            .split_once(' ')
            .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("basic"))
            .map(|(_, encoded)| encoded)
        {
            let decoded = crate::vendor::base64::decode64(encoded);
            if let Ok(pair) = String::from_utf8(decoded) {
                if let Some((uid, secret)) = pair.split_once(':') {
                    return Some((
                        crate::vendor::rack::unescape_strict(uid, true)?,
                        crate::vendor::rack::unescape_strict(secret, true)?,
                    ));
                }
            }
        }
    }
    Some((
        params.get("client_id")?.to_owned(),
        params.get("client_secret").cloned().unwrap_or_default(),
    ))
}

async fn application(
    state: &AppState,
    params: &HashMap<String, String>,
    headers: &HeaderMap,
) -> Result<
    crate::vendor::doorkeeper::application::Application,
    crate::app::controllers::application_controller::Halted,
> {
    let Some((uid, secret)) = credentials(params, headers) else {
        return Err(error_response(
            StatusCode::UNAUTHORIZED,
            "invalid_client",
            "Client authentication failed due to unknown client, no client authentication included, or unsupported authentication method.",
        ).into());
    };
    let result = sqlx::query_as::<_, crate::vendor::doorkeeper::application::Application>(
        sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM oauth_applications WHERE uid=$1"
        )),
    )
    .bind(uid)
    .fetch_optional(state.reading())
    .await;
    match result {
        Ok(Some(app))
            if (!app.confidential && secret.is_empty())
                || (app.confidential
                    && !secret.is_empty()
                    && app.secret.len() == secret.len()
                    && openssl::memcmp::eq(app.secret.as_bytes(), secret.as_bytes())) =>
        {
            Ok(app)
        }
        Ok(_) => Err(error_response(
            StatusCode::UNAUTHORIZED,
            "invalid_client",
            "Client authentication failed due to unknown client, no client authentication included, or unsupported authentication method.",
        ).into()),
        Err(_) => Err(error_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            "server_error",
            "The request could not be completed due to an internal server error.",
        ).into()),
    }
}

fn scopes(value: Option<&String>, application: &str) -> Option<String> {
    let requested = value.map(|value| value.split_whitespace().collect::<Vec<_>>());
    let selected = requested.unwrap_or_else(|| doorkeeper::DEFAULT_SCOPES.to_vec());
    let allowed = application.split_whitespace().collect::<Vec<_>>();
    if selected.iter().all(|scope| {
        doorkeeper::server_scopes().iter().any(|item| item == scope) && allowed.contains(scope)
    }) {
        Some(selected.join(" "))
    } else {
        None
    }
}

async fn issue(
    state: &AppState,
    application_id: i64,
    owner_id: Option<i64>,
    scope: &str,
) -> AppResult<(String, NaiveDateTime)> {
    if let Some(token) = sqlx::query_as::<_, (String, NaiveDateTime)>("SELECT token, created_at FROM oauth_access_tokens WHERE application_id=$1 AND resource_owner_id IS NOT DISTINCT FROM $2 AND scopes=$3 AND revoked_at IS NULL AND (expires_in IS NULL OR created_at + MAKE_INTERVAL(secs => expires_in) > NOW()) ORDER BY id DESC LIMIT 1")
        .bind(application_id).bind(owner_id).bind(scope).fetch_optional(state.reading()).await? {
        return Ok(token);
    }
    let created = Utc::now().naive_utc();
    let (_, token) = access_token_extension::create(
        state.writing(),
        &access_token_extension::NewAccessToken {
            application_id: Some(application_id),
            resource_owner_id: owner_id,
            refresh_token: None,
            scopes: scope,
            expires_in: None,
            created_at: access_token_extension::CreatedAt::At(created),
        },
    )
    .await?;
    Ok((token, created))
}

enum ExchangeError {
    Invalid,
    Internal,
}

async fn exchange_authorization_code(
    state: &AppState,
    application_id: i64,
    code: &str,
    redirect_uri: &str,
    verifier: Option<&str>,
) -> Result<(String, NaiveDateTime, String, Option<i64>), ExchangeError> {
    let mut transaction = state
        .writing()
        .begin()
        .await
        .map_err(|_| ExchangeError::Internal)?;
    let grant = sqlx::query_as::<
        _,
        (
            i64,
            i64,
            String,
            String,
            i32,
            NaiveDateTime,
            Option<String>,
            Option<String>,
            Option<NaiveDateTime>,
        ),
    >(
        "SELECT id,resource_owner_id,redirect_uri,scopes,expires_in,created_at,code_challenge,code_challenge_method,revoked_at FROM oauth_access_grants WHERE token=$1 AND application_id=$2 FOR UPDATE",
    )
    .bind(code)
    .bind(application_id)
    .fetch_optional(&mut *transaction)
    .await
    .map_err(|_| ExchangeError::Internal)?;
    let Some((
        id,
        owner_id,
        stored_redirect,
        scope,
        expires,
        created_at,
        challenge,
        method,
        revoked,
    )) = grant
    else {
        return Err(ExchangeError::Invalid);
    };
    if revoked.is_some()
        || created_at + chrono::Duration::seconds(expires as i64) < Utc::now().naive_utc()
        || stored_redirect != redirect_uri
    {
        return Err(ExchangeError::Invalid);
    }
    match (challenge.as_deref(), method.as_deref(), verifier) {
        (None, _, None) => {}
        (None, _, Some(_)) => {}
        (Some(challenge), Some("S256"), Some(verifier)) => {
            let computed =
                crate::vendor::base64::strict_encode64(&Sha256::digest(verifier.as_bytes()))
                    .replace('+', "-")
                    .replace('/', "_")
                    .trim_end_matches('=')
                    .to_owned();
            if !openssl::memcmp::eq(computed.as_bytes(), challenge.as_bytes()) {
                return Err(ExchangeError::Invalid);
            }
        }
        (Some(challenge), Some("plain"), Some(verifier)) => {
            if !openssl::memcmp::eq(verifier.as_bytes(), challenge.as_bytes()) {
                return Err(ExchangeError::Invalid);
            }
        }
        _ => return Err(ExchangeError::Invalid),
    }
    sqlx::query("UPDATE oauth_access_grants SET revoked_at=$2 WHERE id=$1")
        .bind(id)
        .bind(Utc::now().naive_utc())
        .execute(&mut *transaction)
        .await
        .map_err(|_| ExchangeError::Internal)?;
    let existing = sqlx::query_as::<_, (String, NaiveDateTime)>(
        "SELECT token,created_at FROM oauth_access_tokens WHERE application_id=$1 AND resource_owner_id=$2 AND scopes=$3 AND revoked_at IS NULL AND (expires_in IS NULL OR created_at + MAKE_INTERVAL(secs => expires_in) > NOW()) ORDER BY id DESC LIMIT 1",
    )
    .bind(application_id)
    .bind(owner_id)
    .bind(&scope)
    .fetch_optional(&mut *transaction)
    .await
    .map_err(|_| ExchangeError::Internal)?;
    let (token, token_created_at) = match existing {
        Some(existing) => existing,
        None => {
            let token_created_at = Utc::now().naive_utc();
            let (_, token) = access_token_extension::create(
                &mut *transaction,
                &access_token_extension::NewAccessToken {
                    application_id: Some(application_id),
                    resource_owner_id: Some(owner_id),
                    refresh_token: None,
                    scopes: &scope,
                    expires_in: None,
                    created_at: access_token_extension::CreatedAt::At(token_created_at),
                },
            )
            .await
            .map_err(|_| ExchangeError::Internal)?;
            (token, token_created_at)
        }
    };
    transaction
        .commit()
        .await
        .map_err(|_| ExchangeError::Internal)?;
    Ok((token, token_created_at, scope, Some(owner_id)))
}

/// The key `oauth/authorizations` sets when a user signed up through an app authorizes it.
pub fn track_created_by_application_id_key(user_id: i64) -> String {
    format!("track_created_by_application_id:{user_id}")
}

/// `update_user_created_by_application_id`: a token issued to the app a user just signed up
/// through records it as the user's `created_by_application`.
async fn update_user_created_by_application_id(
    state: &AppState,
    user_id: i64,
    application_id: i64,
) -> AppResult<()> {
    let mut redis = state.redis.clone();
    let tracked: Option<String> = redis::cmd("GET")
        .arg(track_created_by_application_id_key(user_id))
        .query_async(&mut redis)
        .await?;
    if tracked.map(|value| crate::vendor::ruby_coerce::to_i(&value)) != Some(application_id) {
        return Ok(());
    }
    sqlx::query(
        "UPDATE users SET created_by_application_id=$2,updated_at=now() \
         WHERE id=$1 AND created_by_application_id IS DISTINCT FROM $2",
    )
    .bind(user_id)
    .bind(application_id)
    .execute(state.writing())
    .await?;
    Ok(())
}

async fn create(State(state): State<AppState>, headers: HeaderMap, request: Request) -> Response {
    let params = match crate::vendor::action_controller::Parameters::from_request(request).await {
        Ok(params) => params.strings(),
        Err(_) => {
            return error_response(
                StatusCode::BAD_REQUEST,
                "invalid_request",
                "The request is missing a required parameter, includes an invalid parameter value, or is otherwise malformed.",
            );
        }
    };
    let Some(grant_type) = params.get("grant_type") else {
        return error_response(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "Missing required parameter: grant_type.",
        );
    };
    let app = match application(&state, &params, &headers).await {
        Ok(app) => app,
        Err(response) => return response.into_response(),
    };
    let issued = if grant_type == "client_credentials" {
        let scope = match scopes(params.get("scope"), &app.scopes) {
            Some(scope) => scope,
            None => {
                return error_response(
                    StatusCode::BAD_REQUEST,
                    "invalid_scope",
                    "The requested scope is invalid, unknown, or malformed.",
                );
            }
        };
        match issue(&state, app.id, None, &scope).await {
            Ok((token, created)) => Ok((token, created, scope, None)),
            Err(_) => Err(ExchangeError::Internal),
        }
    } else if grant_type == "authorization_code" {
        let Some(code) = params.get("code") else {
            return error_response(
                StatusCode::BAD_REQUEST,
                "invalid_request",
                "Missing required parameter: code.",
            );
        };
        let Some(redirect_uri) = params.get("redirect_uri") else {
            return error_response(
                StatusCode::BAD_REQUEST,
                "invalid_request",
                "Missing required parameter: redirect_uri.",
            );
        };
        exchange_authorization_code(
            &state,
            app.id,
            code,
            redirect_uri,
            params.get("code_verifier").map(String::as_str),
        )
        .await
    } else {
        return error_response(
            StatusCode::BAD_REQUEST,
            "unsupported_grant_type",
            "The authorization grant type is not supported by the authorization server.",
        );
    };
    let (token, created, scope, owner_id) = match issued {
        Ok(value) => value,
        Err(ExchangeError::Invalid) => {
            return error_response(
                StatusCode::BAD_REQUEST,
                "invalid_grant",
                "The provided authorization grant is invalid, expired, revoked, does not match the redirection URI used in the authorization request, or was issued to another client.",
            );
        }
        Err(ExchangeError::Internal) => {
            return error_response(
                StatusCode::INTERNAL_SERVER_ERROR,
                "server_error",
                "The request could not be completed due to an internal server error.",
            );
        }
    };
    // `after_successful_authorization`.
    if let Some(user_id) = owner_id {
        if update_user_created_by_application_id(&state, user_id, app.id)
            .await
            .is_err()
        {
            return error_response(
                StatusCode::INTERNAL_SERVER_ERROR,
                "server_error",
                "The request could not be completed due to an internal server error.",
            );
        }
    }
    json_response(
        StatusCode::OK,
        json!({"access_token": token, "token_type": "Bearer", "scope": scope, "created_at": created.and_utc().timestamp()}),
        &[("cache-control", "no-store"), ("pragma", "no-cache")],
    )
}

async fn revoke(State(state): State<AppState>, headers: HeaderMap, request: Request) -> Response {
    let params = match crate::vendor::action_controller::Parameters::from_request(request).await {
        Ok(params) => params.strings(),
        Err(_) => {
            return error_response(
                StatusCode::BAD_REQUEST,
                "invalid_request",
                "The request is missing a required parameter, includes an invalid parameter value, or is otherwise malformed.",
            );
        }
    };
    let Some(token) = params.get("token") else {
        return json_response(
            StatusCode::OK,
            json!({}),
            &[("cache-control", "max-age=0, private, must-revalidate")],
        );
    };
    let app = match application(&state, &params, &headers).await {
        Ok(app) => app,
        Err(halted) => {
            let response = halted.into_response();
            if response.status() == StatusCode::INTERNAL_SERVER_ERROR {
                return response;
            }
            return json_response(
                StatusCode::FORBIDDEN,
                json!({"error":"unauthorized_client","error_description":"You are not authorized to revoke this token"}),
                &[("cache-control", "no-cache")],
            );
        }
    };
    let row = match sqlx::query_as::<
        _,
        (
            i64,
            Option<i64>,
            Option<i32>,
            NaiveDateTime,
            Option<NaiveDateTime>,
        ),
    >(
        "SELECT id,application_id,expires_in,created_at,revoked_at FROM oauth_access_tokens WHERE token=$1",
    )
    .bind(token)
    .fetch_optional(state.reading())
    .await
    {
        Ok(row) => row,
        Err(_) => {
            return error_response(
                StatusCode::INTERNAL_SERVER_ERROR,
                "server_error",
                "The request could not be completed due to an internal server error.",
            );
        }
    };
    let Some((id, application_id, expires_in, created_at, revoked_at)) = row else {
        return json_response(
            StatusCode::OK,
            json!({}),
            &[("cache-control", "max-age=0, private, must-revalidate")],
        );
    };
    if application_id.is_some_and(|id| id != app.id) {
        return json_response(
            StatusCode::FORBIDDEN,
            json!({"error":"unauthorized_client","error_description":"You are not authorized to revoke this token"}),
            &[("cache-control", "no-cache")],
        );
    }
    let accessible = revoked_at.is_none()
        && expires_in.is_none_or(|seconds| {
            created_at + chrono::Duration::seconds(seconds as i64) > Utc::now().naive_utc()
        });
    if accessible {
        let mut redis = state.redis.clone();
        let unsubscribed =
            sqlx::query("DELETE FROM web_push_subscriptions WHERE access_token_id=$1")
                .bind(id)
                .execute(state.writing())
                .await
                .is_ok();
        if !unsubscribed
            || crate::app::lib::access_token_extension::revoke(
                state.writing(),
                &mut redis,
                id,
                Utc::now().naive_utc(),
            )
            .await
            .is_err()
        {
            return error_response(
                StatusCode::INTERNAL_SERVER_ERROR,
                "server_error",
                "The request could not be completed due to an internal server error.",
            );
        }
    }
    json_response(
        StatusCode::OK,
        json!({}),
        &[("cache-control", "max-age=0, private, must-revalidate")],
    )
}

async fn introspect(
    State(state): State<AppState>,
    headers: HeaderMap,
    request: Request,
) -> Response {
    let params = match crate::vendor::action_controller::Parameters::from_request(request).await {
        Ok(params) => params.strings(),
        Err(_) => {
            return error_response(
                StatusCode::BAD_REQUEST,
                "invalid_request",
                "The request is missing a required parameter, includes an invalid parameter value, or is otherwise malformed.",
            );
        }
    };
    let app = match application(&state, &params, &headers).await {
        Ok(app) => app,
        Err(response) => return response.into_response(),
    };
    let Some(token) = params.get("token") else {
        return json_response(
            StatusCode::OK,
            json!({"active": false}),
            &[("cache-control", "max-age=0, private, must-revalidate")],
        );
    };
    let row = match sqlx::query_as::<_, (Option<i64>, Option<i32>, NaiveDateTime, Option<String>, Option<NaiveDateTime>)>("SELECT application_id, expires_in, created_at, scopes, revoked_at FROM oauth_access_tokens WHERE token=$1").bind(token).fetch_optional(state.reading()).await {
        Ok(row) => row,
        Err(_) => {
            return error_response(
                StatusCode::INTERNAL_SERVER_ERROR,
                "server_error",
                "The request could not be completed due to an internal server error.",
            );
        }
    };
    let Some((application_id, expires, created, scopes, revoked)) = row else {
        return json_response(
            StatusCode::OK,
            json!({"active": false}),
            &[("cache-control", "max-age=0, private, must-revalidate")],
        );
    };
    let active = revoked.is_none()
        && expires.is_none_or(|ttl| {
            created + chrono::Duration::seconds(ttl as i64) > Utc::now().naive_utc()
        })
        && application_id == Some(app.id);
    if !active {
        return json_response(
            StatusCode::OK,
            json!({"active": false}),
            &[("cache-control", "max-age=0, private, must-revalidate")],
        );
    }
    json_response(
        StatusCode::OK,
        json!({"active": true, "scope": scopes.unwrap_or_default(), "client_id": app.uid, "token_type": "Bearer", "iat": created.and_utc().timestamp()}),
        &[("cache-control", "max-age=0, private, must-revalidate")],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn basic_client_credentials_use_form_decoding() {
        let mut headers = HeaderMap::new();
        headers.insert(
            header::AUTHORIZATION,
            HeaderValue::from_static("bAsIc Y2xpZW50JTJCaWQ6c2VjcmV0JTNBdmFsdWU="),
        );
        assert_eq!(
            credentials(&HashMap::new(), &headers),
            Some(("client+id".to_owned(), "secret:value".to_owned()))
        );
    }
}
