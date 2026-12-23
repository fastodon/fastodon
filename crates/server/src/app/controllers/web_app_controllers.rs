use axum::extract::{ConnectInfo, OriginalUri, Path, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};

use crate::app::controllers::application_controller::{begin_web, Guards, Web};
use crate::app::controllers::concerns::account_owned_concern::{self, Param};
use crate::app::controllers::concerns::web_app_controller_concern as concern;
use crate::app::views::page;
use crate::app::views::terms_of_service_interstitial::show as interstitial;
use crate::app::views::views_i18n::t;
use crate::app::views::web_app_page::{self, WebAppPage};
use crate::error::{AppError, AppResult};
use crate::AppState;

pub const NOINDEX_META: &str = "<meta content=\"noindex\" name=\"robots\">\n";

pub fn routes() -> Router<AppState> {
    let mut router = Router::new()
        .route(
            "/",
            get(home)
                .post(root_not_found)
                .put(root_not_found)
                .patch(root_not_found)
                .delete(root_not_found),
        )
        .route("/about", get(about))
        .route("/about/more", get(redirect_about))
        .route("/directory", get(directory))
        .route("/privacy-policy", get(privacy))
        .route("/terms-of-service", get(terms_of_service))
        .route("/terms-of-service/{date}", get(terms_of_service))
        .route("/terms", get(redirect_terms))
        .route("/settings", get(redirect_settings))
        .route("/.well-known/change-password", get(redirect_password))
        .route("/.well-known/proxy", get(redirect_interaction))
        .route("/authorize_follow", get(redirect_interaction))
        .route("/web", get(redirect_web_root))
        .route("/web/", get(redirect_web_root))
        .route("/web/{*any}", get(redirect_web));
    for path in [
        "/bookmarks",
        "/conversations",
        "/domain_blocks",
        "/favourites",
        "/follow_requests",
        "/followed_tags",
        "/getting-started",
        "/home",
        "/keyboard-shortcuts",
        "/mutes",
        "/public",
        "/public/local",
        "/public/remote",
        "/publish",
        "/search",
        "/overview",
        "/overview/about",
    ] {
        router = router.route(path, get(home));
    }
    for root in [
        "/blocks",
        "/collections",
        "/deck",
        "/explore",
        "/links",
        "/lists",
        "/notifications_v2",
        "/notifications",
        "/profile",
        "/start",
        "/statuses",
    ] {
        router = router
            .route(root, get(home))
            .route(&format!("{root}/"), get(home));
    }
    router
}

async fn root_not_found() -> StatusCode {
    StatusCode::NOT_FOUND
}

async fn redirect_about() -> Response {
    permanent_redirect("/about")
}

async fn redirect_terms() -> Response {
    permanent_redirect("/terms-of-service")
}

async fn redirect_settings() -> Response {
    permanent_redirect("/settings/profile")
}

async fn redirect_password() -> Response {
    permanent_redirect("/auth/edit")
}

async fn redirect_interaction(OriginalUri(uri): OriginalUri) -> Response {
    let path = match uri.query() {
        Some(query) => format!("/authorize_interaction?{query}"),
        None => "/authorize_interaction".to_owned(),
    };
    permanent_redirect(&path)
}

async fn redirect_web_root() -> Response {
    crate::app::controllers::application_controller::redirect_to("/", None)
}

async fn redirect_web(Path(any): Path<String>) -> Response {
    crate::app::controllers::application_controller::redirect_to(&format!("/{any}"), None)
}

pub async fn fallback(
    state: State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    uri: OriginalUri,
    method: Method,
) -> Response {
    if !matches!(method, Method::GET | Method::HEAD) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let path = uri.path();
    if let Some(encoded) = path.strip_prefix("/%40") {
        return permanent_redirect(&format!("/@{encoded}"));
    }
    let react_prefix = [
        "/blocks/",
        "/collections/",
        "/deck/",
        "/explore/",
        "/links/",
        "/lists/",
        "/notifications_v2/",
        "/notifications/",
        "/profile/",
        "/start/",
        "/statuses/",
    ]
    .iter()
    .any(|prefix| path.starts_with(prefix));
    if react_prefix {
        return home(state, peer, headers, uri).await;
    }
    // `get '/@:username_with_domain/(*any)', to: 'remote_accounts#index'`, behind the account,
    // status and collection routes.
    if path
        .strip_prefix("/@")
        .is_some_and(|rest| !rest.is_empty() && !rest.starts_with('/'))
    {
        return crate::app::controllers::remote_accounts_controller::index(
            state, peer, headers, uri,
        )
        .await;
    }
    StatusCode::NOT_FOUND.into_response()
}

pub async fn render_account_shell(
    state: &AppState,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: &HeaderMap,
    uri: &axum::http::Uri,
    param: Param<'_>,
) -> Response {
    render_account_shell_inner(state, peer, headers, uri, param, None, true).await
}

pub async fn reject_account_shell(
    state: &AppState,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: &HeaderMap,
    uri: &axum::http::Uri,
    param: Param<'_>,
) -> Response {
    render_account_shell_inner(state, peer, headers, uri, param, None, false).await
}

pub async fn render_account_collection_shell(
    state: &AppState,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: &HeaderMap,
    uri: &axum::http::Uri,
    param: Param<'_>,
    following: bool,
) -> Response {
    render_account_shell_inner(state, peer, headers, uri, param, Some(following), true).await
}

async fn render_account_shell_inner(
    state: &AppState,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: &HeaderMap,
    uri: &axum::http::Uri,
    param: Param<'_>,
    collection_following: Option<bool>,
    acceptable: bool,
) -> Response {
    let limited = crate::config::MastodonConfig::resolve(&state.env, state.rails_env())
        .limited_federation_mode;
    let mut web = match begin_web(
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
        if let Some(response) = prepare_web_app(state, &mut web, headers, uri, false).await? {
            return Ok(response);
        }
        let account = match account_owned_concern::require_account(state, param, false).await? {
            Ok(account) => account,
            Err(response) => return Ok(web.finish(response)),
        };
        if !acceptable {
            return Err(AppError::Status(406));
        }
        let locale = web.locale();
        let hosts = state.hosts();
        let path = uri.path().to_owned();
        let canonical_url = match collection_following {
            Some(true) => web.routes.account_following_index_url(&account.username),
            Some(false) => web.routes.account_followers_url(&account.username),
            None => web
                .routes
                .short_account_url(&account.username)
                .unwrap_or_else(|| format!("{}{path}", web.routes.base())),
        };
        let name = if account.display_name.trim().is_empty() {
            account.username.clone()
        } else {
            account.display_name.clone()
        };
        let acct = crate::app::helpers::accounts_helper::acct(
            account.is_local(),
            &account.acct(),
            &account.pretty_acct(),
            &hosts.local_domain,
        );
        let title = format!("{name} ({acct})");
        let stats = crate::models::account::account_stat(state.reading(), account.id).await?;
        let number = |value| {
            crate::app::helpers::application_helper::friendly_number_to_human(value, &locale)
                .unwrap_or_else(|| value.to_string())
        };
        let description = [
            format!(
                "{} {}",
                number(stats.statuses_count),
                crate::app::views::views_i18n::t_count(
                    &locale,
                    "accounts.posts",
                    stats.statuses_count
                )
            ),
            format!(
                "{} {}",
                number(stats.following_count),
                crate::app::views::views_i18n::t_count(
                    &locale,
                    "accounts.following",
                    stats.following_count,
                )
            ),
            format!(
                "{} {}",
                number(stats.followers_count),
                crate::app::views::views_i18n::t_count(
                    &locale,
                    "accounts.followers",
                    stats.followers_count,
                )
            ),
        ]
        .join(", ");
        let description = format!("{description} · {}", account.note);
        let user_id: Option<i64> =
            crate::models::user::id_for_account(state.reading(), account.id).await?;
        let noindex = match user_id {
            Some(user_id) => match crate::models::concerns::user::has_settings::HasSettings::load(
                state.reading(),
                user_id,
                &locale,
            )
            .await
            {
                Ok(settings) => settings.prefers_noindex(),
                Err(error) => return Err(AppError::Internal(error.to_string())),
            },
            None => false,
        };
        let mut redis = state.redis.clone();
        let settings = &state.runtime.settings;
        let site_title = crate::app::presenters::instance_presenter::title(
            state.reading(),
            &mut redis,
            settings,
        )
        .await?;
        let actor_url = state
            .runtime
            .renderer
            .ctx
            .uris
            .uri_for(&crate::app::lib::activitypub_tag_manager::Target::Account(
                crate::app::lib::inline_renderer::account_ref(&account),
            ))
            .unwrap_or_else(|| canonical_url.clone());
        let rss_url = path
            .split_once("/tagged/")
            .and_then(|(_, tag)| {
                web.routes
                    .short_account_tag_url(&account.username, tag.trim_end_matches(".html"))
            })
            .map(|url| format!("{url}.rss"))
            .unwrap_or_else(|| format!("{canonical_url}.rss"));
        let avatar_url = state
            .runtime
            .renderer
            .ctx
            .full_asset_url(&account.avatar_original_url(&state.runtime.renderer.paperclip));
        let verifiable_urls: Vec<String> = account
            .fields()
            .into_iter()
            .filter(|field| field.is_verifiable())
            .filter_map(|field| field.value_for_verification())
            .collect();
        let acct = crate::app::helpers::accounts_helper::acct(
            account.is_local(),
            &account.acct(),
            &account.pretty_acct(),
            &hosts.local_domain,
        );
        let seo_schema = if noindex || collection_following.is_some() {
            None
        } else {
            let page = crate::app::serializers::seo::profile_page_serializer::ProfilePage {
                date_published: crate::vendor::ruby_datetime::naive_time_iso8601(
                    account.created_at,
                ),
                date_modified: crate::vendor::ruby_datetime::naive_time_iso8601(account.updated_at),
                main_entity: crate::app::serializers::seo::person_serializer::Person::of(
                    state,
                    &account,
                    &stats,
                    &avatar_url,
                ),
            };
            Some(crate::app::helpers::statuses_helper::render_seo_schema(
                crate::app::helpers::statuses_helper::SeoObject::Account(&page),
            )?)
        };
        let header_tags = match collection_following {
            Some(_) => crate::app::views::accounts::show::collection_header_tags(
                &crate::app::views::accounts::show::Collection {
                    description: &description,
                    url: &canonical_url,
                    site_title: &site_title,
                    avatar_url: &avatar_url,
                    acct_without_at: acct.strip_prefix('@').unwrap_or(&acct),
                },
            ),
            None => crate::app::views::accounts::show::header_tags(
                &crate::app::views::accounts::show::Show {
                    page_title: &title,
                    noindex,
                    seo_schema: seo_schema.as_deref(),
                    rss_url: &rss_url,
                    actor_url: &actor_url,
                    verifiable_urls: &verifiable_urls,
                    description: &description,
                    url: &canonical_url,
                    site_title: &site_title,
                    avatar_url: &avatar_url,
                    acct_without_at: acct.strip_prefix('@').unwrap_or(&acct),
                },
            ),
        };
        let rendered = web_app_page::render(
            state,
            &mut web,
            &locale,
            &WebAppPage {
                page_title: collection_following.is_none().then_some(title.as_str()),
                path: &path,
                url: &canonical_url,
                extra_header_tags: &header_tags,
                description: Some(&description),
                custom_og_tags: Some(""),
            },
        )
        .await?;
        let response = rendered.into_response();
        let signed_in = web.current.is_some();
        // AccountsController varies by `actors_require_signature?`, the follower and following
        // pages by `public_fetch_mode?`.
        let signed_vary = if collection_following.is_some() {
            state.authorized_fetch_mode().await?
        } else {
            state.actors_require_signature().await?
        };
        let response = web.finish(response);
        let mut response = apply_web_app_headers(state, &mut web, response).await;
        let webfinger_resource = format!("acct:{}@{}", account.username, hosts.local_domain);
        let actor_link = state
            .runtime
            .renderer
            .ctx
            .uris
            .uri_for(&crate::app::lib::activitypub_tag_manager::Target::Account(
                crate::app::lib::inline_renderer::account_ref(&account),
            ))
            .unwrap_or_default();
        if let Ok(value) =
            crate::app::controllers::concerns::account_controller_concern::link_headers(
                &web.routes,
                &webfinger_resource,
                &actor_link,
            )
            .parse()
        {
            response
                .headers_mut()
                .insert(axum::http::header::LINK, value);
        }
        crate::app::controllers::concerns::web_app_controller_concern::vary_by_signature(
            &mut response,
            signed_vary,
        );
        if !signed_in {
            response.headers_mut().insert(
                axum::http::header::CACHE_CONTROL,
                HeaderValue::from_static(
                    "max-age=15, public, stale-while-revalidate=30, stale-if-error=3600",
                ),
            );
        }
        Ok(response)
    }
    .await;
    web.respond(result)
}

pub fn permanent_redirect_with_vary(path: &str) -> Response {
    let mut response = permanent_redirect(path);
    response.headers_mut().insert(
        axum::http::header::VARY,
        HeaderValue::from_static("Origin, Accept"),
    );
    response
}

pub fn permanent_redirect(path: &str) -> Response {
    let mut response = StatusCode::MOVED_PERMANENTLY.into_response();
    if let Ok(value) = HeaderValue::from_str(path) {
        response
            .headers_mut()
            .insert(axum::http::header::LOCATION, value);
    }
    response
}

pub async fn begin_public_web_app(
    state: &AppState,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: &HeaderMap,
    uri: &axum::http::Uri,
    json: bool,
) -> Result<Web, crate::app::controllers::application_controller::Halted> {
    let limited = crate::config::MastodonConfig::resolve(&state.env, state.rails_env())
        .limited_federation_mode;
    let peer = peer.map(|Extension(ConnectInfo(peer))| peer);
    let guards = Guards {
        check_self_destruct: true,
        require_functional: limited,
        update_user_sign_in: true,
        store_referrer: false,
    };
    let mut web = if json {
        crate::app::controllers::application_controller::begin_web_json(
            state, peer, headers, guards,
        )
        .await?
    } else {
        begin_web(state, peer, headers, guards).await?
    };
    if limited && web.current.is_none() {
        let path = web.routes.new_user_session_path();
        return Err(web.redirect_to(&path).into());
    }
    match prepare_web_app(state, &mut web, headers, uri, false).await {
        Ok(Some(response)) => return Err(response.into()),
        Ok(None) => {}
        Err(error) => return Err(web.halt(error).into()),
    }
    Ok(web)
}

pub async fn finish_public_shell(
    state: &AppState,
    web: &mut Web,
    uri: &axum::http::Uri,
    page_title: &str,
    url: &str,
    extra_header_tags: &str,
    description: &str,
) -> Response {
    let locale = web.locale();
    let signed_in = web.current.is_some();
    let authorized_fetch_mode = match state.authorized_fetch_mode().await {
        Ok(value) => value,
        Err(error) => return web.halt(error),
    };
    let mut response = render_public_shell_with_web(
        state,
        web,
        &locale,
        &WebAppPage {
            page_title: Some(page_title),
            path: uri.path(),
            url,
            extra_header_tags,
            description: (!description.is_empty()).then_some(description),
            custom_og_tags: None,
        },
    )
    .await;
    response = apply_web_app_headers(state, web, response).await;
    if !signed_in {
        let value = "max-age=15, public, stale-while-revalidate=30, stale-if-error=3600";
        if let Ok(value) = HeaderValue::from_str(value) {
            response
                .headers_mut()
                .insert(axum::http::header::CACHE_CONTROL, value);
        }
    }
    crate::app::controllers::concerns::web_app_controller_concern::vary_by_signature(
        &mut response,
        authorized_fetch_mode,
    );
    response
}

pub async fn render_public_shell_with_web(
    state: &AppState,
    web: &mut Web,
    locale: &str,
    page: &WebAppPage<'_>,
) -> Response {
    let rendered = match web_app_page::render(state, web, locale, page).await {
        Ok(rendered) => rendered,
        Err(error) => return web.halt(error),
    };
    web.finish(rendered.into_response())
}

pub async fn home(
    state: State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    uri: OriginalUri,
) -> Response {
    show(state, peer, headers, uri, Kind::Home).await
}

pub async fn about(
    state: State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    uri: OriginalUri,
) -> Response {
    show(state, peer, headers, uri, Kind::About).await
}

pub async fn directory(
    state: State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    uri: OriginalUri,
) -> Response {
    show(state, peer, headers, uri, Kind::Directory).await
}

pub async fn privacy(
    state: State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    uri: OriginalUri,
) -> Response {
    show(state, peer, headers, uri, Kind::Privacy).await
}

pub async fn terms_of_service(
    state: State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    uri: OriginalUri,
) -> Response {
    show(state, peer, headers, uri, Kind::TermsOfService).await
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Home,
    Directory,
    About,
    Privacy,
    TermsOfService,
}

impl Kind {
    pub fn page_title_key(self) -> Option<&'static str> {
        match self {
            Self::Home | Self::Directory => None,
            Self::About => Some("about.title"),
            Self::Privacy => Some("privacy_policy.title"),
            Self::TermsOfService => Some("terms_of_service.title"),
        }
    }

    pub fn skips_tos_interstitial(self) -> bool {
        matches!(self, Self::TermsOfService)
    }
}

async fn show(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    OriginalUri(uri): OriginalUri,
    kind: Kind,
) -> Response {
    let mut web = match begin_web(
        &state,
        peer.map(|Extension(ConnectInfo(peer))| peer),
        &headers,
        Guards {
            check_self_destruct: true,
            require_functional: matches!(kind, Kind::Home | Kind::Directory),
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
        let path = uri.path().to_owned();
        let fullpath = uri
            .path_and_query()
            .map(|value| value.as_str().to_owned())
            .unwrap_or_else(|| path.clone());

        if let Some(response) = prepare_web_app(
            &state,
            &mut web,
            &headers,
            &uri,
            kind.skips_tos_interstitial(),
        )
        .await?
        {
            return Ok(response);
        }
        // `DirectoryController#require_enabled!`
        if kind == Kind::Directory {
            let mut redis = state.redis.clone();
            if !state
                .runtime
                .settings
                .read_bool(state.reading(), &mut redis, "profile_directory")
                .await?
            {
                return Err(AppError::NotFound);
            }
        }
        let rendered = render(&state, &mut web, kind, &path, &fullpath).await?;
        Ok(finish(&state, &mut web, rendered).await)
    }
    .await;
    web.respond(result)
}

pub async fn prepare_web_app(
    state: &AppState,
    web: &mut Web,
    headers: &HeaderMap,
    uri: &axum::http::Uri,
    skip_tos_interstitial: bool,
) -> AppResult<Option<Response>> {
    let fullpath = uri
        .path_and_query()
        .map(|value| value.as_str())
        .unwrap_or_else(|| uri.path());
    if let Some(response) = redirect_unauthenticated(state, web, fullpath, headers).await? {
        return Ok(Some(response));
    }
    if skip_tos_interstitial {
        clear_redirect_interstitial(state, web).await?;
        Ok(None)
    } else {
        tos_interstitial(state, web).await
    }
}

async fn redirect_unauthenticated(
    state: &AppState,
    web: &mut Web,
    fullpath: &str,
    headers: &HeaderMap,
) -> AppResult<Option<Response>> {
    let signed_in = web.current.is_some();
    let moved = match web.current.as_ref() {
        Some(current) => {
            sqlx::query_scalar::<_, bool>(
                "SELECT moved_to_account_id IS NOT NULL FROM accounts WHERE id = $1",
            )
            .bind(current.user.account_id)
            .fetch_one(state.reading())
            .await?
        }
        None => false,
    };

    let hosts = state.hosts();
    let routes = crate::config::Routes::from_hosts(&hosts);
    let records = crate::app::lib::permalink_redirector::PgRecords {
        pool: state.reading(),
        tag_manager: &state.runtime.renderer.tag_manager,
        routes: &routes,
    };
    let format = crate::support::action_dispatch::mime::respond_to(
        &crate::support::action_dispatch::mime::Negotiation::from_headers(
            headers,
            fullpath.split('?').next().unwrap_or(fullpath),
            None,
        ),
        &[
            crate::support::action_dispatch::mime::html(),
            crate::support::action_dispatch::mime::json(),
        ],
    );
    let wants_json = format.map(|format| format.symbol.as_deref() == Some("json"));
    let redirect =
        concern::permalink_redirect(fullpath, &records, signed_in, moved, wants_json).await?;

    let Some(redirect) = redirect else {
        return Ok(None);
    };
    let path = match redirect {
        concern::PermalinkRedirect::Html(path) | concern::PermalinkRedirect::Json(path) => path,
    };

    let mut response = web.redirect_to(&path);
    if let Some(value) = concern::permalink_cache_control(signed_in, true) {
        if let Ok(value) = HeaderValue::from_str(&value) {
            response.headers_mut().insert("cache-control", value);
        }
    }
    Ok(Some(response))
}

async fn clear_redirect_interstitial(state: &AppState, web: &Web) -> AppResult<()> {
    let Some(current) = web.current.as_ref() else {
        return Ok(());
    };
    sqlx::query(
        "UPDATE users SET require_tos_interstitial = FALSE, updated_at = now() WHERE id = $1",
    )
    .bind(current.user.id)
    .execute(state.writing())
    .await?;
    Ok(())
}

async fn tos_interstitial(state: &AppState, web: &mut Web) -> AppResult<Option<Response>> {
    let Some(current) = web.current.clone() else {
        return Ok(None);
    };
    let required: bool =
        sqlx::query_scalar("SELECT require_tos_interstitial FROM users WHERE id = $1")
            .bind(current.user.id)
            .fetch_one(state.reading())
            .await?;
    if !required {
        return Ok(None);
    }

    let terms = crate::models::terms_of_service::TermsOfService::published(state.reading())
        .await?
        .into_iter()
        .next();
    let Some(terms) = terms else {
        sqlx::query(
            "UPDATE users SET require_tos_interstitial = FALSE, updated_at = now() WHERE id = $1",
        )
        .bind(current.user.id)
        .execute(state.writing())
        .await?;
        return Ok(None);
    };

    let locale = web.locale();
    let hosts = state.hosts();
    let today = chrono::Utc::now().date_naive();
    let effective = terms.usable_effective_date(today);
    let formatted = crate::vendor::ruby_datetime::localized_date(effective, &locale);
    let iso = effective.to_string();

    let body = interstitial::render(&interstitial::Show {
        locale: &locale,
        domain: &hosts.local_domain,
        // `usable_effective_date.past?` is false for today.
        effective_date: (effective >= today).then_some(interstitial::EffectiveDate {
            iso: &iso,
            localized: &formatted,
        }),
        terms_of_service_path: TERMS_OF_SERVICE_PATH,
    });

    let flashes = crate::app::views::application::flashes::render(
        &web.flash
            .iter()
            .map(|(key, value)| (key.to_owned(), value.clone()))
            .collect(),
    );
    let token = web.csrf_token();
    let user = Some(page::UserChrome::load(state.reading(), current.user.id).await?);

    let rendered = page::render_auth(
        state,
        &page::Request {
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
        &page::AuthPage {
            page_title: None,
            body: &body,
            flashes: &flashes,
            within_authorization_flow: web.within_authorization_flow(),
            open_graph: None,
        },
    )
    .await?;

    Ok(Some(html(web, rendered)))
}

pub const TERMS_OF_SERVICE_PATH: &str = "/terms-of-service";

async fn render(
    state: &AppState,
    web: &mut Web,
    kind: Kind,
    path: &str,
    fullpath: &str,
) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let hosts = state.hosts();
    let routes = crate::config::Routes::from_hosts(&hosts);

    let extra = if kind == Kind::Directory || (kind == Kind::Home && path != "/") {
        NOINDEX_META.to_owned()
    } else {
        String::new()
    };

    let page_title = kind.page_title_key().map(|key| {
        format!(
            "{}\n",
            crate::vendor::action_view::escape_once_html(t(&locale, key))
        )
    });

    web_app_page::render(
        state,
        web,
        &locale,
        &WebAppPage {
            page_title: page_title.as_deref(),
            path,
            url: &format!("{}{fullpath}", routes.base()),
            extra_header_tags: &extra,
            description: None,
            custom_og_tags: None,
        },
    )
    .await
}

fn html(web: &mut Web, rendered: page::Rendered) -> Response {
    web.finish(rendered.into_response())
}

pub async fn apply_web_app_headers(
    state: &AppState,
    web: &mut Web,
    mut response: Response,
) -> Response {
    let allow_referrer_origin = {
        let mut redis = state.redis.clone();
        match state
            .runtime
            .settings
            .read_bool(state.reading(), &mut redis, "allow_referrer_origin")
            .await
        {
            Ok(value) => value,
            Err(error) => return web.halt(error),
        }
    };

    if !response.headers().contains_key(axum::http::header::VARY) {
        concern::vary_by(&mut response);
    }
    concern::set_referer_header(&mut response, allow_referrer_origin);
    response
}

async fn finish(state: &AppState, web: &mut Web, rendered: page::Rendered) -> Response {
    let signed_in = web.current.is_some();
    let response = html(web, rendered);
    let mut response = apply_web_app_headers(state, web, response).await;
    if let Some(value) = concern::permalink_cache_control(signed_in, false) {
        if let Ok(value) = HeaderValue::from_str(&value) {
            response.headers_mut().insert("cache-control", value);
        }
    }
    response
}
