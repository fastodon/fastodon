use crate::vendor::ruby_string::is_blank;
use redis::aio::ConnectionManager;
use serde_json::Value;
use sqlx::PgPool;

use crate::app::lib::inline_script_manager::InlineScriptManager;
use crate::app::lib::themes::{DARK, LIGHT};
use crate::app::presenters::instance_presenter::Settings;
use crate::config::routes::Routes;
use crate::error::AppResult;
use crate::vendor::action_view::{self, AttrValue, Content};

pub const CUSTOM_CSS_DIGEST_KEY: &str = "setting_digest_custom_css";

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Inline(#[from] crate::app::lib::inline_script_manager::Error),
    #[error("asset lookup failed")]
    Asset,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScriptPolicy {
    pub script_src: Vec<String>,
}

pub fn javascript_inline_tag(
    manager: &InlineScriptManager,
    path: &str,
    policy: &mut ScriptPolicy,
) -> Result<String, Error> {
    let entry = manager.file(path)?;
    policy.script_src.push(format!("'sha256-{}'", entry.digest));
    Ok(action_view::content_tag(
        "script",
        Some(&Content::safe(entry.contents)),
        &[("type".to_owned(), AttrValue::str("text/javascript"))],
    ))
}

/// `theme_style_tags`.
pub fn theme_style_tags(
    theme: &str,
    vite: &crate::vendor::vite_rails::Runtime<'_>,
) -> Result<std::sync::Arc<str>, Error> {
    vite.vite_stylesheet_tag_of(
        &[&format!("themes/{theme}")],
        crate::vendor::vite_rails::StylesheetKind::Virtual,
        &crate::vendor::vite_rails::TagOptions {
            media: Some("all".to_owned()),
            crossorigin: Some("anonymous".to_owned()),
            ..crate::vendor::vite_rails::TagOptions::default()
        },
    )
    .map_err(|_| Error::Asset)
}

pub fn theme_color_tags(color_scheme: &str) -> Option<String> {
    let tag = |content: &str, media: Option<&str>| {
        let mut attributes = vec![
            ("name".to_owned(), AttrValue::str("theme-color")),
            ("content".to_owned(), AttrValue::str(content)),
        ];
        if let Some(media) = media {
            attributes.push(("media".to_owned(), AttrValue::str(media)));
        }
        action_view::void("meta", &attributes)
    };
    match color_scheme {
        "auto" => Some(format!(
            "{}{}",
            tag(DARK, Some("(prefers-color-scheme: dark)")),
            tag(LIGHT, Some("(prefers-color-scheme: light)"))
        )),
        "light" => Some(tag(LIGHT, None)),
        "dark" => Some(tag(DARK, None)),
        _ => None,
    }
}

fn digest(content: Option<&str>) -> Value {
    match content {
        Some(content) => Value::String(crate::vendor::hex::lower(&openssl::sha::sha256(
            content.as_bytes(),
        ))),
        None => Value::Null,
    }
}

pub fn active_custom_stylesheet(cached_digest: Option<&str>) -> Option<String> {
    cached_digest
        .filter(|value| !is_blank(value))
        .map(|value| format!("custom-{}", value.chars().take(8).collect::<String>()))
}

pub async fn custom_stylesheet(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    settings: &Settings,
    routes: &Routes,
) -> AppResult<Option<String>> {
    let custom_css = settings.read(pool, redis, "custom_css").await?;
    let computed = digest(custom_css.as_str());
    let cached =
        crate::config::cache::fetch(redis, CUSTOM_CSS_DIGEST_KEY, || async { Ok(computed) })
            .await?;
    let Some(active) = active_custom_stylesheet(cached.as_str()) else {
        return Ok(None);
    };
    let href = format!("{}{}.css", routes.base(), routes.custom_css_path(&active));
    Ok(Some(format!(
        "<link rel=\"stylesheet\" href=\"{}\" media=\"all\" />",
        action_view::escape_once_html(&href)
    )))
}

pub fn resolve_current_theme(
    available_themes: &[String],
    user_theme: Option<&str>,
    site_theme: Option<&str>,
) -> String {
    if let Some(theme) =
        user_theme.filter(|theme| available_themes.iter().any(|item| item == theme))
    {
        return theme.to_owned();
    }
    if let Some(theme) =
        site_theme.filter(|theme| available_themes.iter().any(|item| item == theme))
    {
        return theme.to_owned();
    }
    "default".to_owned()
}

pub async fn current_theme(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    settings: &Settings,
    available_themes: &[String],
    user_theme: Option<&str>,
) -> AppResult<String> {
    let site_theme = settings.read(pool, redis, "theme").await?;
    Ok(resolve_current_theme(
        available_themes,
        user_theme,
        site_theme.as_str(),
    ))
}

/// `ThemeHelper#theme_color`: the user's color, else the site's, else the theme's first,
/// each only if the theme offers it; none when the theme has no colors.
pub fn theme_color<'a>(
    available_colors: &'a [String],
    user_color: Option<&str>,
    site_color: Option<&str>,
) -> Option<&'a str> {
    let offered = |color: Option<&str>| {
        color.and_then(|color| {
            available_colors
                .iter()
                .find(|available| *available == color)
                .map(String::as_str)
        })
    };
    if available_colors.is_empty() {
        return None;
    }
    offered(user_color)
        .or_else(|| offered(site_color))
        .or_else(|| available_colors.first().map(String::as_str))
}

pub fn color_scheme(user_color_scheme: Option<&str>) -> &str {
    user_color_scheme.unwrap_or("auto")
}

pub fn contrast(user_contrast: Option<&str>) -> &str {
    user_contrast.unwrap_or("auto")
}

pub fn page_color_scheme<'a>(
    forced: Option<&'a str>,
    user_color_scheme: Option<&'a str>,
) -> &'a str {
    forced
        .filter(|value| !is_blank(value))
        .unwrap_or_else(|| color_scheme(user_color_scheme))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_color_prefers_an_offered_user_then_site_color() {
        let colors: Vec<String> = ["indigo", "lime", "pink"].map(str::to_owned).to_vec();
        assert_eq!(
            theme_color(&colors, Some("pink"), Some("lime")),
            Some("pink")
        );
        assert_eq!(
            theme_color(&colors, Some("teal"), Some("lime")),
            Some("lime")
        );
        assert_eq!(theme_color(&colors, None, Some("teal")), Some("indigo"));
        assert_eq!(theme_color(&[], Some("pink"), Some("lime")), None);
    }

    #[test]
    fn outputs_and_resolution_match_the_rails_helper() {
        assert_eq!(
            theme_color_tags("auto"),
            Some("<meta name=\"theme-color\" content=\"#181820\" media=\"(prefers-color-scheme: dark)\"><meta name=\"theme-color\" content=\"#ffffff\" media=\"(prefers-color-scheme: light)\">".to_owned())
        );
        assert_eq!(
            theme_color_tags("light"),
            Some("<meta name=\"theme-color\" content=\"#ffffff\">".to_owned())
        );
        assert_eq!(theme_color_tags("unknown"), None);
        let names = vec!["default".to_owned(), "contrast".to_owned()];
        assert_eq!(
            resolve_current_theme(&names, Some("contrast"), Some("default")),
            "contrast"
        );
        assert_eq!(
            resolve_current_theme(&names, Some("missing"), Some("contrast")),
            "contrast"
        );
        assert_eq!(
            resolve_current_theme(&names, None, Some("missing")),
            "default"
        );
        assert_eq!(color_scheme(None), "auto");
        assert_eq!(color_scheme(Some("")), "");
        assert_eq!(contrast(None), "auto");
        assert_eq!(page_color_scheme(Some("  "), Some("dark")), "dark");
        assert_eq!(page_color_scheme(Some("light"), Some("dark")), "light");
        assert_eq!(active_custom_stylesheet(None), None);
        assert_eq!(active_custom_stylesheet(Some("  ")), None);
        assert_eq!(
            active_custom_stylesheet(Some("1234567890")),
            Some("custom-12345678".to_owned())
        );

        let manager = InlineScriptManager::new();
        let mut policy = ScriptPolicy::default();
        let rendered = javascript_inline_tag(&manager, "theme-selection.js", &mut policy).unwrap();
        assert!(rendered.starts_with("<script type=\"text/javascript\">\n//<![CDATA[\n"));
        assert_eq!(policy.script_src.len(), 1);
        assert!(policy.script_src[0].starts_with("'sha256-"));

        let vite = crate::vendor::vite_ruby::Config {
            source_code_dir: "app".to_owned(),
            entrypoints_dir: "entrypoints".to_owned(),
            public_dir: "public".to_owned(),
            public_output_dir: "packs".to_owned(),
            root: "/srv/mastodon".to_owned(),
            asset_host: None,
            base: String::new(),
            mode: "production".to_owned(),
            auto_build: false,
            build_command: crate::vendor::vite_ruby::DEFAULT_BUILD_COMMAND.to_owned(),
        };
        let manifest = crate::vendor::vite_ruby::Manifest::load(
            &vite,
            &[
                r#"{"styles/application.scss":{"file":"assets/default-123.css","integrity":"sha384-theme","name":"themes/default","src":"styles/application.scss","isEntry":true}}"#,
            ],
        );
        let assets = crate::app::helpers::routing_helper::AssetConfig {
            asset_host: None,
            relative_url_root: None,
            use_s3: false,
            use_swift: false,
        };
        let runtime = |secure| crate::vendor::vite_rails::Runtime {
            config: &vite,
            manifest: &manifest,
            assets: &assets,
            secure,
        };
        assert_eq!(
            &*theme_style_tags("default", &runtime(false)).unwrap(),
            "<link rel=\"stylesheet\" crossorigin=\"anonymous\" href=\"/packs/assets/default-123.css\" media=\"all\" />"
        );
        assert_eq!(
            &*theme_style_tags("default", &runtime(true)).unwrap(),
            "<link rel=\"stylesheet\" crossorigin=\"anonymous\" href=\"/packs/assets/default-123.css\" integrity=\"sha384-theme\" media=\"all\" />"
        );
    }
}
