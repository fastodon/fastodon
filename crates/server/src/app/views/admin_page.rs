use crate::app::controllers::application_controller::Web;
use crate::app::helpers::{application_helper, branding_helper};
use crate::app::views::application::flashes;
use crate::app::views::layouts::admin;
use crate::app::views::page;
use crate::error::AppResult;
use crate::vendor::simple_navigation;
use crate::AppState;

pub struct AdminPage<'a> {
    pub page_title: &'a str,
    pub heading: Option<&'a str>,
    pub heading_actions: Option<&'a str>,
    pub body: &'a str,
    pub current_path: String,
}

/// `render` for a page without a heading or heading actions.
pub async fn render_plain(
    state: &AppState,
    web: &mut Web,
    locale: &str,
    page_title: &str,
    body: &str,
    current_path: impl Into<String>,
) -> AppResult<page::Rendered> {
    render(
        state,
        web,
        locale,
        &AdminPage {
            page_title,
            heading: None,
            heading_actions: None,
            body,
            current_path: current_path.into(),
        },
    )
    .await
}

pub async fn render(
    state: &AppState,
    web: &mut Web,
    locale: &str,
    page_data: &AdminPage<'_>,
) -> AppResult<page::Rendered> {
    let current = crate::app::controllers::admin::base_controller::current_user(web)?.clone();
    let routes = web.routes.clone();

    let runtime_version = crate::support::version::gem_version_from_env(&state.env);
    let initial = crate::app::views::initial_state::load(state, &current, locale).await?;
    let initial_state = application_helper::render_initial_state_presenter(
        &initial.serializer,
        &initial.presenter,
        state.reading(),
        &state.runtime.config.software_update_url,
        &runtime_version,
    )
    .await?;
    let branch = crate::models::software_deprecation::SoftwareDeprecation::current_branch(
        runtime_version.to_string_normalized(),
    );
    let deprecation =
        crate::models::software_deprecation::SoftwareDeprecation::current(state.reading(), &branch)
            .await?;
    let updates = crate::models::software_update::SoftwareUpdate::pending_to_a(
        state.reading(),
        &state.runtime.config.software_update_url,
        &runtime_version,
    )
    .await?;
    let privileges = |privilege| current.role.has(privilege, current.everyone_permissions);
    let navigation = simple_navigation::render(
        &crate::config::navigation::items(&crate::config::navigation::Context {
            locale,
            routes: &routes,
            assets: &state.web.assets,
            self_destruct: state.runtime.self_destruct,
            limited_federation_mode: state.runtime.config.limited_federation_mode,
            fasp_enabled: initial
                .serializer
                .features
                .iter()
                .any(|feature| feature == "fasp"),
            moderation_subscriptions_enabled: initial
                .serializer
                .features
                .iter()
                .any(|feature| feature == "moderation_subscriptions"),
            software_update_url_present:
                crate::models::software_update::SoftwareUpdate::check_enabled(
                    &state.runtime.config.software_update_url,
                ),
            software_update_pending: !updates.is_empty(),
            software_update_urgent_pending: updates.iter().any(|update| update.urgent),
            software_deprecation_unsupported: deprecation
                .is_some_and(|record| record.unsupported(chrono::Utc::now().date_naive())),
            user_functional: true,
            user_functional_or_moved: true,
            privileges: &privileges,
        }),
        &simple_navigation::Request::new(page_data.current_path.clone()),
    );

    let flash_html = flashes::render(&web.flash.to_map());

    let hosts = state.hosts();
    let assets = &state.runtime.renderer.ctx.assets;
    let logo = branding_helper::render_logo(&state.vite.config, &state.vite.manifest, assets)
        .unwrap_or_default();

    let content = admin::content(&admin::Admin {
        locale,
        root_path: &routes.root_path(),
        logo: &logo,
        logo_wordmark: &branding_helper::logo_as_symbol_wordmark(&state.web.assets),
        assets: &state.web.assets,
        navigation: &navigation,
        flashes: &flash_html,
        heading: page_data.heading,
        page_title: page_data.page_title,
        heading_actions: page_data.heading_actions,
        body: page_data.body,
    });

    let header_tags = admin::header_tags(&admin::HeaderTags {
        initial_state: &initial_state,
        public_tag: &page::public_tag(state),
        admin_tag: &page::typescript_tag(state, ADMIN_ENTRYPOINT),
    });

    let csrf_token = web.csrf_token();
    let chrome = page::chrome(
        state,
        &page::Request {
            locale,
            user: Some(&page::UserChrome::load(state.reading(), current.user.id).await?),
            csrf_token: Some(&csrf_token),
            skip_csrf_meta_tags: false,
            force_color_scheme: None,
            html_classes: None,
            host: &hosts.web_domain,
            // The admin layout's controllers (`Admin::BaseController`, `Settings::BaseController`)
            // keep the global `form-action 'self'`; only `WebAppControllerConcern` pages narrow it,
            // and with it here the browser refused every settings and admin form.
            web_app: false,
            admin: page_data.current_path.starts_with("/admin"),
        },
    )
    .await?;

    Ok(page::Rendered {
        body: page::render(
            &chrome,
            &page::Page {
                page_title: Some(page_data.page_title),
                body_classes: Some(admin::BODY_CLASSES),
                header_tags: Some(&header_tags),
                content: &content,
            },
        ),
        content_security_policy: chrome.content_security_policy,
    })
}

pub const ADMIN_ENTRYPOINT: &str = "admin.tsx";
