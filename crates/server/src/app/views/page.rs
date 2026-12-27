use crate::vendor::ruby_string::is_blank;
use std::path::Path;
use std::sync::{Arc, LazyLock};

use indexmap::IndexMap;

use crate::app::controllers::concerns::request_target;
use crate::app::helpers::{application_helper, branding_helper, routing_helper, theme_helper};
use crate::app::lib::inline_script_manager::InlineScriptManager;
use crate::app::lib::themes::Themes;
use crate::app::presenters::instance_presenter;
use crate::app::views::layouts::application::{Layout, MASK_ICON};
use crate::config::env::RailsEnv;
use crate::config::propshaft::Assets;
use crate::config::{Hosts, Routes};
use crate::error::AppResult;
use crate::models::site_upload::{self, SiteUpload};
use crate::vendor::vite_rails::{Runtime as ViteRailsRuntime, StylesheetKind, TagOptions};
use crate::vendor::vite_ruby::EntryType;

pub const THEME_SELECTION: &str = "theme-selection.js";
pub const INERT_STYLESHEET: &str = "styles/entrypoints/inert.scss";
pub const COMMON_ENTRYPOINT: &str = "common.ts";
pub const CROSSORIGIN: &str = "anonymous";

/// `crossorigin: 'anonymous'`, as the layouts pass it: built once, not per page.
static ANONYMOUS: LazyLock<TagOptions> = LazyLock::new(|| TagOptions {
    crossorigin: Some(CROSSORIGIN.to_owned()),
    ..TagOptions::default()
});

/// `media: 'all', id: 'inert-style', crossorigin: 'anonymous'`.
static INERT: LazyLock<TagOptions> = LazyLock::new(|| TagOptions {
    media: Some("all".to_owned()),
    crossorigin: Some(CROSSORIGIN.to_owned()),
    extra: vec![(
        "id".to_owned(),
        crate::vendor::action_view::AttrValue::str("inert-style"),
    )],
    ..TagOptions::default()
});

pub struct WebRuntime {
    pub assets: Assets,
    pub inline_scripts: InlineScriptManager,
    pub privacy_policy: String,
    pub terms_of_service_template: String,
    pub themes: Themes,
    pub rails_root: std::path::PathBuf,
    pub discovered_sso_host: Option<String>,
    content_security_policy: std::sync::OnceLock<crate::config::content_security_policy::Policy>,
}

impl WebRuntime {
    pub fn resolve(rails_root: &Path) -> Self {
        Self::try_resolve(rails_root).unwrap()
    }

    pub fn try_resolve(rails_root: &Path) -> std::io::Result<Self> {
        let templates = rails_root.join("config/templates");
        let inline_scripts = InlineScriptManager::new();
        let _ = inline_scripts.file(THEME_SELECTION);
        Ok(Self {
            rails_root: rails_root.to_path_buf(),
            assets: Assets::resolve(rails_root),
            inline_scripts,
            privacy_policy: std::fs::read_to_string(templates.join("privacy-policy.md"))?,
            terms_of_service_template: std::fs::read_to_string(
                templates.join("terms-of-service.md"),
            )?,
            themes: Themes::load(rails_root.join("config/themes.yml"))
                .map_err(std::io::Error::other)?,
            discovered_sso_host: None,
            content_security_policy: std::sync::OnceLock::new(),
        })
    }
}

#[derive(Debug, Clone, Default)]
pub struct UserChrome {
    pub theme: Option<String>,
    pub theme_color: Option<String>,
    pub color_scheme: Option<String>,
    pub contrast: Option<String>,
    pub system_font_ui: Option<bool>,
    pub system_scrollbars_ui: Option<bool>,
    pub reduce_motion: Option<bool>,
}

impl UserChrome {
    /// The signed-in user's chrome, if anyone is signed in.
    pub async fn for_web(
        state: &crate::AppState,
        web: &crate::app::controllers::application_controller::Web,
    ) -> AppResult<Option<Self>> {
        match web.current.as_ref() {
            Some(current) => Ok(Some(Self::load(state.reading(), current.user.id).await?)),
            None => Ok(None),
        }
    }

    pub async fn load(pool: &sqlx::PgPool, user_id: i64) -> AppResult<Self> {
        use crate::models::user_settings::UserSettings;

        let settings = UserSettings::load_for_user(pool, user_id)
            .await
            .map_err(|error| crate::error::AppError::Internal(error.to_string()))?;
        let string = |key: &str| {
            settings
                .get(key)
                .ok()
                .and_then(|value| value.as_str().map(str::to_owned))
        };
        let boolean = |key: &str| settings.get(key).ok().and_then(|value| value.as_bool());
        // `User::HasSettings`: `setting_theme` and the `web.` settings behind the others.
        Ok(Self {
            theme: string("theme"),
            theme_color: string("web.theme_color"),
            color_scheme: string("web.color_scheme"),
            contrast: string("web.contrast"),
            system_font_ui: boolean("web.use_system_font"),
            system_scrollbars_ui: boolean("web.use_system_scrollbars"),
            reduce_motion: boolean("web.reduce_motion"),
        })
    }
}

pub struct Request<'a> {
    pub locale: &'a str,
    pub user: Option<&'a UserChrome>,
    pub csrf_token: Option<&'a str>,
    pub skip_csrf_meta_tags: bool,
    pub force_color_scheme: Option<&'a str>,
    pub html_classes: Option<&'a str>,
    pub host: &'a str,
    pub web_app: bool,
    /// Rendered by an `Admin::BaseController`, whose policy adds `admin_media_hosts`.
    pub admin: bool,
}

impl<'a> Request<'a> {
    /// A page outside the web app and admin, with its CSRF meta tags.
    pub fn new(
        locale: &'a str,
        user: Option<&'a UserChrome>,
        csrf_token: &'a str,
        host: &'a str,
    ) -> Self {
        Self {
            locale,
            user,
            csrf_token: Some(csrf_token),
            skip_csrf_meta_tags: false,
            force_color_scheme: None,
            html_classes: None,
            host,
            web_app: false,
            admin: false,
        }
    }
}

pub struct Page<'a> {
    pub page_title: Option<&'a str>,
    pub body_classes: Option<&'a str>,
    pub header_tags: Option<&'a str>,
    pub content: &'a str,
}

pub struct Chrome<'a> {
    pub assets: &'a Assets,
    pub html_attributes: IndexMap<&'static str, String>,
    pub cdn_host: Option<String>,
    pub storage_host: Option<String>,
    pub favicons: Vec<(u32, String)>,
    pub apple_icons: Vec<(u32, String)>,
    pub mask_icon: Option<String>,
    pub manifest_path: String,
    pub javascript_inline_tag: String,
    pub theme_color_tags: String,
    pub site_title: String,
    pub theme_style_tags: Arc<str>,
    pub vite_polyfills_tag: Option<Arc<str>>,
    pub vite_inert_stylesheet: Arc<str>,
    pub vite_common_tag: Arc<str>,
    pub vite_preload_locale: Arc<str>,
    pub csrf_meta_tags: Option<String>,
    pub csp_nonce: String,
    pub custom_stylesheet: Option<String>,
    pub content_security_policy: String,
}

pub fn csrf_meta_tags(token: &str) -> String {
    use crate::vendor::action_view::{void, AttrValue};

    format!(
        "{}\n{}",
        void(
            "meta",
            &[
                ("name".to_owned(), AttrValue::str("csrf-param")),
                (
                    "content".to_owned(),
                    AttrValue::str(crate::vendor::request_forgery_protection::PARAMETER_NAME)
                ),
            ],
        ),
        void(
            "meta",
            &[
                ("name".to_owned(), AttrValue::str("csrf-token")),
                ("content".to_owned(), AttrValue::str(token)),
            ],
        )
    )
}

pub async fn chrome<'a>(
    state: &'a crate::AppState,
    request: &Request<'_>,
) -> AppResult<Chrome<'a>> {
    let rails_env = state.rails_env();
    let hosts = state.hosts();
    let routes = Routes::from_hosts(&hosts);
    let assets = &state.runtime.renderer.ctx.assets;
    let vite = ViteRailsRuntime {
        config: &state.vite.config,
        manifest: &state.vite.manifest,
        assets,
        secure: request_target::secure(),
    };
    let settings = &state.runtime.settings;
    let pool = state.reading();

    let user_theme = request.user.and_then(|user| user.theme.as_deref());
    let (theme, site_theme_color, favicon, app_icon, site_title, custom_stylesheet) = tokio::try_join!(
        async {
            let mut redis = state.redis.clone();
            theme_helper::current_theme(
                pool,
                &mut redis,
                settings,
                state.web.themes.names(),
                user_theme,
            )
            .await
        },
        async {
            let mut redis = state.redis.clone();
            settings.read(pool, &mut redis, "theme_color").await
        },
        async {
            let mut redis = state.redis.clone();
            instance_presenter::favicon(pool, &mut redis).await
        },
        async {
            let mut redis = state.redis.clone();
            instance_presenter::app_icon(pool, &mut redis).await
        },
        async {
            let mut redis = state.redis.clone();
            instance_presenter::title(pool, &mut redis, settings).await
        },
        async {
            let mut redis = state.redis.clone();
            theme_helper::custom_stylesheet(pool, &mut redis, settings, &routes).await
        },
    )?;

    let color_scheme =
        theme_helper::color_scheme(request.user.and_then(|user| user.color_scheme.as_deref()))
            .to_owned();
    let page_color_scheme = theme_helper::page_color_scheme(
        request.force_color_scheme,
        request.user.and_then(|user| user.color_scheme.as_deref()),
    )
    .to_owned();
    let contrast =
        theme_helper::contrast(request.user.and_then(|user| user.contrast.as_deref())).to_owned();

    let html_classes = application_helper::html_classes(
        request.html_classes,
        request.user.and_then(|user| user.system_font_ui),
        request.user.and_then(|user| user.system_scrollbars_ui),
        request.user.and_then(|user| user.reduce_motion),
        request.locale,
    );

    let icon_href = |upload: Option<&SiteUpload>, size: u32, fallback: &str| -> String {
        upload
            .map(|upload| {
                upload.file_url(&state.runtime.renderer.paperclip, Some(&size.to_string()))
            })
            .filter(|url| !url.is_empty())
            .unwrap_or_else(|| {
                routing_helper::frontend_asset_path(
                    fallback,
                    None,
                    &state.vite.config,
                    &state.vite.manifest,
                    assets,
                )
                .unwrap_or_default()
            })
    };

    let favicons = site_upload::FAVICON_SIZES
        .iter()
        .map(|size| {
            (
                *size,
                icon_href(
                    favicon.as_ref(),
                    *size,
                    &format!("icons/favicon-{size}x{size}.png"),
                ),
            )
        })
        .collect();

    let apple_icons = site_upload::APPLE_ICON_SIZES
        .iter()
        .map(|size| {
            (
                *size,
                icon_href(
                    app_icon.as_ref(),
                    *size,
                    &format!("icons/apple-touch-icon-{size}x{size}.png"),
                ),
            )
        })
        .collect();

    let mask_icon = app_icon.is_none().then(|| {
        routing_helper::frontend_asset_path(
            MASK_ICON,
            None,
            &state.vite.config,
            &state.vite.manifest,
            assets,
        )
        .unwrap_or_default()
    });

    let mut policy = base_policy(state, rails_env, &hosts, request);
    let mut script_policy = theme_helper::ScriptPolicy {
        script_src: policy.get(SCRIPT_SRC).cloned().unwrap_or_default(),
    };
    let inherited = script_policy.script_src.len();
    let javascript_inline_tag = theme_helper::javascript_inline_tag(
        &state.web.inline_scripts,
        THEME_SELECTION,
        &mut script_policy,
    )
    .map_err(|error| crate::error::AppError::Internal(error.to_string()))?;
    if script_policy.script_src.len() != inherited {
        policy.take(SCRIPT_SRC);
        let script_src: Vec<&str> = script_policy
            .script_src
            .iter()
            .map(String::as_str)
            .collect();
        policy.set(SCRIPT_SRC, &script_src);
    }

    let csp_nonce = crate::config::content_security_policy::nonce();
    let content_security_policy = policy.build(
        Some(&csp_nonce),
        &crate::config::content_security_policy::NONCE_DIRECTIVES,
    );

    let theme_style_tags = theme_helper::theme_style_tags(&theme, &vite)
        .map_err(|error| crate::error::AppError::Internal(error.to_string()))?;

    let vite_inert_stylesheet = vite
        .vite_stylesheet_tag_of(&[INERT_STYLESHEET], StylesheetKind::Stylesheet, &INERT)
        .unwrap_or_default();

    let vite_common_tag = vite
        .vite_typescript_tag(&[COMMON_ENTRYPOINT], &ANONYMOUS)
        .unwrap_or_default();

    let vite_preload_locale = vite.vite_preload_file_tag(
        &format!("mastodon/locales/{}.json", request.locale),
        EntryType::Javascript,
        &TagOptions::default(),
    );

    Ok(Chrome {
        assets: &state.web.assets,
        html_attributes: application_helper::html_attributes(
            request.locale,
            &html_classes,
            &contrast,
            &page_color_scheme,
            theme_helper::theme_color(
                state.web.themes.available_theme_colors(&theme),
                request.user.and_then(|user| user.theme_color.as_deref()),
                site_theme_color.as_str(),
            ),
        ),
        cdn_host: application_helper::cdn_host(&state.env).map(str::to_owned),
        storage_host: application_helper::storage_host_present(&state.env)
            .then(|| application_helper::storage_host(&state.env)),
        favicons,
        apple_icons,
        mask_icon,
        manifest_path: routes.manifest_path(),
        javascript_inline_tag,
        theme_color_tags: theme_helper::theme_color_tags(&color_scheme).unwrap_or_default(),
        site_title: application_helper::title(&site_title, rails_env == RailsEnv::Production),
        theme_style_tags,
        vite_polyfills_tag: vite.vite_polyfills_tag(&TagOptions::default()),
        vite_inert_stylesheet,
        vite_common_tag,
        vite_preload_locale,
        csrf_meta_tags: (!request.skip_csrf_meta_tags)
            .then(|| request.csrf_token.map(csrf_meta_tags))
            .flatten(),
        csp_nonce,
        custom_stylesheet,
        content_security_policy,
    })
}

pub fn render(chrome: &Chrome<'_>, page: &Page<'_>) -> String {
    crate::app::views::layouts::application::render(&Layout {
        html_attributes: &chrome.html_attributes,
        cdn_host: chrome.cdn_host.as_deref(),
        storage_host: chrome.storage_host.as_deref(),
        favicons: &chrome.favicons,
        apple_icons: &chrome.apple_icons,
        mask_icon: chrome.mask_icon.as_deref(),
        manifest_path: &chrome.manifest_path,
        javascript_inline_tag: &chrome.javascript_inline_tag,
        theme_color_tags: &chrome.theme_color_tags,
        html_title: &application_helper::html_title(page.page_title, &chrome.site_title),
        theme_style_tags: &chrome.theme_style_tags,
        vite_polyfills_tag: chrome.vite_polyfills_tag.as_deref(),
        vite_inert_stylesheet: &chrome.vite_inert_stylesheet,
        vite_common_tag: &chrome.vite_common_tag,
        vite_preload_locale: &chrome.vite_preload_locale,
        csrf_meta_tags: chrome.csrf_meta_tags.as_deref(),
        csp_nonce: &chrome.csp_nonce,
        custom_stylesheet: chrome.custom_stylesheet.as_deref(),
        header_tags: page.header_tags,
        body_classes: &application_helper::body_classes(page.body_classes),
        content: page.content,
    })
}

pub const PUBLIC_ENTRYPOINT: &str = "public.tsx";

/// `vite_typescript_tag entrypoint, crossorigin: 'anonymous'`.
pub fn typescript_tag(state: &crate::AppState, entrypoint: &str) -> Arc<str> {
    typescript_tag_of(state, entrypoint, &ANONYMOUS)
}

/// `vite_typescript_tag entrypoint, crossorigin: 'anonymous', **extra`.
pub fn typescript_tag_with(
    state: &crate::AppState,
    entrypoint: &str,
    extra: Vec<(String, crate::vendor::action_view::AttrValue)>,
) -> Arc<str> {
    let options = TagOptions {
        extra,
        ..ANONYMOUS.clone()
    };
    typescript_tag_of(state, entrypoint, &options)
}

fn typescript_tag_of(state: &crate::AppState, entrypoint: &str, options: &TagOptions) -> Arc<str> {
    ViteRailsRuntime {
        config: &state.vite.config,
        manifest: &state.vite.manifest,
        assets: &state.runtime.renderer.ctx.assets,
        secure: request_target::secure(),
    }
    .vite_typescript_tag(&[entrypoint], options)
    .unwrap_or_default()
}

pub fn public_tag(state: &crate::AppState) -> Arc<str> {
    typescript_tag(state, PUBLIC_ENTRYPOINT)
}

pub struct AuthPage<'a> {
    pub page_title: Option<&'a str>,
    pub body: &'a str,
    pub flashes: &'a str,
    pub within_authorization_flow: bool,
    pub open_graph: Option<&'a OpenGraph<'a>>,
}

pub struct OpenGraph<'a> {
    pub url: &'a str,
    pub description: Option<&'a str>,
}

pub async fn og_tags(
    state: &crate::AppState,
    locale: &str,
    request: &OpenGraph<'_>,
) -> AppResult<String> {
    use crate::app::views::shared::og::{self, Og};

    let hosts = state.hosts();
    let assets = &state.runtime.renderer.ctx.assets;

    let mut redis = state.redis.clone();
    let settings = &state.runtime.settings;
    let site_title =
        crate::app::presenters::instance_presenter::title(state.reading(), &mut redis, settings)
            .await?;
    let configured_description = crate::app::presenters::instance_presenter::description(
        state.reading(),
        &mut redis,
        settings,
    )
    .await?;

    let description = match request.description {
        Some(description) => description.to_owned(),
        None if !is_blank(&configured_description) => configured_description,
        None => og::default_description(locale),
    };

    let thumbnail =
        crate::app::presenters::instance_presenter::thumbnail(state.reading(), &mut redis).await?;
    let fallback_image = crate::app::helpers::routing_helper::frontend_asset_path(
        og::DEFAULT_IMAGE,
        None,
        &state.vite.config,
        &state.vite.manifest,
        assets,
    )
    .unwrap_or_default();
    let routes = Routes::from_hosts(&hosts);
    let raw_image = match &thumbnail {
        Some(upload) => upload.file_url(&state.runtime.renderer.paperclip, Some("@1x")),
        None => fallback_image,
    };
    let image_url =
        crate::app::helpers::routing_helper::full_asset_url(&raw_image, assets, &routes)
            .unwrap_or(raw_image);
    let meta_dimension = |key: &str| {
        thumbnail
            .as_ref()
            .and_then(|upload| upload.meta.as_ref())
            .and_then(|meta| meta.get(key))
            .map(|value| match value {
                serde_json::Value::String(text) => text.clone(),
                other => other.to_string(),
            })
            .unwrap_or_default()
    };
    let (width, height) = match &thumbnail {
        Some(_) => (meta_dimension("width"), meta_dimension("height")),
        None => (og::DEFAULT_WIDTH.to_owned(), og::DEFAULT_HEIGHT.to_owned()),
    };

    Ok(og::render(&Og {
        locale,
        description: &description,
        site_hostname: &hosts.local_domain,
        url: request.url,
        title: &site_title,
        image_url: &image_url,
        image_width: &width,
        image_height: &height,
    }))
}

pub struct Rendered {
    pub body: String,
    pub content_security_policy: String,
}

impl Rendered {
    /// `content_security_policy { |p| p.form_action(false) }`: the page's forms may post, or
    /// redirect, anywhere.
    pub fn without_form_action(mut self) -> Self {
        self.content_security_policy = self
            .content_security_policy
            .split("; ")
            .filter(|directive| !directive.starts_with("form-action "))
            .collect::<Vec<_>>()
            .join("; ");
        self
    }

    /// Lets the page run one inline script, by adding the script's hash to `script-src`.
    /// Deviation: upstream's policy has no such source, so the browser blocks inline scripts
    /// such as Doorkeeper's `form_post` auto-submit. A `script-src` that allows
    /// `'unsafe-inline'` (development) is left alone, because a hash would switch that off.
    pub fn allowing_inline_script(mut self, script: &str) -> Self {
        let source = format!("'sha256-{}'", crate::vendor::sha256_base64(script));
        self.content_security_policy = self
            .content_security_policy
            .split("; ")
            .map(|directive| {
                let script_src = directive == "script-src" || directive.starts_with("script-src ");
                if script_src && !directive.split(' ').any(|token| token == "'unsafe-inline'") {
                    format!("{directive} {source}")
                } else {
                    directive.to_owned()
                }
            })
            .collect::<Vec<_>>()
            .join("; ");
        self
    }
}

impl axum::response::IntoResponse for Rendered {
    fn into_response(self) -> axum::response::Response {
        let mut response = axum::response::Html(self.body).into_response();
        if let Ok(value) = axum::http::HeaderValue::from_str(&self.content_security_policy) {
            response
                .headers_mut()
                .insert(crate::config::content_security_policy::HEADER, value);
        }
        response
    }
}

pub async fn render_auth(
    state: &crate::AppState,
    request: &Request<'_>,
    page: &AuthPage<'_>,
) -> AppResult<Rendered> {
    use crate::app::views::layouts::auth::{self, Auth};

    let chrome = chrome(state, request).await?;
    let content = auth::content(&Auth {
        root_path: &Routes::from_hosts(&state.hosts()).root_path(),
        logo_wordmark: &branding_helper::logo_as_symbol_wordmark(&state.web.assets),
        within_authorization_flow: page.within_authorization_flow,
        flashes: page.flashes,
        body: page.body,
    });
    let open_graph = match page.open_graph {
        Some(open_graph) => og_tags(state, request.locale, open_graph).await?,
        None => String::new(),
    };
    let header_tags = format!("{open_graph}{}", auth::header_tags(&public_tag(state)));
    let html_title = application_helper::html_title(page.page_title, &chrome.site_title);
    let body = auth::render(&crate::app::views::layouts::application::Layout {
        header_tags: Some(&header_tags),
        body_classes: "",
        content: &content,
        ..layout_from(&chrome, &html_title)
    });
    Ok(Rendered {
        body,
        content_security_policy: chrome.content_security_policy,
    })
}

pub struct ModalPage<'a> {
    pub page_title: Option<&'a str>,
    pub body: &'a str,
    pub account_header: Option<&'a crate::app::views::layouts::modal::AccountHeader<'a>>,
    pub mascot_url: &'a str,
}

pub async fn mascot_url(state: &crate::AppState) -> AppResult<String> {
    let hosts = state.hosts();
    let routes = Routes::from_hosts(&hosts);
    let assets = &state.runtime.renderer.ctx.assets;
    let mut redis = state.redis.clone();
    let mascot = instance_presenter::mascot(state.reading(), &mut redis).await?;
    let file_url = mascot
        .as_ref()
        .map(|upload| upload.file_url(&state.runtime.renderer.paperclip, None))
        .filter(|url| !url.is_empty());
    Ok(application_helper::mascot_url(
        file_url.as_deref(),
        &state.vite.config,
        &state.vite.manifest,
        assets,
        &routes,
    )
    .unwrap_or_default())
}

/// Kaminari's page link, `url_for(params.merge(page:))`: `path` with `params` and, past the
/// first page, `page`.
pub fn page_url(path: &str, mut params: Vec<(&str, Option<String>)>, page: i64) -> String {
    params.retain(|(key, _)| *key != "page");
    if page > 1 {
        params.push(("page", Some(page.to_string())));
    }
    crate::config::routes::with_query(path, &params)
}

/// The carried `params` in `page_url`'s form.
pub fn carry(params: &[(impl AsRef<str>, impl AsRef<str>)]) -> Vec<(&str, Option<String>)> {
    params
        .iter()
        .map(|(key, value)| (key.as_ref(), Some(value.as_ref().to_owned())))
        .collect()
}

pub fn paginate(
    state: &crate::AppState,
    locale: &str,
    current_page: i64,
    total_pages: i64,
    url_for: &dyn Fn(i64) -> String,
) -> String {
    crate::vendor::kaminari::render(
        &crate::vendor::kaminari::Options {
            prev_label: crate::app::views::views_i18n::t(locale, "pagination.prev"),
            next_label: crate::app::views::views_i18n::t(locale, "pagination.next"),
            truncate: crate::app::views::views_i18n::t(locale, "pagination.truncate_html"),
            ..crate::vendor::kaminari::Options::new(&state.web.assets, current_page, total_pages)
        },
        url_for,
    )
}

pub async fn render_modal(
    state: &crate::AppState,
    request: &Request<'_>,
    page: &ModalPage<'_>,
) -> AppResult<Rendered> {
    use crate::app::views::layouts::modal::{self, Modal};

    let chrome = chrome(state, request).await?;
    let content = modal::content(&Modal {
        locale: request.locale,
        assets: &state.web.assets,
        account_header: page.account_header,
        mascot_url: page.mascot_url,
        body: page.body,
    });
    let header_tags = modal::header_tags(&public_tag(state));
    let html_title = application_helper::html_title(page.page_title, &chrome.site_title);
    let body = modal::render(&crate::app::views::layouts::application::Layout {
        header_tags: Some(&header_tags),
        body_classes: modal::BODY_CLASSES,
        content: &content,
        ..layout_from(&chrome, &html_title)
    });
    Ok(Rendered {
        body,
        content_security_policy: chrome.content_security_policy,
    })
}

fn layout_from<'a>(chrome: &'a Chrome<'_>, html_title: &'a str) -> Layout<'a> {
    Layout {
        html_attributes: &chrome.html_attributes,
        cdn_host: chrome.cdn_host.as_deref(),
        storage_host: chrome.storage_host.as_deref(),
        favicons: &chrome.favicons,
        apple_icons: &chrome.apple_icons,
        mask_icon: chrome.mask_icon.as_deref(),
        manifest_path: &chrome.manifest_path,
        javascript_inline_tag: &chrome.javascript_inline_tag,
        theme_color_tags: &chrome.theme_color_tags,
        html_title,
        theme_style_tags: &chrome.theme_style_tags,
        vite_polyfills_tag: chrome.vite_polyfills_tag.as_deref(),
        vite_inert_stylesheet: &chrome.vite_inert_stylesheet,
        vite_common_tag: &chrome.vite_common_tag,
        vite_preload_locale: &chrome.vite_preload_locale,
        csrf_meta_tags: chrome.csrf_meta_tags.as_deref(),
        csp_nonce: &chrome.csp_nonce,
        custom_stylesheet: chrome.custom_stylesheet.as_deref(),
        header_tags: None,
        body_classes: "",
        content: "",
    }
}

pub const SCRIPT_SRC: &str = "script-src";
pub const FORM_ACTION: &str = "form-action";

fn base_policy(
    state: &crate::AppState,
    rails_env: RailsEnv,
    hosts: &Hosts,
    request: &Request<'_>,
) -> crate::config::content_security_policy::Policy {
    use crate::app::lib::content_security_policy::Config as CspConfig;
    use crate::config::content_security_policy as csp;

    let mut policy = state
        .web
        .content_security_policy
        .get_or_init(|| {
            csp::global(
                &CspConfig::from_env(&state.env, hosts, rails_env),
                state.web.discovered_sso_host.as_deref(),
                &hosts.streaming_api_base_url,
            )
        })
        .clone();

    if request.admin {
        let admin_media_hosts =
            CspConfig::from_env(&state.env, hosts, rails_env).admin_media_hosts();
        for directive in ["img-src", "media-src"] {
            let mut sources = policy.get(directive).cloned().unwrap_or_default();
            sources.extend(admin_media_hosts.iter().cloned());
            let sources: Vec<&str> = sources.iter().map(String::as_str).collect();
            policy.set(directive, &sources);
        }
    }

    if request.web_app {
        let auth = format!("https://{}/auth/auth/", request.host);
        match csp::sso_host_value(
            &CspConfig::from_env(&state.env, hosts, rails_env),
            state.web.discovered_sso_host.as_deref(),
        ) {
            Some(sso_host) => policy.set(FORM_ACTION, &[&sso_host, &auth]),
            None => policy.set(FORM_ACTION, &[csp::NONE]),
        }
    }

    policy
}
