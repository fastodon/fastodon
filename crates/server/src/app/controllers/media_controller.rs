use axum::extract::{ConnectInfo, Path, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};

use crate::app::controllers::application_controller::{begin_web, Guards, Web};
use crate::app::views::media::player::{self, Kind, Player};
use crate::app::views::page::{self, Page, Request as PageRequest, UserChrome};
use crate::error::{AppError, AppResult};
use crate::models::media_attachment::MediaAttachmentRow;
use crate::AppState;

pub const SHORTCODE_LENGTH: usize = 19;

pub const FRAME_ANCESTORS: &str = "frame-ancestors";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/media/{id}", get(show))
        .route("/media/{id}/player", get(player_action))
}

pub async fn find_identified(
    pool: &sqlx::PgPool,
    identifier: &str,
) -> AppResult<MediaAttachmentRow> {
    let row = if identifier.chars().count() == SHORTCODE_LENGTH {
        sqlx::query_as::<_, MediaAttachmentRow>(sqlx::AssertSqlSafe(format!(
            "SELECT {} FROM media_attachments WHERE shortcode = $1",
            crate::models::media_attachment::COLUMNS
        )))
        .bind(identifier)
        .fetch_optional(pool)
        .await?
    } else {
        match identifier.parse::<i64>() {
            Ok(id) => MediaAttachmentRow::find_by_id(pool, id).await?,
            Err(_) => None,
        }
    };

    let row = row.ok_or(AppError::NotFound)?;
    let attached = row.status_id.is_some() || row.scheduled_status_id.is_some();
    if !row.remote_url.is_empty() || !attached {
        return Err(AppError::NotFound);
    }
    Ok(row)
}

async fn permitted(state: &AppState, web: &Web, media: &MediaAttachmentRow) -> AppResult<bool> {
    let Some(status_id) = media.status_id else {
        return Ok(false);
    };
    let current_account_id = web.current.as_ref().map(|current| current.user.account_id);
    let facts = crate::policies::status_policy::StatusPolicyFacts::load(
        state.reading(),
        status_id,
        current_account_id,
    )
    .await?;
    Ok(facts.show())
}

async fn begin(
    state: &AppState,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: &HeaderMap,
    identifier: &str,
) -> Result<(Web, MediaAttachmentRow), crate::app::controllers::application_controller::Halted> {
    let rails_env = state.rails_env();
    let limited =
        crate::config::MastodonConfig::resolve(&state.env, rails_env).limited_federation_mode;

    let mut web = begin_web(
        state,
        peer.map(|Extension(ConnectInfo(peer))| peer),
        headers,
        Guards {
            check_self_destruct: true,
            require_functional: limited,
            update_user_sign_in: true,
            store_referrer: false,
        },
    )
    .await?;

    if limited && web.current.is_none() {
        let path = web.routes.new_user_session_path();
        return Err(web.redirect_to(&path).into());
    }

    let media = match find_identified(state.reading(), identifier).await {
        Ok(media) => media,
        Err(error) => return Err(web.halt(error).into()),
    };

    match permitted(state, &web, &media).await {
        Ok(true) => {}
        Ok(false) | Err(AppError::NotFound) => return Err(web.halt(AppError::NotFound).into()),
        Err(error) => return Err(web.halt(error).into()),
    }

    Ok((web, media))
}

pub async fn show(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let (mut web, media) = match begin(&state, peer, &headers, &id).await {
        Ok(pair) => pair,
        Err(response) => return response.into_response(),
    };
    let url = media
        .facts(&state.runtime.renderer.paperclip, false)
        .file_url_original;
    web.redirect_to(&url)
}

pub async fn player_action(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let (mut web, media) = match begin(&state, peer, &headers, &id).await {
        Ok(pair) => pair,
        Err(response) => return response.into_response(),
    };

    if !crate::models::media_attachment::larger_media_format(media.kind) {
        return web.halt(AppError::NotFound);
    }

    match render(&state, &mut web, &media).await {
        Ok(rendered) => {
            let mut response = rendered.into_response();
            response.headers_mut().remove("x-frame-options");
            web.finish(response)
        }
        Err(error) => web.halt(error),
    }
}

async fn render(
    state: &AppState,
    web: &mut Web,
    media: &MediaAttachmentRow,
) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let user = match web.current.as_ref() {
        Some(current) => Some(UserChrome::load(state.reading(), current.user.id).await?),
        None => None,
    };
    let token = web.csrf_token();
    let hosts = state.hosts();

    let renderer = &state.runtime.renderer;
    let facts = media.facts(&state.runtime.renderer.paperclip, false);
    let serialized = crate::app::serializers::ap_serializer::render_rest(
        &crate::app::serializers::rest_serializer::media_attachment(&renderer.ctx, &facts),
    );

    let account_id = media.account_id.ok_or(AppError::NotFound)?;
    let account = crate::models::account::find(state.reading(), account_id).await?;

    let thumbnail = facts
        .thumbnail_present
        .then(|| facts.thumbnail_url_original.clone());

    let kind = match facts.kind.as_deref() {
        Some("video") => Kind::Video,
        Some("gifv") => Kind::Gifv,
        Some("audio") => Kind::Audio,
        _ => Kind::Other,
    };

    let body = player::render(&Player {
        kind,
        description: facts.description.as_deref(),
        blurhash: facts.blurhash.as_deref(),
        meta: &facts.meta,
        serialized: &serialized,
        original_url: &facts.file_url_original,
        small_url: &facts.file_url_small,
        thumbnail_url: thumbnail.as_deref(),
        avatar_static_url: &account.avatar_static_url(&state.runtime.renderer.paperclip),
    });

    let header_tags = player::header_tags("", &page::public_tag(state));

    let mut chrome = page::chrome(
        state,
        &PageRequest {
            locale: &locale,
            user: user.as_ref(),
            csrf_token: Some(&token),
            skip_csrf_meta_tags: false,
            force_color_scheme: None,
            html_classes: None,
            host: &hosts.web_domain,
            web_app: false,
            admin: false,
        },
    )
    .await?;
    chrome.content_security_policy = without_frame_ancestors(&chrome.content_security_policy);

    Ok(page::Rendered {
        body: page::render(
            &chrome,
            &Page {
                page_title: None,
                body_classes: Some(player::BODY_CLASSES),
                header_tags: Some(&header_tags),
                content: &body,
            },
        ),
        content_security_policy: chrome.content_security_policy,
    })
}

pub fn without_frame_ancestors(policy: &str) -> String {
    policy
        .split("; ")
        .filter(|directive| !directive.starts_with(FRAME_ANCESTORS))
        .collect::<Vec<_>>()
        .join("; ")
}
