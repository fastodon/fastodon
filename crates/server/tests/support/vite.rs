//! A frontend build for the source tree: every file under `app/assets/{fonts,icons,images}`, as
//! `config/vite/plugin-assets-manifest.mts` lists them, under a fingerprinted name. Looking up a
//! file that isn't there fails, as it does with a real build.

use std::path::Path;

use mastodon::config::{Env, RailsEnv};
use mastodon::vendor::vite_ruby::{Config, Manifest};

const ROOT: &str = env!("MASTODON_WORKSPACE_ROOT");

pub fn runtime() -> mastodon::ViteRuntime {
    let config = Config::resolve(&Env::new(), RailsEnv::Test, ROOT);
    let manifest = Manifest::load(
        &config,
        &[&serde_json::Value::Object(entries()).to_string()],
    );
    mastodon::ViteRuntime { config, manifest }
}

/// The path the build serves `source`, such as `images/preview.png`, at.
pub fn path(source: &str) -> String {
    let vite = runtime();
    vite.manifest.path_for(&vite.config, source, None).unwrap()
}

/// The URL the worker gives `source` on `https://web.example`.
pub fn url(source: &str) -> String {
    format!("https://web.example{}", path(source))
}

/// Every image in a rendered email is an absolute URL of a file the build or `public/` has, and
/// every CSS `url()` is absolute: an email has no page address to resolve a relative one against.
pub fn assert_links_resolve(html: &str) {
    let built: Vec<String> = entries().keys().map(|source| path(source)).collect();
    let prefix = &built[0][..built[0].find("assets/").unwrap()];
    let image = regex::Regex::new(r#"\b(?:src|background)="([^"]*)""#).unwrap();
    for found in image.captures_iter(html) {
        let url = &found[1];
        let path = url
            .strip_prefix("https://")
            .and_then(|rest| rest.find('/').map(|index| &rest[index..]))
            .unwrap_or_else(|| panic!("relative image {url}"));
        let path = path.split(['?', '#']).next().unwrap();
        if path.starts_with(prefix) {
            assert!(
                built.iter().any(|file| file == path),
                "{url} isn't in the build"
            );
        } else if !path.starts_with("/system/") {
            let file = Path::new(ROOT).join("public").join(&path[1..]);
            assert!(file.is_file(), "{url} isn't in public/");
        }
    }
    let css = regex::Regex::new(r#"url\(\s*['"]?([^'")\s]+)"#).unwrap();
    for found in css.captures_iter(html) {
        let url = &found[1];
        assert!(
            url.starts_with("https://") || url.starts_with("data:"),
            "relative CSS url({url})"
        );
    }
}

/// The build's manifest entries: each source, such as `images/preview.png`, and its file.
fn entries() -> serde_json::Map<String, serde_json::Value> {
    let assets = Path::new(ROOT).join("app/assets");
    let mut entries = serde_json::Map::new();
    for directory in ["fonts", "icons", "images"] {
        collect(&assets, &assets.join(directory), &mut entries);
    }
    entries
}

fn collect(
    root: &Path,
    directory: &Path,
    entries: &mut serde_json::Map<String, serde_json::Value>,
) {
    for entry in std::fs::read_dir(directory).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect(root, &path, entries);
            continue;
        }
        let (Some(stem), Some(extension)) = (path.file_stem(), path.extension()) else {
            continue;
        };
        if extension == "md" {
            continue;
        }
        let source = path
            .strip_prefix(root)
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let file = format!(
            "assets/{}-fingerprint.{}",
            stem.to_string_lossy(),
            extension.to_string_lossy()
        );
        entries.insert(source, serde_json::json!({ "file": file }));
    }
}
