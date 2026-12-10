use crate::vendor::ruby_string::is_blank;
use axum::extract::{ConnectInfo, OriginalUri, Path, RawQuery, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};

use crate::app::controllers::activitypub::base_controller::{self, Options};
use crate::app::controllers::application_controller::{self, Guards};
use crate::app::controllers::concerns::account_owned_concern::Param;
use crate::app::presenters::activitypub_presenter::collection_presenter::Collection;
use crate::app::serializers::ap_serializer::{self as ap, Node};
use crate::error::{AppError, AppResult};
use crate::support::action_dispatch::request::RequestEnv;
use crate::AppState;

pub const FOLLOW_PER_PAGE: i64 = 12;

pub const PAGE_EXPIRES_IN: i64 = 0;

pub const COLLECTION_EXPIRES_IN: i64 = 3 * 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Followers,
    Following,
}

#[derive(Clone, Copy)]
struct FollowList<'a> {
    account: Param<'a>,
    direction: Direction,
}

impl Direction {
    fn path_segment(self) -> &'static str {
        match self {
            Self::Followers => "followers",
            Self::Following => "following",
        }
    }
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/users/{account_username}/followers",
            get(followers_by_username),
        )
        .route(
            "/users/{account_username}/following",
            get(following_by_username),
        )
        .route("/@{account_username}/followers", get(followers_by_username))
        .route("/@{account_username}/following", get(following_by_username))
        .route("/ap/users/{account_id}/followers", get(followers_by_id))
        .route("/ap/users/{account_id}/following", get(following_by_id))
}

async fn followers_by_username(
    state: State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    uri: OriginalUri,
    Path(username): Path<String>,
    query: RawQuery,
    env: RequestEnv,
) -> Response {
    if username.contains('@') {
        return crate::app::controllers::remote_accounts_controller::index(
            state, peer, headers, uri,
        )
        .await;
    }
    let username = username
        .strip_suffix(".json")
        .or_else(|| username.strip_suffix(".html"))
        .unwrap_or(&username);
    index(
        state,
        peer,
        headers,
        uri,
        FollowList {
            account: Param::Username(username),
            direction: Direction::Followers,
        },
        query,
        env,
    )
    .await
}

async fn following_by_username(
    state: State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    uri: OriginalUri,
    Path(username): Path<String>,
    query: RawQuery,
    env: RequestEnv,
) -> Response {
    if username.contains('@') {
        return crate::app::controllers::remote_accounts_controller::index(
            state, peer, headers, uri,
        )
        .await;
    }
    let username = username
        .strip_suffix(".json")
        .or_else(|| username.strip_suffix(".html"))
        .unwrap_or(&username);
    index(
        state,
        peer,
        headers,
        uri,
        FollowList {
            account: Param::Username(username),
            direction: Direction::Following,
        },
        query,
        env,
    )
    .await
}

async fn followers_by_id(
    state: State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    uri: OriginalUri,
    Path(account_id): Path<String>,
    query: RawQuery,
    env: RequestEnv,
) -> Response {
    let account_id = account_id.strip_suffix(".json").unwrap_or(&account_id);
    index(
        state,
        peer,
        headers,
        uri,
        FollowList {
            account: Param::IdString(account_id),
            direction: Direction::Followers,
        },
        query,
        env,
    )
    .await
}

async fn following_by_id(
    state: State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    uri: OriginalUri,
    Path(account_id): Path<String>,
    query: RawQuery,
    env: RequestEnv,
) -> Response {
    let account_id = account_id.strip_suffix(".json").unwrap_or(&account_id);
    index(
        state,
        peer,
        headers,
        uri,
        FollowList {
            account: Param::IdString(account_id),
            direction: Direction::Following,
        },
        query,
        env,
    )
    .await
}

async fn index(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    OriginalUri(uri): OriginalUri,
    list: FollowList<'_>,
    RawQuery(raw): RawQuery,
    env: RequestEnv,
) -> Response {
    let FollowList {
        account: param,
        direction,
    } = list;
    let legacy_path = match param {
        Param::Username(username) if uri.path().starts_with("/users/") => {
            Some(format!("/@{username}/{}", direction.path_segment()))
        }
        _ => None,
    };
    let format = crate::support::action_dispatch::mime::respond_to(
        &env.mime_negotiation(),
        &[
            crate::support::action_dispatch::mime::html(),
            crate::support::action_dispatch::mime::json(),
        ],
    );
    if format.as_ref().and_then(|format| format.symbol.as_deref()) == Some("json") {
        let session = match application_controller::begin_optional_json(
            &state,
            peer.as_ref().map(|Extension(ConnectInfo(peer))| *peer),
            &headers,
            Guards {
                check_self_destruct: true,
                require_functional: false,
                update_user_sign_in: true,
                store_referrer: false,
            },
        )
        .await
        {
            Ok(session) => session,
            Err(response) => return response.into_response(),
        };
        let viewer_account_id = session
            .current
            .as_ref()
            .map(|current| current.user.account_id);
        return match render_json(
            &state,
            param,
            raw.as_deref(),
            &env,
            direction,
            viewer_account_id,
        )
        .await
        {
            Ok(response) => application_controller::finish(response, session.cookie.as_deref()),
            Err(error) => application_controller::finish(
                crate::app::controllers::concerns::error_responses::respond_with_error(
                    &state, None, &error,
                ),
                session.cookie.as_deref(),
            ),
        };
    }

    if let Some(path) = legacy_path {
        return crate::app::controllers::web_app_controllers::permanent_redirect_with_vary(&path);
    }

    if format.is_none() {
        return crate::app::controllers::web_app_controllers::reject_account_shell(
            &state, peer, &headers, &uri, param,
        )
        .await;
    }

    crate::app::controllers::web_app_controllers::render_account_collection_shell(
        &state,
        peer,
        &headers,
        &uri,
        param,
        direction == Direction::Following,
    )
    .await
}

async fn render_json(
    state: &AppState,
    param: Param<'_>,
    raw_query: Option<&str>,
    env: &RequestEnv,
    direction: Direction,
    viewer_account_id: Option<i64>,
) -> AppResult<Response> {
    let resolved = match base_controller::resolve(
        state,
        env,
        Some(param),
        &Options {
            require_account_signature: true,
            ..Options::default()
        },
    )
    .await?
    {
        Ok(resolved) => resolved,
        Err(response) => return Ok(response),
    };
    let query = crate::vendor::action_controller::Parameters::query_strings(raw_query)?;

    let account = resolved.account().clone();
    let viewer_account_id =
        viewer_account_id.or_else(|| resolved.signed_request_account().map(|viewer| viewer.id));
    let reference = crate::app::lib::inline_renderer::account_ref(&account);
    let uris = &state.runtime.renderer.ctx.uris;

    let base = match direction {
        Direction::Followers => uris
            .followers_uri_for(&reference)
            .ok()
            .flatten()
            .ok_or(AppError::NotFound)?,
        Direction::Following => uris
            .following_uri_for(&reference)
            .map_err(|_| AppError::NotFound)?,
    };

    let page_param = query.get("page").filter(|value| !is_blank(value));
    let page_requested = page_param.is_some();

    let hide_collections = account.hide_collections.unwrap_or(false);
    if page_requested && hide_collections {
        return Err(AppError::NotPermitted);
    }

    let stats = crate::models::account::account_stat(state.reading(), account.id).await?;
    let total = match direction {
        Direction::Followers => stats.followers_count,
        Direction::Following => stats.following_count,
    };

    let page_url =
        |page: i64| crate::config::routes::with_query(&base, &[("page", Some(page.to_string()))]);

    let json = if page_requested {
        let current_page = crate::vendor::kaminari::page_number(page_param);
        let offset = crate::vendor::kaminari::offset(current_page, FOLLOW_PER_PAGE);

        let excluded = match viewer_account_id {
            Some(viewer) if viewer != account.id => {
                let viewer = crate::models::account::find(state.reading(), viewer).await?;
                let mut redis = state.redis.clone();
                viewer
                    .excluded_from_timeline_account_ids(state.reading(), &mut redis)
                    .await?
            }
            _ => Vec::new(),
        };
        let limit = FOLLOW_PER_PAGE + 1;
        let mut ids: Vec<i64> = match direction {
            Direction::Followers => {
                sqlx::query_scalar(
                    "SELECT account_id FROM follows WHERE target_account_id = $1 \
                     AND account_id <> ALL($2::bigint[]) \
                     ORDER BY id DESC LIMIT $3 OFFSET $4",
                )
                .bind(account.id)
                .bind(&excluded)
                .bind(limit)
                .bind(offset)
                .fetch_all(state.reading())
                .await?
            }
            Direction::Following => {
                sqlx::query_scalar(
                    "SELECT target_account_id FROM follows WHERE account_id = $1 \
                     AND target_account_id <> ALL($2::bigint[]) \
                     ORDER BY id DESC LIMIT $3 OFFSET $4",
                )
                .bind(account.id)
                .bind(&excluded)
                .bind(limit)
                .bind(offset)
                .fetch_all(state.reading())
                .await?
            }
        };

        let has_next = ids.len() as i64 > FOLLOW_PER_PAGE;
        ids.truncate(FOLLOW_PER_PAGE as usize);
        let mut items = Vec::with_capacity(ids.len());
        for row in crate::models::account::find_by_ids(state.reading(), &ids).await? {
            if let Some(uri) =
                uris.uri_for(&crate::app::lib::activitypub_tag_manager::Target::Account(
                    crate::app::lib::inline_renderer::account_ref(&row),
                ))
            {
                items.push(Node::Text(uri));
            }
        }

        ap::render(&ap::collection(&Collection {
            id: Some(page_url(current_page)),
            ordered: true,
            size: Some(total),
            items: Some(items),
            part_of: Some(base.clone()),
            next: has_next.then(|| page_url(current_page + 1)),
            prev: (current_page > 1).then(|| page_url(current_page - 1)),
            ..Default::default()
        }))
    } else if hide_collections {
        ap::render(&ap::collection(&Collection {
            id: Some(base.clone()),
            ordered: true,
            size: Some(total),
            ..Default::default()
        }))
    } else {
        ap::render(&ap::collection(&Collection {
            id: Some(base.clone()),
            ordered: true,
            size: Some(total),
            first: Some(Node::Text(page_url(1))),
            ..Default::default()
        }))
    };

    let mut response = base_controller::render(&json);
    let expires = if page_requested {
        PAGE_EXPIRES_IN
    } else {
        COLLECTION_EXPIRES_IN
    };
    base_controller::expires_in(&mut response, expires, resolved.public_fetch_mode());
    crate::app::controllers::concerns::web_app_controller_concern::vary_by_signature(
        &mut response,
        resolved.authorized_fetch_mode,
    );
    Ok(response)
}
