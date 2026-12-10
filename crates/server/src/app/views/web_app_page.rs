use crate::app::controllers::application_controller::Web;
use crate::app::helpers::application_helper;
use crate::app::views::page;

use crate::app::views::shared::web_app::{self, WebApp};
use crate::app::views::views_i18n::t_with;
use crate::error::AppResult;
use crate::AppState;

pub const APPLICATION_ENTRYPOINT: &str = "application.ts";

pub const LOGO_ASSET: &str = "images/logo.svg";

pub const APPS_PATH: &str = "https://joinmastodon.org/apps";

pub struct WebAppPage<'a> {
    pub page_title: Option<&'a str>,
    pub path: &'a str,
    pub url: &'a str,
    pub extra_header_tags: &'a str,
    pub description: Option<&'a str>,
    pub custom_og_tags: Option<&'a str>,
}

pub async fn render(
    state: &AppState,
    web: &mut Web,
    locale: &str,
    request: &WebAppPage<'_>,
) -> AppResult<page::Rendered> {
    let signed_in = web.current.is_some();
    let hosts = state.hosts();
    let assets = &state.runtime.renderer.ctx.assets;

    let og_tags = page::og_tags(
        state,
        locale,
        &page::OpenGraph {
            url: request.url,
            description: request.description,
        },
    )
    .await?;

    let current = web.current.clone();
    let initial_state = match &current {
        Some(current) => {
            let initial = crate::app::views::initial_state::load(state, current, locale).await?;
            application_helper::render_initial_state_presenter(
                &initial.serializer,
                &initial.presenter,
                state.reading(),
                &state.runtime.config.software_update_url,
                &crate::support::version::gem_version_from_env(&state.env),
            )
            .await?
        }
        None => {
            let initial = crate::app::views::initial_state::load_anonymous(state, locale).await?;
            application_helper::render_initial_state_presenter(
                &initial.serializer,
                &initial.presenter,
                state.reading(),
                &state.runtime.config.software_update_url,
                &crate::support::version::gem_version_from_env(&state.env),
            )
            .await?
        }
    };

    let logo_path = crate::app::helpers::routing_helper::frontend_asset_path(
        LOGO_ASSET,
        None,
        &state.vite.config,
        &state.vite.manifest,
        assets,
    )
    .unwrap_or_default();

    let props = crate::app::helpers::home_helper::default_props(locale);
    let noscript = t_with(locale, "errors.noscript_html", &[("apps_path", APPS_PATH)]);

    let shell = WebApp {
        signed_in,
        path: request.path,
        application_server_key: crate::config::env::get(&state.env, "VAPID_PUBLIC_KEY")
            .unwrap_or_default(),
        initial_state: &initial_state,
        application_tag: &page::typescript_tag(state, APPLICATION_ENTRYPOINT),
        default_props: &props,
        logo_path: &logo_path,
        noscript: &noscript,
    };

    let selected_og_tags = request.custom_og_tags.unwrap_or(&og_tags);
    let header_tags = format!(
        "{}{}{}",
        request.extra_header_tags,
        selected_og_tags,
        web_app::header_tags(&shell)
    );
    let body = web_app::render(&shell);

    let csrf_token = web.csrf_token();
    let user = match &current {
        Some(current) => Some(page::UserChrome::load(state.reading(), current.user.id).await?),
        None => None,
    };
    let chrome = page::chrome(
        state,
        &page::Request {
            locale,
            user: user.as_ref(),
            csrf_token: Some(&csrf_token),
            skip_csrf_meta_tags:
                crate::app::controllers::concerns::web_app_controller_concern::skip_csrf_meta_tags(
                    &state.env, signed_in,
                ),
            force_color_scheme: None,
            html_classes: None,
            host: &hosts.web_domain,
            web_app: true,
            admin: false,
        },
    )
    .await?;

    Ok(page::Rendered {
        body: page::render(
            &chrome,
            &page::Page {
                page_title: request.page_title,
                body_classes: Some(web_app::BODY_CLASSES),
                header_tags: Some(&header_tags),
                content: &body,
            },
        ),
        content_security_policy: chrome.content_security_policy,
    })
}
