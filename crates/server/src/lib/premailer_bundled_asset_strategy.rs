use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use regex::Regex;

use crate::config::{Env, RailsEnv};
use crate::vendor::vite_ruby::{Config as ViteConfig, EntryType};

pub const MAILER_ENTRYPOINT: &str = "styles/entrypoints/mailer.scss";

#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    vite: ViteConfig,
    root: PathBuf,
    asset_host: Option<String>,
    /// What the CSS's root-relative `url()`s are resolved against: the CDN or the site.
    base_url: String,
}

#[derive(Debug)]
pub enum Error {
    Io(std::io::Error),
    Inline(css_inline::InlineError),
}

impl std::fmt::Display for Error {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(error) => error.fmt(formatter),
            Self::Inline(error) => error.fmt(formatter),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<css_inline::InlineError> for Error {
    fn from(error: css_inline::InlineError) -> Self {
        Self::Inline(error)
    }
}

impl Config {
    pub fn from_env(env: &Env) -> Self {
        let rails_env = RailsEnv::from_env(env);
        let root = crate::config::paths::rails_root(env);
        let asset_host = (!rails_env.is_test())
            .then(|| crate::config::env::presence(env, "CDN_HOST"))
            .flatten()
            .map(str::to_owned);
        let hosts = crate::config::Hosts::resolve(env, rails_env);
        let base_url = crate::app::lib::inline_renderer::asset_config(env, rails_env, &hosts)
            .asset_host(&crate::config::Routes::from_hosts(&hosts));
        Self {
            vite: ViteConfig::resolve(env, rails_env, &root.to_string_lossy()),
            root,
            asset_host,
            base_url,
        }
    }

    fn production_path(&self, url: &str, vite: &ViteConfig) -> PathBuf {
        let stripped = self
            .asset_host
            .as_deref()
            .and_then(|host| url.strip_prefix(host))
            .unwrap_or(url)
            .trim_start_matches('/');
        self.root.join(&vite.public_dir).join(stripped)
    }

    fn resolved_entrypoint_path(&self, vite: &ViteConfig) -> Option<PathBuf> {
        let manifest = vite.load_manifest();
        let file = manifest
            .path_for(vite, MAILER_ENTRYPOINT, Some(EntryType::Stylesheet))
            .ok()?;
        Some(
            self.root
                .join(&vite.public_dir)
                .join(file.trim_start_matches('/')),
        )
    }
}

pub fn load(config: &Config, url: &str) -> Result<Option<String>, Error> {
    let vite = &config.vite;
    type Key = (PathBuf, Option<String>, String);
    static CACHE: OnceLock<Mutex<HashMap<Key, Option<String>>>> = OnceLock::new();
    let key = (
        config.root.clone(),
        config.asset_host.clone(),
        url.to_owned(),
    );
    if let Some(css) = CACHE
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(&key)
    {
        return Ok(css.clone());
    }
    let path = config.production_path(url, vite);
    let path = if path.exists() {
        Some(path)
    } else if url.ends_with(MAILER_ENTRYPOINT) {
        config.resolved_entrypoint_path(vite)
    } else {
        None
    };
    let css = match path.filter(|path| path.exists()) {
        Some(path) => Some(std::fs::read_to_string(path)?),
        None => None,
    };
    CACHE
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .insert(key, css.clone());
    Ok(css)
}

fn attribute(tag: &str, name: &'static str) -> Option<String> {
    static CACHE: OnceLock<Mutex<HashMap<&'static str, Regex>>> = OnceLock::new();
    let pattern = CACHE
        .get_or_init(Default::default)
        .lock()
        .expect("regex cache")
        .entry(name)
        .or_insert_with(|| {
            Regex::new(&format!(
                r#"(?i)\b{}\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+))"#,
                regex::escape(name)
            ))
            .expect("attribute pattern compiles")
        })
        .clone();
    let captures = pattern.captures(tag)?;
    captures
        .get(1)
        .or_else(|| captures.get(2))
        .or_else(|| captures.get(3))
        .map(|value| value.as_str().to_owned())
}

fn linked_css(config: &Config, html: &str) -> Result<Option<(String, String)>, Error> {
    static LINKS: OnceLock<Regex> = OnceLock::new();
    let links = LINKS.get_or_init(|| Regex::new(r"(?is)<link\b[^>]*>").unwrap());
    let mut document = String::with_capacity(html.len());
    let mut css = String::new();
    let mut offset = 0;
    for found in links.find_iter(html) {
        document.push_str(&html[offset..found.start()]);
        let tag = found.as_str();
        let stylesheet = attribute(tag, "rel").is_some_and(|value| {
            value
                .split_ascii_whitespace()
                .any(|part| part.eq_ignore_ascii_case("stylesheet"))
        });
        let ignored = attribute(tag, "data-premailer")
            .is_some_and(|value| value.eq_ignore_ascii_case("ignore"));
        if stylesheet && !ignored {
            let Some(href) = attribute(tag, "href") else {
                return Ok(None);
            };
            let Some(loaded) = load(config, &href)? else {
                return Ok(None);
            };
            if !css.is_empty() {
                css.push('\n');
            }
            css.push_str(&loaded);
        } else {
            document.push_str(tag);
        }
        offset = found.end();
    }
    document.push_str(&html[offset..]);
    Ok(Some((document, css)))
}

fn remove_ids(html: &str) -> String {
    use sha2::{Digest, Sha256};

    static ANCHORS: OnceLock<Regex> = OnceLock::new();
    let anchors = ANCHORS.get_or_init(|| Regex::new(r##"(?i)\bhref="#([^"]*)""##).unwrap());
    let targets: std::collections::HashSet<String> = anchors
        .captures_iter(html)
        .filter_map(|captures| captures.get(1).map(|value| value.as_str().to_owned()))
        .collect();
    let html = anchors
        .replace_all(html, |captures: &regex::Captures<'_>| {
            let hash = crate::vendor::hex::lower(&Sha256::digest(captures[1].as_bytes()));
            format!("href=\"#{hash}\"")
        })
        .into_owned();
    static IDS: OnceLock<Regex> = OnceLock::new();
    let ids = IDS.get_or_init(|| Regex::new(r#"(?i)\s+id="([^"]*)""#).unwrap());
    ids.replace_all(&html, |captures: &regex::Captures<'_>| {
        if targets.contains(&captures[1]) {
            let hash = crate::vendor::hex::lower(&Sha256::digest(captures[1].as_bytes()));
            format!(" id=\"{hash}\"")
        } else {
            String::new()
        }
    })
    .into_owned()
}

fn keep_ignored_and_at_rule_styles(html: &str) -> String {
    static STYLES: OnceLock<Regex> = OnceLock::new();
    let styles = STYLES.get_or_init(|| Regex::new(r"(?is)<style\b[^>]*>.*?</style>").unwrap());
    styles
        .replace_all(html, |captures: &regex::Captures<'_>| {
            let tag = &captures[0];
            let ignored = attribute(tag, "data-premailer")
                .is_some_and(|value| value.eq_ignore_ascii_case("ignore"));
            if ignored || tag.contains('@') {
                tag.to_owned()
            } else {
                String::new()
            }
        })
        .into_owned()
}

pub fn inline(config: &Config, html: &str) -> Result<String, Error> {
    let Some((document, css)) = linked_css(config, html)? else {
        return Ok(html.to_owned());
    };
    let css = absolute_urls(&css, &config.base_url);
    let document = document.replace("data-premailer=\"ignore\"", "data-css-inline=\"ignore\"");
    let inliner = css_inline::CSSInliner::options()
        .load_remote_stylesheets(false)
        .keep_at_rules(true)
        .keep_style_tags(true)
        .extra_css((!css.is_empty()).then_some(css.into()))
        .build();
    let inlined = inliner.inline(&document)?;
    let inlined =
        remove_ids(&inlined).replace("data-css-inline=\"ignore\"", "data-premailer=\"ignore\"");
    Ok(keep_ignored_and_at_rule_styles(&inlined))
}

/// The CSS's root-relative `url()`s, such as the built `/packs/assets/…` images and fonts, on
/// `base_url`: an email has no page address to resolve them against. Premailer leaves them
/// relative in Mastodon, where they don't load.
fn absolute_urls(css: &str, base_url: &str) -> String {
    static URL: OnceLock<Regex> = OnceLock::new();
    let url = URL
        .get_or_init(|| Regex::new(r#"url\(\s*(['"]?)/([^/'"\s)][^'"\s)]*)['"]?\s*\)"#).unwrap());
    let base_url = base_url.trim_end_matches('/');
    url.replace_all(css, |found: &regex::Captures<'_>| {
        format!(
            "url({quote}{base_url}/{}{quote})",
            &found[2],
            quote = &found[1]
        )
    })
    .into_owned()
}

pub async fn inline_detached(config: &Config, html: &str) -> Result<String, Error> {
    let config = config.clone();
    let html = html.to_owned();
    crate::app::lib::request::detached(move || inline(&config, &html)).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::Digest;

    #[tokio::test]
    async fn bundled_assets_are_loaded_and_inlined_with_premailer_options() {
        let root = tempfile::tempdir().unwrap();
        let output = root.path().join("public/packs");
        std::fs::create_dir_all(&output).unwrap();
        std::fs::write(
            output.join("mail.css"),
            "p { color: red; } div { background-image: url(/packs/assets/bg.png); } \
             @font-face { font-family: Inter; src: url('/packs/assets/inter.woff2'); } \
             a { background: url(https://cdn.example/a.png); }",
        )
        .unwrap();
        std::fs::create_dir_all(output.join(".vite")).unwrap();
        std::fs::write(
            output.join(".vite/manifest.json"),
            r#"{"styles/entrypoints/mailer.scss":{"file":"mail.css","src":"styles/entrypoints/mailer.scss","isEntry":true}}"#,
        )
        .unwrap();
        let env = [
            ("RAILS_ENV".to_owned(), "production".to_owned()),
            (
                "RAILS_ROOT".to_owned(),
                root.path().to_string_lossy().into_owned(),
            ),
            ("VITE_RUBY_PUBLIC_OUTPUT_DIR".to_owned(), "packs".to_owned()),
            ("LOCAL_DOMAIN".to_owned(), "mail.example".to_owned()),
        ]
        .into_iter()
        .collect();
        let output = inline(
            &Config::from_env(&env),
            r##"<!DOCTYPE html><html><head><style data-premailer="ignore">a:hover { color: blue; }</style><link rel="stylesheet" href="/packs/styles/entrypoints/mailer.scss"></head><body><a href="#target">Jump</a><p id="target">Text</p><div id="unused">Other</div></body></html>"##,
        )
        .unwrap();
        let hash = crate::vendor::hex::lower(&sha2::Sha256::digest(b"target"));
        assert!(output.contains("style=\"color: red;\""), "{output}");
        assert!(output.contains(&format!("href=\"#{hash}\"")));
        assert!(output.contains(&format!("id=\"{hash}\"")));
        assert!(!output.contains("id=\"unused\""));
        assert!(output.contains("data-premailer=\"ignore\""));
        assert!(!output.contains("<link"));
        assert!(
            output.contains("url(https://mail.example/packs/assets/bg.png)"),
            "{output}"
        );
        assert!(
            output.contains("url('https://mail.example/packs/assets/inter.woff2')"),
            "{output}"
        );
        assert!(
            !output.contains("url(/") && !output.contains("url('/"),
            "{output}"
        );

        let missing = "<html><head><link rel='stylesheet' href='/packs/missing.css'></head><body><p id='kept'>Text</p></body></html>";
        assert_eq!(inline(&Config::from_env(&env), missing).unwrap(), missing);
    }
}
