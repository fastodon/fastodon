use std::collections::HashMap;

use axum::extract::{ConnectInfo, OriginalUri, Path, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};
use serde_json::json;

use crate::app::controllers::application_controller::{begin_web, Guards, Web};
use crate::app::controllers::auth::sessions_controller::store_location_for;
use crate::app::controllers::settings::base_controller::{finish_html, finish_redirect};
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::oauth::authorized_applications::{self as view, Application, Scope};
use crate::app::views::views_i18n::t;
use crate::error::{AppError, AppResult};
use crate::models::user::PersistedUser;
use crate::vendor::doorkeeper::application::{Application as ApplicationRecord, COLUMNS};
use crate::AppState;

pub const PATH: &str = "/oauth/authorized_applications";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(PATH, get(index))
        .route("/oauth/authorized_applications.json", get(index))
        .route(
            "/oauth/authorized_applications/{id}",
            axum::routing::delete(destroy),
        )
}

async fn begin(
    state: &AppState,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: &HeaderMap,
    location: &str,
) -> Result<Web, crate::app::controllers::application_controller::Halted> {
    let mut web = begin_web(
        state,
        peer.map(|Extension(ConnectInfo(peer))| peer),
        headers,
        Guards {
            require_functional: false,
            ..Guards::default()
        },
    )
    .await?;
    store_location_for(&mut web.rails_session, Some(location));
    if web.current.is_none() {
        let path = web.routes.new_user_session_path();
        return Err(web.redirect_to(&path).into());
    }
    Ok(web)
}

async fn current_user(state: &AppState, web: &Web) -> AppResult<PersistedUser> {
    let current = web
        .current
        .as_ref()
        .ok_or_else(|| AppError::Internal("missing user".to_owned()))?;
    PersistedUser::find(state.reading(), current.user.id).await
}

async fn index(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    OriginalUri(uri): OriginalUri,
) -> Response {
    let location = uri
        .path_and_query()
        .map(|value| value.as_str())
        .unwrap_or(PATH);
    let mut web = match begin(&state, peer, &headers, location).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let user = current_user(&state, &web).await?;
        let applications = authorized(&state, user.id).await?;
        let wants_json = uri.path().ends_with(".json")
            || headers
                .get(header::ACCEPT)
                .and_then(|v| v.to_str().ok())
                .is_some_and(|v| v.contains("application/json"));
        if wants_json {
            return Ok(web.finish(json_response(&applications, user.id)));
        }
        let rendered = render(&state, &mut web, applications).await?;
        Ok(finish_html(&mut web, rendered))
    }
    .await;
    web.respond(result)
}

async fn destroy(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    OriginalUri(uri): OriginalUri,
    Path(id): Path<String>,
) -> Response {
    let location = uri
        .path_and_query()
        .map(|value| value.as_str())
        .unwrap_or(PATH);
    let mut web = match begin(&state, peer, &headers, location).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let id = id
            .strip_suffix(".json")
            .unwrap_or(&id)
            .parse::<i64>()
            .map_err(|_| AppError::NotFound)?;
        let user = current_user(&state, &web).await?;
        let unavailable: bool =
            sqlx::query_scalar("SELECT suspended_at IS NOT NULL FROM accounts WHERE id=$1")
                .bind(user.account_id)
                .fetch_one(state.reading())
                .await?;
        if unavailable {
            return Err(AppError::Status(403));
        }
        revoke(&state, id, user.id).await?;
        let wants_json = uri.path().ends_with(".json")
            || headers
                .get(header::ACCEPT)
                .and_then(|v| v.to_str().ok())
                .is_some_and(|v| v.contains("application/json"));
        if wants_json {
            return Ok(web.finish(StatusCode::NO_CONTENT.into_response()));
        }
        let locale = web.locale();
        web.flash.set(
            "notice",
            json!(t(
                &locale,
                "doorkeeper.flash.authorized_applications.destroy.notice"
            )),
        );
        Ok(finish_redirect(&mut web, PATH))
    }
    .await;
    web.respond(result)
}

async fn authorized(state: &AppState, user_id: i64) -> AppResult<Vec<ApplicationRecord>> {
    Ok(sqlx::query_as::<_, ApplicationRecord>(sqlx::AssertSqlSafe(format!(
        "SELECT {COLUMNS} FROM oauth_applications WHERE id IN (SELECT DISTINCT application_id FROM oauth_access_tokens WHERE resource_owner_id=$1 AND revoked_at IS NULL AND application_id IS NOT NULL AND (expires_in IS NULL OR created_at + MAKE_INTERVAL(secs => expires_in) > NOW())) ORDER BY id"
    ))).bind(user_id).fetch_all(state.reading()).await?)
}

async fn revoke(state: &AppState, application_id: i64, user_id: i64) -> AppResult<()> {
    crate::models::web_push_subscription::WebPushSubscription::unsubscribe_for(
        state.writing(),
        application_id,
        user_id,
    )
    .await?;
    let mut redis = state.redis.clone();
    crate::app::lib::application_extension::close_streaming_sessions(
        state.writing(),
        &mut redis,
        application_id,
        Some(user_id),
    )
    .await
    .map_err(|error| AppError::Internal(error.to_string()))?;
    let revoked: Vec<i64> = sqlx::query_scalar("UPDATE oauth_access_tokens SET revoked_at=(now() AT TIME ZONE 'UTC') WHERE application_id=$1 AND resource_owner_id=$2 AND revoked_at IS NULL RETURNING id").bind(application_id).bind(user_id).fetch_all(state.writing()).await?;
    sqlx::query("UPDATE oauth_access_grants SET revoked_at=(now() AT TIME ZONE 'UTC') WHERE application_id=$1 AND resource_owner_id=$2 AND revoked_at IS NULL").bind(application_id).bind(user_id).execute(state.writing()).await?;
    crate::app::lib::access_token_extension::publish_kills(&mut redis, &revoked)
        .await
        .map_err(|error| AppError::Internal(error.to_string()))?;
    Ok(())
}

fn json_response(applications: &[ApplicationRecord], user_id: i64) -> Response {
    let value = applications
        .iter()
        .map(|application| {
            if application.owner_type.as_deref() == Some("User")
                && application.owner_id == Some(user_id)
            {
                json!({
                    "id": application.id,
                    "confidential": application.confidential,
                    "created_at": application.created_at,
                    "name": application.name,
                    "owner_id": application.owner_id,
                    "owner_type": application.owner_type,
                    "redirect_uri": application.redirect_uri,
                    "scopes": application.scopes,
                    "secret": application.secret,
                    "superapp": application.superapp,
                    "uid": application.uid,
                    "updated_at": application.updated_at,
                    "website": application.website,
                })
            } else {
                let mut value = json!({
                    "id": application.id,
                    "name": application.name,
                    "created_at": application.created_at,
                });
                if !application.confidential {
                    value
                        .as_object_mut()
                        .unwrap()
                        .insert("uid".to_owned(), json!(application.uid));
                }
                value
            }
        })
        .collect::<Vec<_>>();
    (
        StatusCode::OK,
        [(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/json"),
        )],
        json!(value).to_string(),
    )
        .into_response()
}

async fn render(
    state: &AppState,
    web: &mut Web,
    applications: Vec<ApplicationRecord>,
) -> AppResult<crate::app::views::page::Rendered> {
    let locale = web.locale();
    let user = current_user(state, web).await?;
    let used = user
        .applications_last_used(state.reading())
        .await?
        .into_iter()
        .filter_map(|(id, date)| id.map(|id| (id, date.date())))
        .collect::<HashMap<_, _>>();
    let account = crate::models::account::find(state.reading(), user.account_id).await?;
    let mut scope_values = Vec::new();
    let mut revoke_links = Vec::new();
    for application in &applications {
        let mut application_scopes = Vec::new();
        let raw = application.scopes.split_whitespace().collect::<Vec<_>>();
        let grouped = crate::app::helpers::application_helper::grouped_scopes(&raw)
            .map_err(|error| AppError::Internal(error.0))?;
        for parsed in grouped {
            application_scopes.push((
                t(
                    &locale,
                    &format!("doorkeeper.grouped_scopes.title.{}", parsed.key()),
                )
                .to_owned(),
                t(
                    &locale,
                    &format!("doorkeeper.grouped_scopes.access.{}", parsed.access()),
                )
                .to_owned(),
            ));
        }
        let revoke_link = (!application.superapp
            && account.suspended_at.is_none()
            && account.moved_to_account_id.is_none())
        .then(|| {
            crate::app::helpers::admin_helpers::filter_helper::table_link_to(
                &state.web.assets,
                "close",
                t(&locale, "doorkeeper.authorized_applications.buttons.revoke"),
                &format!("{PATH}/{}", application.id),
                &[
                    ("method", "delete"),
                    (
                        "data-confirm",
                        t(
                            &locale,
                            "doorkeeper.authorized_applications.confirmations.revoke",
                        ),
                    ),
                ],
            )
        });
        scope_values.push(application_scopes);
        revoke_links.push(revoke_link);
    }
    let scopes = scope_values
        .iter()
        .map(|values| {
            values
                .iter()
                .map(|(title, access)| Scope { title, access })
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    let view_entries = applications
        .iter()
        .zip(scopes.iter())
        .zip(revoke_links.iter())
        .map(|((application, scopes), revoke_link)| Application {
            id: application.id,
            name: &application.name,
            website: application.website.as_deref(),
            superapp: application.superapp,
            last_used_at: used.get(&application.id).copied(),
            authorized_at: application.created_at.map(|date| date.date()),
            revoke_link: revoke_link.as_deref(),
            scopes,
        })
        .collect::<Vec<_>>();
    let body = view::render(&view::Index {
        locale: &locale,
        applications: &view_entries,
        assets: &state.web.assets,
    });
    let title = view::page_title(&locale);
    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: &title,
            heading: None,
            heading_actions: None,
            body: &body,
            current_path: PATH.to_owned(),
        },
    )
    .await
}
