use axum::extract::{ConnectInfo, Path, State};
use axum::http::{HeaderMap, HeaderValue};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};

use crate::app::controllers::application_controller::{begin_optional, halt, redirect_to, Guards};
use crate::error::{AppError, AppResult};
use crate::models::concerns::attachmentable::Storage;
use crate::models::media_attachment::MediaAttachmentRow;
use crate::support::paperclip::attachment::{Attachment, Storage as StorageKind, UrlOverrides};
use crate::AppState;

pub const LOCK_AUTORELEASE_SECONDS: u64 = 15 * 60;

pub const DISCARDED_LINK_TIMEOUT: i64 = 600;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/media_proxy/{id}", get(show))
        .route("/media_proxy/{id}/{*any}", get(show))
}

pub async fn show(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(params): Path<Vec<(String, String)>>,
    uri: axum::http::Uri,
) -> Response {
    let guards = Guards {
        check_self_destruct: true,
        require_functional: false,
        update_user_sign_in: true,
        store_referrer: false,
    };
    let session = match begin_optional(
        &state,
        peer.map(|Extension(ConnectInfo(peer))| peer),
        &headers,
        guards,
    )
    .await
    {
        Ok(session) => session,
        Err(response) => return response.into_response(),
    };

    if state.runtime.config.limited_federation_mode && session.current.is_none() {
        return redirect_to(&session.routes.new_user_session_path(), None);
    }

    let cookie = session.cookie.as_deref();
    let Some(id) = params
        .iter()
        .find(|(name, _)| name == "id")
        .and_then(|(_, value)| value.parse::<i64>().ok())
    else {
        return halt(&state, AppError::NotFound, cookie);
    };

    match render(&state, id, session.current.as_ref(), uri.path(), &headers).await {
        Ok(response) => crate::app::controllers::application_controller::finish(response, cookie),
        Err(error) => halt(&state, error, cookie),
    }
}

async fn render(
    state: &AppState,
    id: i64,
    current: Option<&crate::app::controllers::application_controller::CurrentUser>,
    path: &str,
    headers: &HeaderMap,
) -> AppResult<Response> {
    let mut attachment = attached(state, id).await?;

    let can_manage_reports = current.is_some_and(|current| {
        current.actor().role.can(
            &[crate::models::user_role::Privilege::ManageReports],
            current.everyone_permissions,
        )
    });
    let permitted = crate::policies::status_policy::media_attachment_download_db(
        state.reading(),
        attachment.id,
        current.map(|current| current.user.account_id),
        can_manage_reports,
    )
    .await?;
    if !permitted {
        return Err(AppError::NotFound);
    }

    if attachment.needs_redownload() && !reject_media(state, &attachment).await? {
        let mut redis = state.redis.clone();
        let outcome = crate::models::concerns::lockable::with_redis_lock(
            &mut redis,
            &format!("media_download:{id}"),
            std::time::Duration::from_secs(LOCK_AUTORELEASE_SECONDS),
            false,
            crate::vendor::secure_random::hex(16),
            || async { redownload(state, id).await },
        )
        .await
        .map_err(|error| AppError::Internal(error.to_string()))?;
        if let Some(result) = outcome {
            result?;
        }
        attachment = attached(state, id).await?;
    }

    let on_hold = attachment.is_on_hold(state.reading()).await?;
    let preview = path.ends_with("/small");
    let file = attachment_file(&attachment, preview);
    let style = attachment_style(&attachment, preview);
    let options = &state.runtime.renderer.paperclip;

    if options.storage == StorageKind::Filesystem && on_hold {
        let Some(disk_path) = file
            .path(options, None)
            .map_err(|error| AppError::Internal(format!("{error:?}")))?
        else {
            return Err(AppError::NotFound);
        };
        let mut response = match sendfile(&state.env, headers, &disk_path) {
            Some((name, value)) => {
                let mut response = ().into_response();
                response.headers_mut().insert(name, value);
                response.headers_mut().insert(
                    axum::http::header::CONTENT_LENGTH,
                    HeaderValue::from_static("0"),
                );
                response
            }
            None => tokio::fs::read(&disk_path)
                .await
                .map_err(|_| AppError::NotFound)?
                .into_response(),
        };
        let content_type = file
            .content_type
            .clone()
            .unwrap_or_else(|| "application/octet-stream".to_owned());
        if let Ok(value) = HeaderValue::from_str(&format!("{content_type}; charset=utf-8")) {
            response
                .headers_mut()
                .insert(axum::http::header::CONTENT_TYPE, value);
        }
        let basename = disk_path.rsplit('/').next().unwrap_or(&disk_path);
        if let Ok(value) = HeaderValue::from_str(
            &crate::app::controllers::concerns::settings::export_controller_concern::content_disposition(
                "inline", basename,
            ),
        ) {
            response
                .headers_mut()
                .insert(axum::http::header::CONTENT_DISPOSITION, value);
        }
        response.headers_mut().insert(
            "content-transfer-encoding",
            HeaderValue::from_static("binary"),
        );
        return Ok(response);
    }

    let renderer = &state.runtime.renderer;
    let url = if on_hold {
        let backend = state
            .runtime
            .storage_backend()
            .map_err(|error| AppError::Internal(format!("{error:?}")))?;
        crate::app::helpers::routing_helper::expiring_asset_url(
            &file,
            None,
            DISCARDED_LINK_TIMEOUT,
            &crate::app::helpers::routing_helper::MediaConfig {
                options,
                backend: &backend,
                swift_temp_url_key: match &state.runtime.paperclip_client {
                    crate::config::paperclip::Client::Swift(swift) => swift.temp_url_key.as_deref(),
                    _ => None,
                },
                assets: &renderer.ctx.assets,
                routes: &renderer.ctx.routes,
            },
        )
        .map_err(|error| AppError::Internal(format!("{error:?}")))?
    } else {
        crate::app::helpers::routing_helper::full_asset_url(
            &file
                .url(options, Some(style), UrlOverrides::NONE)
                .map_err(|error| AppError::Internal(format!("{error:?}")))?,
            &renderer.ctx.assets,
            &renderer.ctx.routes,
        )
        .map_err(|error| AppError::Internal(format!("{error:?}")))?
    };

    Ok(redirect_to(&url, None))
}

fn sendfile(
    env: &crate::config::Env,
    headers: &HeaderMap,
    disk_path: &str,
) -> Option<(axum::http::HeaderName, HeaderValue)> {
    let variation = crate::config::env::presence(env, "SENDFILE_HEADER")?;
    let name =
        axum::http::HeaderName::from_bytes(variation.to_ascii_lowercase().as_bytes()).ok()?;
    let absolute = std::path::absolute(disk_path).ok()?;
    let path = absolute.to_string_lossy();
    let value = if variation.eq_ignore_ascii_case("x-accel-redirect") {
        let mappings = headers.get("x-accel-mapping")?.to_str().ok()?;
        let mapped = mappings.split(',').find_map(|mapping| {
            let (internal, external) = mapping.trim().split_once('=')?;
            let internal = internal.trim();
            let external = external.trim();
            path.get(..internal.len())
                .filter(|prefix| prefix.eq_ignore_ascii_case(internal))
                .and_then(|_| path.get(internal.len()..))
                .map(|suffix| format!("{external}{suffix}"))
        })?;
        escape_sendfile_path(&mapped)
    } else if variation.eq_ignore_ascii_case("x-sendfile")
        || variation.eq_ignore_ascii_case("x-lighttpd-send-file")
    {
        path.into_owned()
    } else {
        return None;
    };
    HeaderValue::from_str(&value)
        .ok()
        .map(|value| (name, value))
}

fn escape_sendfile_path(path: &str) -> String {
    let mut output = String::with_capacity(path.len());
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric()
            || matches!(
                byte,
                b'-' | b'.'
                    | b'_'
                    | b'~'
                    | b'!'
                    | b'$'
                    | b'&'
                    | b'\''
                    | b'('
                    | b')'
                    | b'*'
                    | b'+'
                    | b','
                    | b'/'
                    | b':'
                    | b';'
                    | b'='
                    | b'@'
                    | b'['
                    | b']'
            )
        {
            output.push(byte as char);
        } else {
            crate::vendor::hex::push_percent_upper(&mut output, byte);
        }
    }
    output
}

async fn attached(state: &AppState, id: i64) -> AppResult<MediaAttachmentRow> {
    let attachment = MediaAttachmentRow::find_by_id(state.reading(), id)
        .await?
        .ok_or(AppError::NotFound)?;
    if attachment.status_id.is_none() && attachment.scheduled_status_id.is_none() {
        return Err(AppError::NotFound);
    }
    Ok(attachment)
}

async fn reject_media(state: &AppState, attachment: &MediaAttachmentRow) -> AppResult<bool> {
    let Some(account_id) = attachment.account_id else {
        return Ok(false);
    };
    let domain: Option<String> = sqlx::query_scalar("SELECT domain FROM accounts WHERE id = $1")
        .bind(account_id)
        .fetch_optional(state.reading())
        .await?
        .flatten();
    let Some(domain) = domain else {
        return Ok(false);
    };
    Ok(
        crate::models::domain_block::rule_for_db(state.reading(), Some(&domain))
            .await?
            .is_some_and(|rule| rule.reject_media),
    )
}

fn attachment_style(attachment: &MediaAttachmentRow, preview: bool) -> &'static str {
    if attachment.thumbnail_file_name.is_none() && preview {
        "small"
    } else {
        "original"
    }
}

fn attachment_file(attachment: &MediaAttachmentRow, preview: bool) -> Attachment {
    if attachment.thumbnail_file_name.is_some() && preview {
        attachment.thumbnail_attachment()
    } else {
        attachment.file_attachment()
    }
}

async fn redownload(state: &AppState, id: i64) -> AppResult<()> {
    let Some(mut attachment) = MediaAttachmentRow::find_by_id(state.writing(), id).await? else {
        return Ok(());
    };
    if !attachment.needs_redownload() {
        return Ok(());
    }

    let now = chrono::Utc::now();
    let date = crate::app::services::activitypub_context::http_date(now);
    let backend = state.runtime.storage_backend()?;
    let storage = Storage {
        options: &state.runtime.renderer.paperclip,
        store: &backend,
    };
    let fetch = || crate::models::concerns::remotable::Fetch {
        date: &date,
        environment: &state.request,
        signer: None,
    };

    if let Err(error) = attachment
        .download_file(state.writing(), &storage, fetch(), &state.runtime.binaries)
        .await?
    {
        use crate::models::concerns::remotable::Error;
        return Err(match error {
            Error::Request(message) => AppError::Internal(message),
            Error::UnexpectedStatus(_) | Error::Validation(_) => AppError::NotFound,
        });
    }
    attachment
        .download_thumbnail(state.writing(), &storage, fetch(), &state.runtime.binaries)
        .await?;

    sqlx::query(
        "UPDATE media_attachments SET created_at = $2, \
         updated_at = (now() AT TIME ZONE 'UTC') WHERE id = $1",
    )
    .bind(id)
    .bind(now.naive_utc())
    .execute(state.writing())
    .await?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sendfile_variations_match_rack() {
        let mut env = crate::config::Env::new();
        env.insert("SENDFILE_HEADER".to_owned(), "X-Sendfile".to_owned());
        let (name, value) = sendfile(&env, &HeaderMap::new(), "/srv/media/a b").unwrap();
        assert_eq!(name, "x-sendfile");
        assert_eq!(value, "/srv/media/a b");

        env.insert("SENDFILE_HEADER".to_owned(), "X-Accel-Redirect".to_owned());
        let mut headers = HeaderMap::new();
        headers.insert(
            "x-accel-mapping",
            HeaderValue::from_static("/other/=/ignored/, /srv/media/=/private/"),
        );
        let (name, value) = sendfile(&env, &headers, "/srv/media/a b?x").unwrap();
        assert_eq!(name, "x-accel-redirect");
        assert_eq!(value, "/private/a%20b%3Fx");
    }
}
