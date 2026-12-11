use axum::extract::{ConnectInfo, OriginalUri, Path, State};
use axum::http::{HeaderMap, HeaderValue};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};

use crate::app::controllers::activitypub::base_controller::{self, Options};
use crate::app::controllers::application_controller::{begin_web, Guards, Web};
use crate::app::controllers::concerns::account_owned_concern::Param;
use crate::app::controllers::web_app_controllers;
use crate::app::serializers::{ap_hydrate, ap_serializer, seo};
use crate::app::views::page::{self, Request as PageRequest};
use crate::error::{AppError, AppResult};
use crate::support::action_dispatch::request::RequestEnv;
use crate::vendor::ruby_datetime::naive_time_iso8601 as iso8601;
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/@{account_username}/{id}", get(show_by_username))
        .route(
            "/users/{account_username}/statuses/{id}",
            get(show_by_username),
        )
        .route("/ap/users/{account_id}/statuses/{id}", get(show_by_id))
        .route(
            "/users/{account_username}/statuses/{id}/activity",
            get(activity_by_username),
        )
        .route(
            "/ap/users/{account_id}/statuses/{id}/activity",
            get(activity_by_id),
        )
        .route("/@{account_username}/{id}/embed", get(embed))
        .route("/users/{account_username}/statuses/{id}/embed", get(embed))
}

fn status_id(value: &str) -> &str {
    value
        .strip_suffix(".json")
        .or_else(|| value.strip_suffix(".rss"))
        .or_else(|| value.strip_suffix(".html"))
        .unwrap_or(value)
}

async fn show_by_username(
    state: State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    uri: OriginalUri,
    Path((username, id)): Path<(String, String)>,
    env: RequestEnv,
) -> Response {
    // `with_options constraints: ->(req) { req.format.nil? || req.format.html? }`: only a page
    // request is sent to the short path; ActivityPub JSON is served here, at the status's id.
    let page_request = crate::support::action_dispatch::mime::formats(&env.mime_negotiation())
        .first()
        .is_none_or(|format| format.symbol.as_deref() == Some("html"));
    if uri.path().starts_with("/users/") && page_request {
        return web_app_controllers::permanent_redirect_with_vary(&format!("/@{username}/{id}"));
    }
    if username.contains('@') {
        return crate::app::controllers::remote_accounts_controller::index(
            state, peer, headers, uri,
        )
        .await;
    }
    let username = username
        .strip_suffix(".json")
        .or_else(|| username.strip_suffix(".rss"))
        .unwrap_or(&username);
    let id = status_id(&id);
    show(
        state,
        peer,
        headers,
        uri,
        Param::Username(username),
        id,
        env,
    )
    .await
}

async fn show_by_id(
    state: State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    uri: OriginalUri,
    Path((account_id, id)): Path<(String, String)>,
    env: RequestEnv,
) -> Response {
    let account_id = account_id
        .strip_suffix(".json")
        .or_else(|| account_id.strip_suffix(".rss"))
        .unwrap_or(&account_id);
    let id = status_id(&id);
    show(
        state,
        peer,
        headers,
        uri,
        Param::IdString(account_id),
        id,
        env,
    )
    .await
}

async fn activity_by_username(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path((username, id)): Path<(String, String)>,
    env: RequestEnv,
) -> Response {
    let id = status_id(&id);
    render_json_web(
        &state,
        peer,
        &headers,
        Param::Username(&username),
        id,
        &env,
        true,
    )
    .await
}

async fn activity_by_id(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path((account_id, id)): Path<(String, String)>,
    env: RequestEnv,
) -> Response {
    let id = status_id(&id);
    render_json_web(
        &state,
        peer,
        &headers,
        Param::IdString(&account_id),
        id,
        &env,
        true,
    )
    .await
}

async fn embed(
    state: State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    uri: OriginalUri,
    Path((username, id)): Path<(String, String)>,
    env: RequestEnv,
) -> Response {
    if username.contains('@') {
        return crate::app::controllers::remote_accounts_controller::index(
            state, peer, headers, uri,
        )
        .await;
    }
    let State(state) = state;
    let id = status_id(&id);
    let limited = crate::config::MastodonConfig::resolve(&state.env, state.rails_env())
        .limited_federation_mode;
    let mut web = match begin_web(
        &state,
        peer.map(|Extension(ConnectInfo(peer))| peer),
        &headers,
        Guards {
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
    let result = async {
        if limited && web.current.is_none() {
            let path = web.routes.new_user_session_path();
            return Ok(web.redirect_to(&path));
        }
        if let Some(response) =
            web_app_controllers::prepare_web_app(&state, &mut web, &headers, &uri, false).await?
        {
            return Ok(response);
        }
        let account =
            match crate::app::controllers::concerns::account_owned_concern::require_account(
                &state,
                Param::Username(&username),
                false,
            )
            .await?
            {
                Ok(account) => account,
                Err(response) => return Ok(web.finish(response)),
            };
        let id = id.parse::<i64>().map_err(|_| AppError::NotFound)?;
        let status = match crate::models::status::StatusRow::find(state.reading(), id).await {
            Ok(status) if status.account_id == account.id => status,
            Ok(_) | Err(AppError::NotFound) => return Err(AppError::NotFound),
            Err(error) => return Err(error),
        };
        let verification =
            if crate::app::controllers::concerns::signature_verification::signed_request(&env) {
                crate::app::controllers::concerns::signature_verification::verify(&state, &env)
                    .await?
            } else {
                crate::app::controllers::concerns::signature_verification::Verification::default()
            };
        let viewer = web
            .current
            .as_ref()
            .map(|current| current.user.account_id)
            .or_else(|| verification.account().map(|account| account.id));
        let policy = crate::policies::status_policy::StatusPolicyFacts::load(
            state.reading(),
            status.id,
            viewer,
        )
        .await?;
        if !policy.show() || status.is_hidden() || status.reblog_of_id.is_some() {
            return Err(AppError::NotFound);
        }
        Ok(match render_embed(&state, &web, &headers, &status).await {
            Ok((body, policy)) => {
                let mut response = axum::response::Html(body).into_response();
                crate::vendor::action_controller::expires_in(&mut response, 180, true);
                if let Ok(value) = HeaderValue::from_str(&policy) {
                    response
                        .headers_mut()
                        .insert(crate::config::content_security_policy::HEADER, value);
                }
                response.headers_mut().remove("x-frame-options");
                set_link_header(&state, &status, &account, &mut response);
                crate::app::controllers::concerns::web_app_controller_concern::vary_by_signature(
                    &mut response,
                    false,
                );
                let response = web.finish(response);
                web_app_controllers::apply_web_app_headers(&state, &mut web, response).await
            }
            Err(error) => web.halt(error),
        })
    }
    .await;
    web.respond(result)
}

async fn render_embed(
    state: &AppState,
    web: &Web,
    headers: &HeaderMap,
    status: &crate::models::status::StatusRow,
) -> AppResult<(String, String)> {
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
    let initial = match web.current.as_ref() {
        Some(current) => crate::app::views::initial_state::load(state, current, &locale).await?,
        None => crate::app::views::initial_state::load_anonymous(state, &locale).await?,
    };
    let initial_state = crate::app::helpers::application_helper::render_initial_state_presenter(
        &initial.serializer,
        &initial.presenter,
        state.reading(),
        &state.runtime.config.software_update_url,
        &crate::support::version::gem_version_from_env(&state.env),
    )
    .await?;
    let hosts = state.hosts();
    let mut chrome = page::chrome(
        state,
        &PageRequest {
            locale: &locale,
            user: None,
            csrf_token: None,
            skip_csrf_meta_tags: true,
            force_color_scheme: Some("light"),
            html_classes: None,
            host: &hosts.web_domain,
            web_app: false,
            admin: false,
        },
    )
    .await?;
    chrome.content_security_policy =
        crate::app::controllers::media_controller::without_frame_ancestors(
            &chrome.content_security_policy,
        );
    let content = crate::app::views::statuses::embed::render(&locale, status.id);
    // `vite_typescript_tag 'embed.tsx', integrity: true, crossorigin: 'anonymous'`, and
    // `theme_style_tags 'default'` whatever the site's theme.
    let vite_embed_tag = page::typescript_tag_with(
        state,
        "embed.tsx",
        vec![(
            "integrity".to_owned(),
            crate::vendor::action_view::AttrValue::Boolean(true),
        )],
    );
    let theme_style_tags = crate::app::helpers::theme_helper::theme_style_tags(
        "default",
        &crate::vendor::vite_rails::Runtime {
            config: &state.vite.config,
            manifest: &state.vite.manifest,
            assets: &state.runtime.renderer.ctx.assets,
            secure: crate::app::controllers::concerns::request_target::secure(),
        },
    )
    .map_err(|error| crate::error::AppError::Internal(error.to_string()))?;
    let body = crate::app::views::layouts::embedded::render(
        &crate::app::views::layouts::embedded::Layout {
            locale: &locale,
            cdn_host: chrome.cdn_host.as_deref(),
            storage_host: chrome.storage_host.as_deref(),
            javascript_inline_tag: &chrome.javascript_inline_tag,
            vite_polyfills_tag: chrome.vite_polyfills_tag.as_deref(),
            theme_style_tags: &theme_style_tags,
            vite_preload_locale: &chrome.vite_preload_locale,
            initial_state: &initial_state,
            vite_embed_tag: &vite_embed_tag,
            content: &content,
            csp_nonce: &chrome.csp_nonce,
        },
    );
    Ok((body, chrome.content_security_policy))
}

async fn show(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    OriginalUri(uri): OriginalUri,
    account: Param<'_>,
    status_id: &str,
    env: RequestEnv,
) -> Response {
    let format = crate::support::action_dispatch::mime::respond_to(
        &env.mime_negotiation(),
        &[
            crate::support::action_dispatch::mime::html(),
            crate::support::action_dispatch::mime::json(),
        ],
    );
    if format.as_ref().and_then(|format| format.symbol.as_deref()) == Some("json") {
        return render_json_web(&state, peer, &headers, account, status_id, &env, false).await;
    }
    let mut web = match web_app_controllers::begin_public_web_app(
        &state, peer, &headers, &uri, false,
    )
    .await
    {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    if format.is_none() {
        return web.halt(AppError::Status(406));
    }
    render_html(&state, web, &headers, &uri, account, status_id, &env).await
}

async fn render_html(
    state: &AppState,
    mut web: Web,
    headers: &HeaderMap,
    uri: &axum::http::Uri,
    account_param: Param<'_>,
    status_id: &str,
    env: &RequestEnv,
) -> Response {
    let numeric_path = matches!(account_param, Param::Id(_) | Param::IdString(_));
    let account = match crate::app::controllers::concerns::account_owned_concern::require_account(
        state,
        account_param,
        false,
    )
    .await
    {
        Ok(Ok(account)) => account,
        Ok(Err(response)) => return web.finish(response),
        Err(error) => return web.halt(error),
    };
    let status_id = match status_id.parse::<i64>() {
        Ok(status_id) => status_id,
        Err(_) => return web.halt(AppError::NotFound),
    };
    let status = match crate::models::status::StatusRow::find(state.reading(), status_id).await {
        Ok(status) if status.account_id == account.id => status,
        Ok(_) | Err(AppError::NotFound) => return web.halt(AppError::NotFound),
        Err(error) => return web.halt(error),
    };
    let verification =
        if crate::app::controllers::concerns::signature_verification::signed_request(env) {
            match crate::app::controllers::concerns::signature_verification::verify(state, env)
                .await
            {
                Ok(verification) => verification,
                Err(error) => return web.halt(error),
            }
        } else {
            crate::app::controllers::concerns::signature_verification::Verification::default()
        };
    let viewer = web
        .current
        .as_ref()
        .map(|current| current.user.account_id)
        .or_else(|| verification.account().map(|account| account.id));
    let policy = match crate::policies::status_policy::StatusPolicyFacts::load(
        state.reading(),
        status.id,
        viewer,
    )
    .await
    {
        Ok(policy) => policy,
        Err(error) => return web.halt(error),
    };
    if !policy.show() {
        return web.halt(AppError::NotFound);
    }
    if let Some(original_id) = status.reblog_of_id {
        let original =
            match crate::models::status::StatusRow::find(state.reading(), original_id).await {
                Ok(original) => original,
                Err(error) => return web.halt(error),
            };
        let original_account =
            match crate::models::account::find(state.reading(), original.account_id).await {
                Ok(account) => account,
                Err(error) => return web.halt(error),
            };
        let reference =
            crate::app::lib::inline_renderer::status_ref(&original, &original_account, None);
        let Some(url) = state.runtime.renderer.ctx.uris.url_for(
            &crate::app::lib::activitypub_tag_manager::Target::Status(reference),
        ) else {
            return web.halt(AppError::NotFound);
        };
        let response = web.redirect_to(&url);
        return web_app_controllers::apply_web_app_headers(state, &mut web, response).await;
    }
    if numeric_path {
        let Some(path) = web
            .routes
            .short_account_status_url(&account.username, status.id)
        else {
            return web.halt(AppError::NotFound);
        };
        let response = web.redirect_to(&path);
        return web_app_controllers::apply_web_app_headers(state, &mut web, response).await;
    }
    let status_url = match crate::config::Routes::from_hosts(&state.hosts())
        .short_account_status_url(&account.username, status.id)
    {
        Some(url) => url,
        None => return AppError::NotFound.into_response(),
    };
    let author = account.clone();
    let actor_url = state
        .runtime
        .renderer
        .ctx
        .uris
        .uri_for(&crate::app::lib::activitypub_tag_manager::Target::Status(
            crate::app::lib::inline_renderer::status_ref(&status, &author, None),
        ))
        .unwrap_or_else(|| status_url.clone());
    let display_name = if account.display_name.trim().is_empty() {
        account.username.clone()
    } else {
        account.display_name.clone()
    };
    let snippet = crate::app::lib::plain_text_formatter::to_plain_text(
        if status.spoiler_text.trim().is_empty() {
            &status.text
        } else {
            &status.spoiler_text
        },
        account.is_local(),
    );
    let snippet = crate::vendor::action_view::truncate_text(&snippet, 50, "…");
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
    let title = crate::app::views::views_i18n::t_with(
        &locale,
        "statuses.title",
        &[("name", &display_name), ("quote", &snippet)],
    );
    let description = match crate::app::helpers::statuses_helper::status_description_from_db(
        state.reading(),
        status.id,
        &locale,
    )
    .await
    {
        Ok(description) => description,
        Err(error) => return web.halt(error),
    };
    let hosts = state.hosts();
    let acct = crate::app::helpers::accounts_helper::acct(
        account.is_local(),
        &account.acct(),
        &account.pretty_acct(),
        &hosts.local_domain,
    );
    let site_title = match crate::app::presenters::instance_presenter::title(
        state.reading(),
        &mut state.redis.clone(),
        &state.runtime.settings,
    )
    .await
    {
        Ok(value) => value,
        Err(error) => return web.halt(error),
    };
    let oembed_url = crate::config::routes::with_query(
        "/api/oembed",
        &[
            ("url", Some(status_url.clone())),
            ("format", Some("json".to_owned())),
        ],
    );
    let noindex = match crate::models::user::id_for_account(state.reading(), account.id).await {
        Ok(Some(user_id)) => {
            match crate::models::concerns::user::has_settings::HasSettings::load(
                state.reading(),
                user_id,
                &locale,
            )
            .await
            {
                Ok(settings) => settings.prefers_noindex(),
                Err(error) => return web.halt(AppError::Internal(error.to_string())),
            }
        }
        Ok(None) => false,
        Err(error) => return web.halt(error),
    };
    let media_rows = match crate::models::media_attachment::MediaAttachmentRow::for_status(
        state.reading(),
        status.id,
    )
    .await
    {
        Ok(rows) => rows,
        Err(error) => return web.halt(error),
    };
    let ordered_ids = crate::models::status::ordered_media_attachments(
        &media_rows.iter().map(|row| row.id).collect::<Vec<_>>(),
        status.ordered_media_attachment_ids.as_deref(),
    );
    let mut ordered_media = Vec::with_capacity(media_rows.len());
    for id in ordered_ids {
        if let Some(row) = media_rows.iter().find(|row| row.id == id) {
            let mut facts = row.facts(&state.runtime.renderer.paperclip, false);
            facts.file_url_original = state
                .runtime
                .renderer
                .ctx
                .full_asset_url(&facts.file_url_original);
            facts.file_url_small = state
                .runtime
                .renderer
                .ctx
                .full_asset_url(&facts.file_url_small);
            facts.thumbnail_url_original = state
                .runtime
                .renderer
                .ctx
                .full_asset_url(&facts.thumbnail_url_original);
            let player_url = state
                .runtime
                .renderer
                .ctx
                .routes
                .player_medium_url(&row.to_param());
            ordered_media.push((row, facts, player_url));
        }
    }
    let media = ordered_media
        .iter()
        .map(
            |(row, facts, player_url)| crate::app::views::statuses::show::Media {
                kind: facts.kind.as_deref().unwrap_or("unknown"),
                original_url: &facts.file_url_original,
                small_url: &facts.file_url_small,
                content_type: row.file_content_type.as_deref(),
                meta: &facts.meta,
                description: facts.description.as_deref(),
                player_url,
            },
        )
        .collect::<Vec<_>>();
    let preview_sensitive_media = match state
        .runtime
        .settings
        .read(
            state.reading(),
            &mut state.redis.clone(),
            "preview_sensitive_media",
        )
        .await
    {
        Ok(value) => value.as_bool().unwrap_or(false),
        Err(error) => return web.halt(error),
    };
    let avatar_url = state
        .runtime
        .renderer
        .ctx
        .full_asset_url(&account.avatar_original_url(&state.runtime.renderer.paperclip));
    let account_stats =
        match crate::models::account::account_stat(state.reading(), account.id).await {
            Ok(stats) => stats,
            Err(error) => return web.halt(error),
        };
    let status_stats =
        match crate::models::status_stat::StatusStat::find_by_status(state.reading(), status.id)
            .await
        {
            Ok(stats) => stats.unwrap_or(crate::models::status_stat::StatusStat {
                id: 0,
                status_id: status.id,
                replies_count: 0,
                reblogs_count: 0,
                favourites_count: 0,
                quotes_count: 0,
                untrusted_favourites_count: None,
                untrusted_reblogs_count: None,
                created_at: status.created_at,
                updated_at: status.updated_at,
            }),
            Err(error) => return web.halt(error),
        };
    let formatted_text = match crate::app::lib::inline_renderer::format_status_content(
        state.reading(),
        &mut state.redis.clone(),
        &state.runtime.renderer,
        &status,
    )
    .await
    {
        Ok(text) => text,
        Err(error) => return web.halt(error),
    };
    let seo = match seo_posting(
        state,
        SeoFacts {
            status: &status,
            account: &account,
            url: &status_url,
            text: formatted_text,
            status_stats: &status_stats,
            account_stats: &account_stats,
            avatar_url: &avatar_url,
            media: &ordered_media,
        },
    )
    .await
    {
        Ok(seo) => seo,
        Err(error) => return web.halt(error),
    };
    let seo_schema = if noindex {
        None
    } else {
        match crate::app::helpers::statuses_helper::render_seo_schema(
            crate::app::helpers::statuses_helper::SeoObject::Status(&seo),
        ) {
            Ok(schema) => Some(schema),
            Err(error) => return web.halt(error),
        }
    };
    let header = match crate::app::views::statuses::show::header_tags(
        &crate::app::views::statuses::show::Show {
            noindex,
            seo_schema: seo_schema.as_deref(),
            oembed_url: &oembed_url,
            actor_url: &actor_url,
            site_title: &site_title,
            og_title: &format!("{display_name} ({acct})"),
            status_url: &status_url,
            published: &iso8601(status.created_at),
            language: status.language.as_deref(),
            profile_username: acct.strip_prefix('@').unwrap_or(&acct),
            description: &description,
            sensitive: status.sensitive,
            preview_sensitive_media,
            avatar_url: &avatar_url,
            media: &media,
        },
    ) {
        Ok(header) => header,
        Err(error) => return web.halt(error),
    };
    let signed_in = viewer.is_some();
    let mut response = web_app_controllers::render_public_shell_with_web(
        state,
        &mut web,
        &locale,
        &crate::app::views::web_app_page::WebAppPage {
            page_title: Some(&title),
            path: uri.path(),
            url: &status_url,
            extra_header_tags: &header,
            description: (!description.is_empty()).then_some(description.as_str()),
            custom_og_tags: Some(""),
        },
    )
    .await;
    response = web_app_controllers::apply_web_app_headers(state, &mut web, response).await;
    if !signed_in {
        crate::vendor::action_controller::expires_in(&mut response, 10, true);
    }
    set_link_header(state, &status, &account, &mut response);
    crate::app::controllers::concerns::web_app_controller_concern::vary_by_signature(
        &mut response,
        false,
    );
    response
}

type OrderedMedia<'a> = (
    &'a crate::models::media_attachment::MediaAttachmentRow,
    crate::app::serializers::rest_serializer::MediaAttachment,
    String,
);

struct SeoFacts<'a> {
    status: &'a crate::models::status::StatusRow,
    account: &'a crate::models::account::AccountRow,
    url: &'a str,
    text: String,
    status_stats: &'a crate::models::status_stat::StatusStat,
    account_stats: &'a crate::models::account::AccountStat,
    avatar_url: &'a str,
    media: &'a [OrderedMedia<'a>],
}

/// What `SEO::SocialMediaPostingSerializer` reads off the status.
async fn seo_posting(
    state: &AppState,
    facts: SeoFacts<'_>,
) -> AppResult<seo::social_media_posting_serializer::SocialMediaPosting> {
    use seo::social_media_posting_serializer::{
        Media, MediaKind, QuotedStatus, SocialMediaPosting,
    };

    let SeoFacts {
        status,
        account,
        url,
        text,
        status_stats,
        account_stats,
        avatar_url,
        media,
    } = facts;
    let media = media
        .iter()
        .map(|(row, facts, player_url)| Media {
            kind: MediaKind::from_type(facts.kind.as_deref()),
            upload_date: iso8601(row.created_at),
            content_url: facts.file_url_original.clone(),
            thumbnail_url: if facts.thumbnail_present {
                facts.thumbnail_url_original.clone()
            } else {
                facts.file_url_small.clone()
            },
            embed_url: player_url.clone(),
            description: facts.description.clone(),
            meta: facts.meta.clone(),
        })
        .collect();

    // `has_one :quote`, whatever its state; `quote.quoted_status` under `Status`'s default scope.
    let quoted_status_id: Option<Option<i64>> =
        sqlx::query_scalar("SELECT quoted_status_id FROM quotes WHERE status_id = $1")
            .bind(status.id)
            .fetch_optional(state.reading())
            .await?;
    let quote = match quoted_status_id {
        None => None,
        Some(quoted_status_id) => Some(match kept_status_url(state, quoted_status_id).await? {
            Some(url) => QuotedStatus::Present { url },
            None => QuotedStatus::Missing,
        }),
    };

    // `preview_card.url` is the card's own URL; `preview_cards_status.url` only sets the
    // card's `original_url`. Nothing keeps the card when the join row stays, and `nil.url`
    // raises.
    let preview_card: Option<Option<String>> = sqlx::query_scalar(
        "SELECT preview_cards.url FROM preview_cards_statuses \
         LEFT JOIN preview_cards ON preview_cards.id = preview_cards_statuses.preview_card_id \
         WHERE preview_cards_statuses.status_id = $1 \
         ORDER BY preview_cards_statuses.preview_card_id LIMIT 1",
    )
    .bind(status.id)
    .fetch_optional(state.reading())
    .await?;
    let preview_card_url = preview_card
        .map(|url| {
            url.ok_or_else(|| {
                AppError::Internal("undefined method 'url' for nil (preview_card)".to_owned())
            })
        })
        .transpose()?;

    let reply = status.in_reply_to_id.is_some() || status.reply;
    let thread_url = kept_status_url(state, status.in_reply_to_id)
        .await?
        .flatten();

    let author = seo::person_serializer::Person::of(state, account, account_stats, avatar_url);
    Ok(SocialMediaPosting {
        url: url.to_owned(),
        date_published: iso8601(status.created_at),
        date_modified: status.edited_at.map(iso8601),
        text,
        favourites_count: status_stats.favourites_count(),
        reblogs_count: status_stats.reblogs_count(),
        replies_count: status_stats.replies_count(),
        media,
        quote,
        preview_card_url,
        reply,
        thread_url,
        author,
    })
}

/// `ActivityPub::TagManager.instance.url_for` of the status `id`, when `Status`'s default
/// scope finds it (it is not deleted).
async fn kept_status_url(state: &AppState, id: Option<i64>) -> AppResult<Option<Option<String>>> {
    let Some(id) = id else {
        return Ok(None);
    };
    let Some(row) = crate::models::status::StatusRow::find_by_id(state.reading(), id).await? else {
        return Ok(None);
    };
    if row.deleted_at.is_some() {
        return Ok(None);
    }
    let author = crate::models::account::find(state.reading(), row.account_id).await?;
    Ok(Some(state.runtime.renderer.ctx.uris.url_for(
        &crate::app::lib::activitypub_tag_manager::Target::Status(
            crate::app::lib::inline_renderer::status_ref(&row, &author, None),
        ),
    )))
}

async fn render_json(
    state: &AppState,
    account_param: Param<'_>,
    status_id: &str,
    env: &RequestEnv,
    activity: bool,
    current_viewer: Option<i64>,
) -> AppResult<Response> {
    let resolved = match base_controller::resolve(
        state,
        env,
        Some(account_param),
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
    let account = resolved.account();
    let status_id = crate::app::controllers::api::base_controller::parse_id(status_id)?;
    let status = crate::models::status::StatusRow::find(state.reading(), status_id).await?;
    if status.account_id != account.id {
        return Err(AppError::NotFound);
    }
    let viewer =
        current_viewer.or_else(|| resolved.signed_request_account().map(|viewer| viewer.id));
    let policy =
        crate::policies::status_policy::StatusPolicyFacts::load(state.reading(), status.id, viewer)
            .await?;
    if !policy.show() {
        return Err(AppError::NotFound);
    }
    let mut redis = state.redis.clone();
    let now = chrono::Utc::now();
    let doc = if activity {
        if status.reblog_of_id.is_some() {
            ap_hydrate::announce_note(
                state.reading(),
                &mut redis,
                &state.runtime.renderer,
                &status,
                now,
            )
            .await?
        } else {
            ap_hydrate::create_note(
                state.reading(),
                &mut redis,
                &state.runtime.renderer,
                &status,
                now,
            )
            .await?
        }
    } else {
        ap_serializer::note(
            &state.runtime.renderer.ctx,
            &ap_hydrate::note(
                state.reading(),
                &mut redis,
                &state.runtime.renderer,
                &status,
                now,
            )
            .await?,
        )
    };
    let json = ap_serializer::render(&doc);
    let mut response = base_controller::render(&json);
    let expires = if !activity
        && crate::models::quote::Quote::find_by_status(state.reading(), status.id)
            .await?
            .is_some_and(|quote| quote.state() == Some(crate::models::quote::State::Pending))
    {
        5
    } else {
        3 * 60
    };
    let public =
        current_viewer.is_none() && status.is_distributable() && resolved.public_fetch_mode();
    base_controller::expires_in(&mut response, expires, public);
    crate::app::controllers::concerns::web_app_controller_concern::vary_by_signature(
        &mut response,
        resolved.authorized_fetch_mode,
    );
    set_link_header(state, &status, account, &mut response);
    Ok(response)
}

async fn render_json_web(
    state: &AppState,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: &HeaderMap,
    account_param: Param<'_>,
    status_id: &str,
    env: &RequestEnv,
    activity: bool,
) -> Response {
    let limited = crate::config::MastodonConfig::resolve(&state.env, state.rails_env())
        .limited_federation_mode;
    let mut web = match begin_web(
        state,
        peer.map(|Extension(ConnectInfo(peer))| peer),
        headers,
        Guards {
            check_self_destruct: true,
            require_functional: activity || limited,
            update_user_sign_in: true,
            store_referrer: false,
        },
    )
    .await
    {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let uri = env
            .original_fullpath()
            .parse::<axum::http::Uri>()
            .unwrap_or_else(|_| axum::http::Uri::from_static("/"));
        if let Some(response) =
            web_app_controllers::prepare_web_app(state, &mut web, headers, &uri, false).await?
        {
            return Ok(response);
        }
        let viewer = web.current.as_ref().map(|current| current.user.account_id);
        Ok(
            match render_json(state, account_param, status_id, env, activity, viewer).await {
                Ok(response) => {
                    let response = web.finish(response);
                    web_app_controllers::apply_web_app_headers(state, &mut web, response).await
                }
                Err(error) => web.halt(error),
            },
        )
    }
    .await;
    web.respond(result)
}

fn set_link_header(
    state: &AppState,
    status: &crate::models::status::StatusRow,
    account: &crate::models::account::AccountRow,
    response: &mut Response,
) {
    let reference = crate::app::lib::inline_renderer::status_ref(status, account, None);
    let Some(uri) = state.runtime.renderer.ctx.uris.uri_for(
        &crate::app::lib::activitypub_tag_manager::Target::Status(reference),
    ) else {
        return;
    };
    let header = crate::vendor::link_header::LinkHeader {
        links: vec![crate::vendor::link_header::Link {
            href: uri,
            attr_pairs: vec![
                ("rel".to_owned(), "alternate".to_owned()),
                ("type".to_owned(), "application/activity+json".to_owned()),
            ],
        }],
    }
    .to_string();
    if let Ok(value) = HeaderValue::from_str(&header) {
        response
            .headers_mut()
            .insert(axum::http::header::LINK, value);
    }
}
