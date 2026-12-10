use axum::extract::{ConnectInfo, OriginalUri, Path, State};
use axum::http::header::CONTENT_TYPE;
use axum::http::{HeaderMap, HeaderValue};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};

use crate::app::controllers::activitypub::base_controller::{self, Options};
use crate::app::controllers::concerns::account_owned_concern::Param;
use crate::app::controllers::web_app_controllers;
use crate::app::serializers::{ap_hydrate, ap_serializer};
use crate::error::AppResult;
use crate::support::action_dispatch::request::RequestEnv;
use crate::AppState;

pub const EXPIRES_IN: i64 = 3 * 60;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/@{username}", get(show_by_username))
        .route("/@{username}/featured", get(show_by_username))
        .route("/@{username}/collections", get(show_by_username))
        .route("/@{username}/with_replies", get(show_by_username))
        .route("/@{username}/media", get(show_by_username))
        .route("/@{username}/tagged/{tag}", get(show_by_tag))
        .route("/users/{username}", get(show_by_username))
        .route("/ap/users/{id}", get(show_by_id))
}

async fn show_by_username(
    state: State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    uri: OriginalUri,
    Path(username): Path<String>,
    env: RequestEnv,
) -> Response {
    if username.contains('@') && uri.path().starts_with("/@") {
        return crate::app::controllers::remote_accounts_controller::index(
            state, peer, headers, uri,
        )
        .await;
    }
    let legacy_path = uri.path().starts_with("/users/");
    let username = username
        .strip_suffix(".json")
        .or_else(|| username.strip_suffix(".rss"))
        .or_else(|| username.strip_suffix(".html"))
        .unwrap_or(&username);
    show(
        state,
        peer,
        headers,
        uri,
        Param::Username(username),
        env,
        legacy_path.then_some(username),
    )
    .await
}

async fn show_by_tag(
    state: State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    uri: OriginalUri,
    Path((username, _tag)): Path<(String, String)>,
    env: RequestEnv,
) -> Response {
    show_by_username(state, peer, headers, uri, Path(username), env).await
}

async fn show_by_id(
    state: State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    uri: OriginalUri,
    Path(id): Path<String>,
    env: RequestEnv,
) -> Response {
    let id = id
        .strip_suffix(".json")
        .or_else(|| id.strip_suffix(".rss"))
        .or_else(|| id.strip_suffix(".html"))
        .unwrap_or(&id);
    show(state, peer, headers, uri, Param::IdString(id), env, None).await
}

async fn show(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    OriginalUri(uri): OriginalUri,
    param: Param<'_>,
    env: RequestEnv,
    legacy_username: Option<&str>,
) -> Response {
    let numeric_path = matches!(param, Param::IdString(_));
    let format = crate::support::action_dispatch::mime::respond_to(
        &env.mime_negotiation(),
        &[
            crate::support::action_dispatch::mime::html(),
            crate::support::action_dispatch::mime::by_extension("rss")
                .cloned()
                .expect("rss is registered"),
            crate::support::action_dispatch::mime::json(),
        ],
    );
    let limited = crate::config::MastodonConfig::resolve(&state.env, state.rails_env())
        .limited_federation_mode;
    if format.as_ref().and_then(|format| format.symbol.as_deref()) == Some("json") {
        let session = match crate::app::controllers::application_controller::begin_optional_json(
            &state,
            peer.as_ref().map(|Extension(ConnectInfo(peer))| *peer),
            &headers,
            crate::app::controllers::application_controller::Guards {
                check_self_destruct: true,
                require_functional: limited,
                update_user_sign_in: true,
                store_referrer: false,
            },
        )
        .await
        {
            Ok(session) => session,
            Err(response) => return response.into_response(),
        };
        let response = match render_json(&state, param, &env).await {
            Ok(response) => response,
            Err(error) => crate::app::controllers::concerns::error_responses::respond_with_error(
                &state, None, &error,
            ),
        };
        return crate::app::controllers::application_controller::finish(
            response,
            session.cookie.as_deref(),
        );
    }
    if format.as_ref().and_then(|format| format.symbol.as_deref()) == Some("rss") {
        let session = match crate::app::controllers::application_controller::begin_optional(
            &state,
            peer.as_ref().map(|Extension(ConnectInfo(peer))| *peer),
            &headers,
            crate::app::controllers::application_controller::Guards {
                check_self_destruct: true,
                require_functional: limited,
                update_user_sign_in: true,
                store_referrer: false,
            },
        )
        .await
        {
            Ok(session) => session,
            Err(response) => return response.into_response(),
        };
        if limited && session.current.is_none() {
            return crate::app::controllers::application_controller::redirect_to(
                &session.routes.new_user_session_path(),
                session.cookie.as_deref(),
            );
        }
        let response = match render_rss(&state, param, &env).await {
            Ok(response) => response,
            Err(error) => crate::app::controllers::concerns::error_responses::respond_with_error(
                &state, None, &error,
            ),
        };
        return crate::app::controllers::application_controller::finish(
            response,
            session.cookie.as_deref(),
        );
    }
    if let Some(username) = legacy_username {
        return web_app_controllers::permanent_redirect_with_vary(&format!("/@{username}"));
    }

    if numeric_path {
        let mut web = match crate::app::controllers::application_controller::begin_web(
            &state,
            peer.map(|Extension(ConnectInfo(peer))| peer),
            &headers,
            crate::app::controllers::application_controller::Guards {
                check_self_destruct: true,
                require_functional: limited,
                update_user_sign_in: true,
                store_referrer: false,
            },
        )
        .await
        {
            Ok(web) => web,
            Err(response) => return response.into_response(),
        };
        if limited && web.current.is_none() {
            let path = web.routes.new_user_session_path();
            return web.redirect_to(&path);
        }
        let Ok(account) =
            crate::app::controllers::concerns::account_owned_concern::set_account(&state, param)
                .await
        else {
            return web.halt(crate::error::AppError::NotFound);
        };
        if format.is_none() {
            return web.halt(crate::error::AppError::Status(406));
        }
        let Some(path) = web.routes.short_account_path(&account.username) else {
            return web.halt(crate::error::AppError::NotFound);
        };
        return web.redirect_to(&path);
    }

    if format.is_none() {
        web_app_controllers::reject_account_shell(&state, peer, &headers, &uri, param).await
    } else {
        web_app_controllers::render_account_shell(&state, peer, &headers, &uri, param).await
    }
}

async fn render_json(state: &AppState, param: Param<'_>, env: &RequestEnv) -> AppResult<Response> {
    let resolved = match base_controller::resolve(
        state,
        env,
        Some(param),
        &Options {
            require_account_signature: false,
            require_actor_signature: true,
            skip_temporary_suspension_response: true,
            ..Options::default()
        },
    )
    .await?
    {
        Ok(resolved) => resolved,
        Err(response) => return Ok(response),
    };
    let account = resolved.account().clone();
    let mut redis = state.redis.clone();
    let actor = ap_hydrate::actor(
        state.reading(),
        &mut redis,
        &state.runtime.renderer,
        &account,
        &state.runtime.renderer.tag_manager.local_domain,
    )
    .await?;
    let json = ap_serializer::render(&ap_serializer::actor(&state.runtime.renderer.ctx, &actor));
    let mut response = base_controller::render(&json);
    let public =
        !(resolved.actors_require_signature && resolved.signed_request_account().is_some());
    base_controller::expires_in(&mut response, EXPIRES_IN, public);
    crate::app::controllers::concerns::web_app_controller_concern::vary_by_signature(
        &mut response,
        resolved.actors_require_signature,
    );
    // `record_reach!`.
    crate::models::account_reach_filter::record_reach_for(
        state.writing(),
        &mut redis,
        resolved.actors_require_signature,
        account.id,
        resolved
            .signed_request_account()
            .map(crate::models::account::AccountRow::preferred_inbox_url),
    )
    .await?;
    Ok(response)
}

async fn render_rss(state: &AppState, param: Param<'_>, env: &RequestEnv) -> AppResult<Response> {
    let account = match crate::app::controllers::concerns::account_owned_concern::require_account(
        state, param, false,
    )
    .await?
    {
        Ok(account) => account,
        Err(response) => return Ok(response),
    };
    let limit = env
        .params
        .get("limit")
        .and_then(|value| match value {
            crate::vendor::linzer::ParamValue::Flat(value) => {
                Some(crate::vendor::ruby_coerce::to_i(value))
            }
            _ => None,
        })
        .filter(|value| *value > 0)
        .unwrap_or(20)
        .min(200);
    let ids = crate::app::lib::account_statuses_filter::results(
        state.reading(),
        account.id,
        None,
        crate::app::lib::account_statuses_filter::Params {
            exclude_replies: (!env.path.contains("/with_replies")).then_some("1"),
            exclude_reblogs: Some("1"),
            only_media: env.path.contains("/media").then_some("1"),
            tagged: env
                .path
                .split_once("/tagged/")
                .map(|(_, tag)| tag.trim_end_matches(".rss")),
            ..Default::default()
        },
    )
    .await?;
    let ids = ids.into_iter().take(limit as usize).collect::<Vec<_>>();
    let mut redis = state.redis.clone();
    let mut statuses = Vec::with_capacity(ids.len());
    for id in ids {
        if let Some(status) =
            crate::models::status::StatusRow::find_by_id(state.reading(), id).await?
        {
            let content = crate::app::lib::inline_renderer::rss_status_content(
                state.reading(),
                &mut redis,
                &state.runtime.renderer,
                &status,
            )
            .await?;
            let tags = crate::app::services::process_hashtags_service::status_tags(
                state.reading(),
                status.id,
            )
            .await?;
            let media = crate::models::media_attachment::MediaAttachmentRow::for_status(
                state.reading(),
                status.id,
            )
            .await?;
            let ordered_ids = crate::models::status::ordered_media_attachments(
                &media
                    .iter()
                    .map(|attachment| attachment.id)
                    .collect::<Vec<_>>(),
                status.ordered_media_attachment_ids.as_deref(),
            );
            let media = ordered_ids
                .into_iter()
                .filter_map(|id| media.iter().find(|attachment| attachment.id == id).cloned())
                .collect::<Vec<_>>();
            statuses.push((status, content, tags, media));
        }
    }
    let tag = env
        .path
        .split_once("/tagged/")
        .map(|(_, tag)| tag.trim_end_matches(".rss"));
    let url = match tag {
        Some(tag) => state
            .runtime
            .renderer
            .ctx
            .routes
            .short_account_tag_url(&account.username, tag)
            .unwrap_or_default(),
        None => state
            .runtime
            .renderer
            .ctx
            .routes
            .short_account_url(&account.username)
            .unwrap_or_default(),
    };
    let avatar = state
        .runtime
        .renderer
        .ctx
        .full_asset_url(&account.avatar_original_url(&state.runtime.renderer.paperclip));
    struct PreparedMedia {
        url: String,
        content_type: Option<String>,
        size: Option<i64>,
        kind: String,
        description: Option<String>,
        thumbnail_url: String,
    }
    struct PreparedStatus {
        url: String,
        created_at: i64,
        content: String,
        sensitive: bool,
        media: Vec<PreparedMedia>,
        tags: Vec<String>,
    }
    let mut prepared = Vec::with_capacity(statuses.len());
    for (status, content, tags, media) in statuses {
        let reference = crate::app::lib::inline_renderer::status_ref(&status, &account, None);
        let status_url = state
            .runtime
            .renderer
            .ctx
            .uris
            .url_for(&crate::app::lib::activitypub_tag_manager::Target::Status(
                reference,
            ))
            .unwrap_or_default();
        let mut prepared_media = Vec::with_capacity(media.len());
        for attachment in media {
            let raw_url = attachment
                .file_attachment()
                .url(&state.runtime.renderer.paperclip, None, Default::default())
                .map_err(|error| crate::error::AppError::Internal(error.to_string()))?;
            // `full_asset_url(thumbnail.present? ? thumbnail.url : file.url(:small))`
            let thumbnail_source = if attachment.has_thumbnail() {
                attachment.thumbnail_attachment().url(
                    &state.runtime.renderer.paperclip,
                    None,
                    Default::default(),
                )
            } else {
                attachment.file_attachment().url(
                    &state.runtime.renderer.paperclip,
                    Some("small"),
                    Default::default(),
                )
            }
            .map_err(|error| crate::error::AppError::Internal(error.to_string()))?;
            let thumbnail_url = state.runtime.renderer.ctx.full_asset_url(&thumbnail_source);
            prepared_media.push(PreparedMedia {
                url: state.runtime.renderer.ctx.full_asset_url(&raw_url),
                content_type: attachment.file_content_type.clone(),
                size: attachment.file_file_size.map(i64::from),
                kind: attachment.kind_name().unwrap_or("image").to_owned(),
                description: attachment.description.clone(),
                thumbnail_url,
            });
        }
        prepared.push(PreparedStatus {
            url: status_url,
            created_at: status.created_at.and_utc().timestamp(),
            content,
            sensitive: status.sensitive,
            media: prepared_media,
            tags: tags
                .into_iter()
                .map(|tag| tag.display_name.unwrap_or(tag.name))
                .collect(),
        });
    }
    let view_statuses = prepared
        .iter()
        .map(|status| {
            let media = status
                .media
                .iter()
                .map(|media| crate::app::views::accounts::rss::Media {
                    url: &media.url,
                    content_type: media.content_type.as_deref(),
                    size: media.size,
                    kind: &media.kind,
                    description: media.description.as_deref(),
                    thumbnail_url: &media.thumbnail_url,
                })
                .collect::<Vec<_>>();
            let tags = status.tags.iter().map(String::as_str).collect::<Vec<_>>();
            (status, media, tags)
        })
        .collect::<Vec<_>>();
    let feed_statuses = view_statuses
        .iter()
        .map(
            |(status, media, tags)| crate::app::views::accounts::rss::Status {
                url: &status.url,
                created_at: status.created_at,
                content: &status.content,
                sensitive: status.sensitive,
                media,
                tags,
            },
        )
        .collect::<Vec<_>>();
    let title = if account.display_name.trim().is_empty() {
        account.username.as_str()
    } else {
        account.display_name.as_str()
    };
    let account_label = format!(
        "{}@{}",
        account.username, state.runtime.renderer.tag_manager.local_domain
    );
    let description = crate::app::views::views_i18n::t_with(
        &crate::app::controllers::concerns::localized::current_locale(&state.env),
        "rss.descriptions.account",
        &[("acct", &account_label)],
    );
    let generator = format!(
        "Mastodon v{}",
        crate::support::version::to_s_from_env(&state.env)
    );
    let body = crate::app::views::accounts::rss::render(&crate::app::views::accounts::rss::Feed {
        title,
        description: &description,
        link: &url,
        avatar_url: &avatar,
        generator: &generator,
        statuses: &feed_statuses,
    })
    .map_err(|error| crate::error::AppError::Internal(error.to_string()))?;
    let mut response = body.into_response();
    response.headers_mut().insert(
        CONTENT_TYPE,
        HeaderValue::from_static("application/rss+xml"),
    );
    crate::vendor::action_controller::expires_in(&mut response, 60, true);
    let actors_require_signature = state.actors_require_signature().await?;
    crate::app::controllers::concerns::web_app_controller_concern::vary_by_signature(
        &mut response,
        actors_require_signature,
    );
    Ok(response)
}
