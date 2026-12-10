use crate::vendor::ruby_string::is_blank;
use axum::extract::{ConnectInfo, OriginalUri, Path, State};
use axum::http::{HeaderMap, HeaderValue};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};

use crate::app::controllers::activitypub::base_controller::{self, Options};
use crate::app::controllers::web_app_controllers;
use crate::app::serializers::ap_serializer;
use crate::error::{AppError, AppResult};
use crate::support::action_dispatch::request::RequestEnv;
use crate::vendor::action_view::{self, AttrValue};
use crate::AppState;

pub const EXPIRES_IN: i64 = 3 * 60;

pub fn routes() -> Router<AppState> {
    Router::new().route("/tags/{name}", get(show))
}

async fn show(
    state: State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    uri: OriginalUri,
    Path(name): Path<String>,
    env: RequestEnv,
) -> Response {
    let name = name
        .strip_suffix(".json")
        .or_else(|| name.strip_suffix(".rss"))
        .or_else(|| name.strip_suffix(".html"))
        .unwrap_or(&name);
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
    let json = format.as_ref().and_then(|format| format.symbol.as_deref()) == Some("json");
    let mut web =
        match web_app_controllers::begin_public_web_app(&state, peer, &headers, &uri, json).await {
            Ok(web) => web,
            Err(response) => return response.into_response(),
        };
    if json {
        let current = web.current.as_ref().map(|current| current.user.account_id);
        let response = match render_json(&state, name, &env, current).await {
            Ok(response) => web.finish(response),
            Err(error) => web.halt(error),
        };
        return web_app_controllers::apply_web_app_headers(&state, &mut web, response).await;
    }
    if format.as_ref().and_then(|format| format.symbol.as_deref()) == Some("rss") {
        let locale = crate::app::controllers::concerns::localized::set_locale(
            &state.env,
            None,
            web.current
                .as_ref()
                .and_then(|current| current.locale.as_deref()),
            headers
                .get(axum::http::header::ACCEPT_LANGUAGE)
                .and_then(|value| value.to_str().ok()),
        );
        let response = match render_rss(&state, name, &env, &locale).await {
            Ok(response) => web.finish(response),
            Err(error) => web.halt(error),
        };
        return web_app_controllers::apply_web_app_headers(&state, &mut web, response).await;
    }
    if format.is_none() {
        let response = web.halt(AppError::Status(406));
        return web_app_controllers::apply_web_app_headers(&state, &mut web, response).await;
    }
    let tag = match crate::models::tag::TagRow::find_normalized_or_not_found(state.reading(), name)
        .await
    {
        Ok(tag) if tag.is_usable() => tag,
        Ok(_) => {
            return crate::app::controllers::concerns::error_responses::respond_with_error(
                &state,
                None,
                &crate::error::AppError::NotFound,
            );
        }
        Err(error) => {
            return crate::app::controllers::concerns::error_responses::respond_with_error(
                &state, None, &error,
            );
        }
    };
    let tag_url = state.runtime.renderer.ctx.routes.tag_url(&tag.name);
    let header = [
        action_view::void(
            "link",
            &[
                ("href".to_owned(), AttrValue::str(&tag_url)),
                ("rel".to_owned(), AttrValue::str("alternate")),
                ("type".to_owned(), AttrValue::str("application/rss+xml")),
            ],
        ),
        action_view::void(
            "link",
            &[
                ("href".to_owned(), AttrValue::str(&tag_url)),
                ("rel".to_owned(), AttrValue::str("alternate")),
                (
                    "type".to_owned(),
                    AttrValue::str("application/activity+json"),
                ),
            ],
        ),
        action_view::void(
            "link",
            &[
                ("href".to_owned(), AttrValue::str(&tag_url)),
                ("rel".to_owned(), AttrValue::str("alternate")),
                (
                    "type".to_owned(),
                    AttrValue::str(
                        "application/ld+json; profile=\"https://www.w3.org/ns/activitystreams\"",
                    ),
                ),
            ],
        ),
        action_view::void(
            "meta",
            &[
                ("name".to_owned(), AttrValue::str("robots")),
                ("content".to_owned(), AttrValue::str("noindex")),
            ],
        ),
    ]
    .join("\n");
    web_app_controllers::finish_public_shell(
        &state,
        &mut web,
        &uri,
        &format!("#{}", tag.display_name.as_deref().unwrap_or(&tag.name)),
        &tag_url,
        &format!("{header}\n"),
        "",
    )
    .await
}

async fn render_rss(
    state: &AppState,
    name: &str,
    env: &RequestEnv,
    locale: &str,
) -> AppResult<Response> {
    let tag =
        crate::models::tag::TagRow::find_normalized_or_not_found(state.reading(), name).await?;
    if !tag.is_usable() {
        return Err(AppError::NotFound);
    }
    let limit = env
        .params
        .get("limit")
        .and_then(|value| match value {
            crate::vendor::linzer::ParamValue::Flat(value) if !is_blank(value) => {
                Some(crate::vendor::ruby_coerce::to_i(value))
            }
            _ => None,
        })
        .unwrap_or(20)
        .min(200);
    let local = env.params.get("local").is_some_and(|value| match value {
        crate::vendor::linzer::ParamValue::Flat(value) => {
            crate::vendor::active_model::truthy(Some(value.as_str()))
        }
        _ => false,
    });
    let mut redis = state.redis.clone();
    let local_setting = state
        .runtime
        .settings
        .read_string(state.reading(), &mut redis, "local_topic_feed_access")
        .await?;
    let remote_setting = state
        .runtime
        .settings
        .read_string(state.reading(), &mut redis, "remote_topic_feed_access")
        .await?;
    let query = crate::models::public_feed::build_with(
        crate::models::public_feed::Options {
            with_replies: true,
            with_reblogs: true,
            local,
            ..Default::default()
        },
        crate::models::public_feed::Audience {
            local_setting: crate::models::public_feed::Access::from_setting(&local_setting),
            remote_setting: crate::models::public_feed::Access::from_setting(&remote_setting),
            viewer: None,
            excluded_account_ids: &[],
            excluded_domains: &[],
            chosen_languages: &[],
        },
        &crate::models::public_feed::Extra {
            tags: Some(crate::models::public_feed::TagScopes {
                any: vec![tag.id],
                ..Default::default()
            }),
            ..Default::default()
        },
        limit,
        Default::default(),
    );
    let ids = match query {
        Some(query) => crate::models::public_feed::run(state.reading(), query).await?,
        None => Vec::new(),
    };
    let mut statuses = Vec::with_capacity(ids.len());
    for status in crate::models::status::StatusRow::find_many(state.reading(), &ids).await? {
        let content = crate::app::lib::inline_renderer::rss_status_content(
            state.reading(),
            &mut redis,
            &state.runtime.renderer,
            &status,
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
        let tags =
            crate::app::services::process_hashtags_service::status_tags(state.reading(), status.id)
                .await?;
        let account = crate::models::account::find(state.reading(), status.account_id).await?;
        statuses.push((status, account, content, media, tags));
    }
    let tag_url = state.runtime.renderer.ctx.routes.tag_url(&tag.name);
    let body = crate::app::lib::rss::build(|channel| {
        channel
            .title(&format!(
                "#{}",
                tag.display_name.as_deref().unwrap_or(&tag.name)
            ))
            .description(&crate::app::views::views_i18n::t_with(
                locale,
                "rss.descriptions.tag",
                &[("hashtag", tag.display_name.as_deref().unwrap_or(&tag.name))],
            ))
            .link(&tag_url)
            .generator(&format!(
                "Mastodon v{}",
                crate::support::version::to_s_from_env(&state.env)
            ));
        if let Some((status, _, _, _, _)) = statuses.first() {
            channel.last_build_date(crate::vendor::rfc822::Timestamp::utc(
                status.created_at.and_utc().timestamp(),
            ));
        }
        for (status, account, content, media, tags) in &statuses {
            let reference = crate::app::lib::inline_renderer::status_ref(status, account, None);
            let status_url = state
                .runtime
                .renderer
                .ctx
                .uris
                .url_for(&crate::app::lib::activitypub_tag_manager::Target::Status(
                    reference,
                ))
                .unwrap_or_default();
            channel.item(|item| {
                item.link(&status_url)
                    .pub_date(crate::vendor::rfc822::Timestamp::utc(
                        status.created_at.and_utc().timestamp(),
                    ))
                    .description(content);
                for (index, attachment) in media.iter().enumerate() {
                    let raw_url = attachment
                        .file_attachment()
                        .url(&state.runtime.renderer.paperclip, None, Default::default())
                        .unwrap_or_else(|_| attachment.remote_url.clone());
                    let url = state.runtime.renderer.ctx.full_asset_url(&raw_url);
                    let content_type = attachment.file_content_type.as_deref();
                    let size = attachment.file_file_size.map(i64::from);
                    if index == 0 && attachment.kind_name() == Some("audio") {
                        item.enclosure(&url, content_type, size);
                    }
                    item.media_content(&url, content_type, size, |media_content| {
                        media_content.medium(if attachment.kind_name() == Some("gifv") {
                            "image"
                        } else {
                            attachment.kind_name().unwrap_or("image")
                        });
                        media_content.rating(if status.sensitive {
                            "adult"
                        } else {
                            "nonadult"
                        });
                        // `if media_attachment.description.present?`
                        if let Some(description) =
                            attachment.description.as_deref().filter(|description| {
                                !crate::vendor::ruby_string::is_blank(description)
                            })
                        {
                            media_content.description(description);
                        }
                        if attachment.has_thumbnail() {
                            let thumbnail = attachment
                                .thumbnail_attachment()
                                .url(&state.runtime.renderer.paperclip, None, Default::default())
                                .unwrap_or_default();
                            media_content.thumbnail(&thumbnail);
                        }
                    });
                }
                for item_tag in tags {
                    item.category(item_tag.display_name.as_deref().unwrap_or(&item_tag.name));
                }
            });
        }
    })
    .map_err(|error| crate::error::AppError::Internal(error.to_string()))?;
    let mut response = body.into_response();
    response.headers_mut().insert(
        axum::http::header::CONTENT_TYPE,
        HeaderValue::from_static("application/rss+xml"),
    );
    crate::vendor::action_controller::expires_in(&mut response, 0, true);
    let authorized_fetch_mode = state.authorized_fetch_mode().await?;
    crate::app::controllers::concerns::web_app_controller_concern::vary_by_signature(
        &mut response,
        authorized_fetch_mode,
    );
    Ok(response)
}

async fn render_json(
    state: &AppState,
    name: &str,
    env: &RequestEnv,
    current_viewer: Option<i64>,
) -> AppResult<Response> {
    let tag =
        crate::models::tag::TagRow::find_normalized_or_not_found(state.reading(), name).await?;
    if !tag.is_usable() {
        return Err(AppError::NotFound);
    }
    let resolved = match base_controller::resolve(
        state,
        env,
        None,
        &Options {
            account_required: false,
            require_account_signature: true,
            ..Options::default()
        },
    )
    .await?
    {
        Ok(resolved) => resolved,
        Err(response) => return Ok(response),
    };
    let id = state.runtime.renderer.ctx.routes.tag_url(&tag.name);
    let json = ap_serializer::render(&ap_serializer::collection(
        &crate::app::presenters::activitypub_presenter::collection_presenter::Collection {
            id: Some(id),
            ordered: true,
            ..Default::default()
        },
    ));
    let mut response = base_controller::render(&json);
    base_controller::expires_in(
        &mut response,
        EXPIRES_IN,
        current_viewer.is_none() && resolved.public_fetch_mode(),
    );
    crate::app::controllers::concerns::web_app_controller_concern::vary_by_signature(
        &mut response,
        resolved.authorized_fetch_mode,
    );
    Ok(response)
}
