use crate::app::views::views_i18n::t;
use crate::vendor::action_view::escape_once_html;

pub const CODES: [u16; 9] = [400, 403, 404, 406, 410, 422, 429, 500, 503];

fn keys(code: u16) -> Option<(&'static str, &'static str)> {
    match code {
        400 => Some(("errors.400", "errors.400")),
        403 => Some(("errors.403", "errors.403")),
        404 => Some(("errors.404", "errors.404")),
        406 => Some(("errors.406", "errors.406")),
        410 => Some(("errors.410", "errors.410")),
        422 => Some(("errors.422.title", "errors.422.content")),
        429 => Some(("errors.429", "errors.429")),
        500 => Some(("errors.500.title", "errors.500.content")),
        503 => Some(("errors.503", "errors.503")),
        _ => None,
    }
}

fn captured(locale: &str, key: &str) -> String {
    format!("{}\n", escape_once_html(t(locale, key)))
}

pub fn page_title(locale: &str, code: u16) -> String {
    keys(code)
        .map(|(title, _)| captured(locale, title))
        .unwrap_or_default()
}

pub fn content(locale: &str, code: u16) -> String {
    keys(code)
        .map(|(_, body)| captured(locale, body))
        .unwrap_or_default()
}

pub const THEME_SELECTION: &str = "theme-selection.ts";
pub const ERROR_ENTRYPOINT: &str = "error.ts";

pub fn render(state: &crate::AppState, locale: &str, code: u16) -> String {
    render_with(
        &state.runtime.renderer.ctx.assets,
        &state.runtime.settings.defaults,
        &state.vite.config,
        &state.vite.manifest,
        crate::app::controllers::concerns::request_target::secure(),
        locale,
        code,
    )
}

pub async fn render_from_env(env: &crate::config::Env, locale: &str, code: u16) -> String {
    let rails_env = crate::config::env::RailsEnv::from_env(env);
    let defaults = crate::models::setting::defaults_from_env(env, rails_env)
        .unwrap_or(crate::vendor::psych::Value::Null);
    let rails_root = crate::config::paths::rails_root(env);
    let vite_config =
        crate::vendor::vite_ruby::Config::resolve(env, rails_env, &rails_root.to_string_lossy());
    let manifest = vite_config.load_manifest();
    let hosts = crate::config::Hosts::resolve(env, rails_env);
    let assets = crate::app::lib::inline_renderer::asset_config(env, rails_env, &hosts);
    // `ApplicationController.render` runs on the routes' default env, which is HTTPS as
    // `force_ssl` is: in production.
    let secure = rails_env.is_production();
    render_with(
        &assets,
        &defaults,
        &vite_config,
        &manifest,
        secure,
        locale,
        code,
    )
}

fn render_with(
    assets: &crate::app::helpers::routing_helper::AssetConfig,
    defaults: &crate::vendor::psych::Value,
    vite_config: &crate::vendor::vite_ruby::Config,
    vite_manifest: &crate::vendor::vite_ruby::Manifest,
    secure: bool,
    locale: &str,
    code: u16,
) -> String {
    use crate::app::helpers::theme_helper;
    use crate::app::views::layouts::error::{render as render_layout, Layout};
    use crate::app::views::page::CROSSORIGIN;
    use crate::vendor::action_view::AttrValue;
    use crate::vendor::vite_rails::{Runtime, TagOptions};

    let vite = Runtime {
        config: vite_config,
        manifest: vite_manifest,
        assets,
        secure,
    };

    let default = |key: &str| {
        defaults
            .get(key)
            .and_then(crate::vendor::psych::Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };

    let typescript = |name: &str, extra: Vec<(String, AttrValue)>| {
        vite.vite_typescript_tag(
            &[name],
            &TagOptions {
                crossorigin: Some(CROSSORIGIN.to_owned()),
                extra,
                ..TagOptions::default()
            },
        )
        .unwrap_or_default()
    };

    let theme_style_tags =
        theme_helper::theme_style_tags(&default("theme"), &vite).unwrap_or_default();

    let page_title = page_title(locale, code);
    let content = content(locale, code);
    render_layout(&Layout {
        locale,
        page_title: &page_title,
        site_title: &default("site_title"),
        vite_polyfills_tag: vite.vite_polyfills_tag(&TagOptions::default()).as_deref(),
        vite_theme_selection_tag: &typescript(
            THEME_SELECTION,
            vec![("blocking".to_owned(), AttrValue::str("render"))],
        ),
        theme_style_tags: &theme_style_tags,
        vite_error_tag: &typescript(ERROR_ENTRYPOINT, Vec::new()),
        content: &content,
    })
}

pub mod self_destruct;
