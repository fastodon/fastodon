use axum::extract::{ConnectInfo, RawQuery, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};

use crate::app::controllers::application_controller::{begin_web, Guards, Web};
use crate::app::services::activitypub_process_activity_service::DatabaseActorVerifier;
use crate::app::services::{activitypub_context, resolve_account_service, resolve_url_service};
use crate::error::{AppError, AppResult};
use crate::models::concerns::attachmentable::Storage;
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new().route("/authorize_interaction", get(show))
}

pub fn uri_param(params: &std::collections::HashMap<String, String>) -> String {
    match params.get("uri") {
        Some(uri) => uri.clone(),
        None => params
            .get("acct")
            .map(String::as_str)
            .unwrap_or_default()
            .strip_prefix("acct:")
            .map(str::to_owned)
            .unwrap_or_else(|| params.get("acct").cloned().unwrap_or_default()),
    }
}

pub fn uri_param_is_url(uri: &str) -> bool {
    let Ok(parsed) = crate::vendor::addressable_uri::Uri::parse_str(uri) else {
        return false;
    };
    let Ok(normalized) = parsed.normalize() else {
        return false;
    };
    !normalized.path().is_empty() && matches!(normalized.scheme(), Some("http") | Some("https"))
}

pub async fn show(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    RawQuery(raw): RawQuery,
) -> Response {
    let mut web = match begin_web(
        &state,
        peer.map(|Extension(ConnectInfo(peer))| peer),
        &headers,
        Guards::default(),
    )
    .await
    {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        if web.current.is_none() {
            let path = web.routes.new_user_session_path();
            return Ok(web.redirect_to(&path));
        }

        let params = crate::vendor::action_controller::Parameters::query_strings(raw.as_deref())?;
        let uri = uri_param(&params);
        Ok(match locate(&state, &mut web, &uri).await {
            Ok(Some(path)) => web.redirect_to(&path),
            Ok(None) | Err(AppError::NotFound) => web.halt(AppError::NotFound),
            Err(error) => web.halt(error),
        })
    }
    .await;
    web.respond(result)
}

async fn locate(state: &AppState, web: &mut Web, uri: &str) -> AppResult<Option<String>> {
    let runtime = state.runtime.clone();
    let now = chrono::Utc::now();
    let date = activitypub_context::http_date(now);
    let loader = runtime.loader(&date);
    let mut redis = state.redis.clone();
    let mut context = runtime.context(state.writing(), &mut redis, &loader, &date, now);
    let store = runtime.storage_backend()?;
    let storage = Storage {
        options: &runtime.renderer.paperclip,
        store: &store,
    };

    if uri_param_is_url(uri) {
        let verifier = DatabaseActorVerifier {
            pool: state.writing(),
            uris: &runtime.renderer.ctx.uris,
            tag_manager: &runtime.renderer.tag_manager,
            ostatus: &runtime.renderer.ctx.ostatus,
            loader: &loader,
            now,
        };
        let resolved =
            resolve_url_service::call(&verifier, &mut context, &storage, uri, None, None).await?;
        return match resolved {
            Some(resolve_url_service::Resolved::Account(id)) => {
                let account = crate::models::account::find(state.reading(), id).await?;
                Ok(Some(
                    web.routes.web_url(&format!("@{}", account.pretty_acct())),
                ))
            }
            Some(resolve_url_service::Resolved::Status(id)) => {
                let permitted = permitted_status(state, web, id).await?;
                if !permitted {
                    return Ok(None);
                }
                let status = crate::models::status::StatusRow::find(state.reading(), id).await?;
                let account =
                    crate::models::account::find(state.reading(), status.account_id).await?;
                Ok(Some(web.routes.web_url(&format!(
                    "@{}/{}",
                    account.pretty_acct(),
                    status.id
                ))))
            }
            Some(resolve_url_service::Resolved::Collection(id)) => {
                Ok(Some(web.routes.web_url(&format!("collections/{id}"))))
            }
            None => Ok(None),
        };
    }

    let outcome = resolve_account_service::call(
        &mut context,
        &storage,
        uri,
        &resolve_account_service::Options::default(),
    )
    .await?;

    Ok(match outcome {
        Ok(Some(account)) => Some(web.routes.web_url(&format!("@{}", account.pretty_acct()))),
        _ => None,
    })
}

async fn permitted_status(state: &AppState, web: &Web, status_id: i64) -> AppResult<bool> {
    let current_account_id = web.current.as_ref().map(|current| current.user.account_id);
    let facts = crate::policies::status_policy::StatusPolicyFacts::load(
        state.reading(),
        status_id,
        current_account_id,
    )
    .await?;
    Ok(facts.show())
}
