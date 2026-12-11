//! Mastodon's `Vite::Tagger` (`lib/vite/tagger.rb`), manifest strategy, with the
//! `javascript_include_tag` and `stylesheet_link_tag` of Rails and Propshaft it calls.

use std::sync::{Arc, Mutex, PoisonError};

use indexmap::IndexMap;

use crate::app::helpers::routing_helper::{self, AssetConfig};
use crate::vendor::action_view::{self, AttrValue};
use crate::vendor::vite_ruby::{Config, EntryType, Error, Manifest};

pub const DEFAULT_TYPE: &str = "module";

/// `vite_javascript_tag`'s default; `vite_polyfills_tag` and `vite_preload_file_tag` default to
/// `anonymous`.
pub const DEFAULT_CROSSORIGIN: &str = "";

pub struct Runtime<'a> {
    pub config: &'a Config,
    pub manifest: &'a Manifest,
    pub assets: &'a AssetConfig,
    /// Propshaft's `_secure_subresource_integrity_context?`: the request is local or over
    /// HTTPS. Outside one, its `javascript_include_tag` and `stylesheet_link_tag` drop
    /// `integrity`.
    pub secure: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StylesheetKind {
    Stylesheet,
    Virtual,
}

/// The helpers' keyword options; `extra` is the rest of their `**`, which reaches every tag.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct TagOptions {
    pub crossorigin: Option<String>,
    pub media: Option<String>,
    pub script_type: Option<String>,
    pub extra: Vec<(String, AttrValue)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Helper {
    Javascript(EntryType),
    Stylesheet(StylesheetKind),
    PreloadFile(EntryType),
    Polyfills,
}

#[derive(Debug, PartialEq, Eq, Hash)]
struct TagKey {
    helper: Helper,
    names: Vec<String>,
    options: TagOptions,
    secure: bool,
}

/// A `TagKey` borrowed from the call, hashed the same, to look one up without building it.
#[derive(Hash)]
struct TagQuery<'a> {
    helper: Helper,
    names: &'a [&'a str],
    options: &'a TagOptions,
    secure: bool,
}

impl indexmap::Equivalent<TagKey> for TagQuery<'_> {
    fn equivalent(&self, key: &TagKey) -> bool {
        self.helper == key.helper
            && self.secure == key.secure
            && *self.options == key.options
            && self.names.len() == key.names.len()
            && self
                .names
                .iter()
                .zip(&key.names)
                .all(|(name, key)| name == key)
    }
}

/// Tags rendered from a manifest, per config and asset host: their output depends only on
/// those and the key. Rendering an entrypoint's ~140 preload tags was about a third of a web
/// page's CPU time, and formatting the config and asset host into a key cost more than the
/// lookup, so a lookup compares them and allocates nothing.
#[derive(Debug, Default)]
pub struct TagCache(Mutex<Vec<RenderedTags>>);

#[derive(Debug)]
struct RenderedTags {
    config: Config,
    assets: AssetConfig,
    tags: IndexMap<TagKey, Arc<str>>,
}

impl TagCache {
    fn get(&self, config: &Config, assets: &AssetConfig, query: &TagQuery<'_>) -> Option<Arc<str>> {
        let cache = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        cache
            .iter()
            .find(|rendered| rendered.config == *config && rendered.assets == *assets)?
            .tags
            .get(query)
            .cloned()
    }

    fn insert(&self, config: &Config, assets: &AssetConfig, key: TagKey, tags: Arc<str>) {
        let mut cache = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        match cache
            .iter_mut()
            .find(|rendered| rendered.config == *config && rendered.assets == *assets)
        {
            Some(rendered) => {
                rendered.tags.insert(key, tags);
            }
            None => cache.push(RenderedTags {
                config: config.clone(),
                assets: assets.clone(),
                tags: IndexMap::from([(key, tags)]),
            }),
        }
    }
}

impl<'a> Runtime<'a> {
    fn path_to_asset(&self, source: &str) -> Result<String, Error> {
        routing_helper::asset_url(source, self.assets)
            .map_err(|_| Error::MissingEntrypoint(source.to_owned()))
    }

    /// The tags for these inputs, rendered on the first call and kept on the manifest.
    fn memoized(
        &self,
        helper: Helper,
        names: &[&str],
        options: &TagOptions,
        render: impl FnOnce() -> Result<String, Error>,
    ) -> Result<Arc<str>, Error> {
        let cache = &self.manifest.tags;
        let query = TagQuery {
            helper,
            names,
            options,
            secure: self.secure,
        };
        if let Some(tags) = cache.get(self.config, self.assets, &query) {
            return Ok(tags);
        }
        let tags: Arc<str> = render()?.into();
        let key = TagKey {
            helper,
            names: names.iter().map(|name| (*name).to_owned()).collect(),
            options: options.clone(),
            secure: self.secure,
        };
        cache.insert(self.config, self.assets, key, tags.clone());
        Ok(tags)
    }

    /// `vite_javascript_tag`: each entry's script, then the last entry's module preloads and
    /// stylesheets.
    pub fn vite_javascript_tag(
        &self,
        names: &[&str],
        asset_type: EntryType,
        options: &TagOptions,
    ) -> Result<Arc<str>, Error> {
        self.memoized(Helper::Javascript(asset_type), names, options, || {
            self.render_javascript_tag(names, asset_type, options)
        })
    }

    fn render_javascript_tag(
        &self,
        names: &[&str],
        asset_type: EntryType,
        options: &TagOptions,
    ) -> Result<String, Error> {
        let entries =
            self.manifest
                .resolve_entries_with_integrity(self.config, names, Some(asset_type))?;
        let crossorigin = options
            .crossorigin
            .as_deref()
            .unwrap_or(DEFAULT_CROSSORIGIN);
        let script_type = options.script_type.as_deref().unwrap_or(DEFAULT_TYPE);

        let mut tags = String::new();
        for script in &entries.scripts {
            let mut ordered: Vec<(String, AttrValue)> = Vec::new();
            push_integrity(&mut ordered, script.integrity.as_deref());
            ordered.push(("type".to_owned(), AttrValue::str(script_type)));
            merge(&mut ordered, &options.extra);
            tags.push_str(&self.javascript_include_tag(&script.file, crossorigin, &ordered)?);
        }
        for import in &entries.imports {
            tags.push_str(&self.vite_preload_tag(
                &import.file,
                import.integrity.as_deref(),
                crossorigin,
                &options.extra,
            )?);
        }
        for stylesheet in &entries.stylesheets {
            tags.push_str(&self.stylesheet_link_tag(
                stylesheet,
                self.manifest.integrity_hash_for_file(stylesheet),
                Some(crossorigin),
                options.media.as_deref(),
                &options.extra,
            )?);
        }
        Ok(tags)
    }

    pub fn vite_typescript_tag(
        &self,
        names: &[&str],
        options: &TagOptions,
    ) -> Result<Arc<str>, Error> {
        self.vite_javascript_tag(names, EntryType::Typescript, options)
    }

    pub fn vite_stylesheet_tag(
        &self,
        names: &[&str],
        options: &TagOptions,
    ) -> Result<Arc<str>, Error> {
        self.vite_stylesheet_tag_of(names, StylesheetKind::Stylesheet, options)
    }

    pub fn vite_stylesheet_tag_of(
        &self,
        names: &[&str],
        kind: StylesheetKind,
        options: &TagOptions,
    ) -> Result<Arc<str>, Error> {
        self.memoized(Helper::Stylesheet(kind), names, options, || {
            self.render_stylesheet_tag_of(names, kind, options)
        })
    }

    fn render_stylesheet_tag_of(
        &self,
        names: &[&str],
        kind: StylesheetKind,
        options: &TagOptions,
    ) -> Result<String, Error> {
        let mut tags = String::new();
        for name in names {
            let entry = match kind {
                StylesheetKind::Stylesheet => self.manifest.path_and_integrity_for(
                    self.config,
                    name,
                    Some(EntryType::Stylesheet),
                )?,
                StylesheetKind::Virtual => self.manifest.virtual_path_and_integrity_for(name)?,
            };
            tags.push_str(&self.stylesheet_link_tag(
                &entry.file,
                entry.integrity.as_deref(),
                options.crossorigin.as_deref(),
                options.media.as_deref(),
                &options.extra,
            )?);
        }
        Ok(tags)
    }

    /// `vite_preload_file_tag`: a module preload of the entry's own file, or nothing when the
    /// manifest has no such entry.
    pub fn vite_preload_file_tag(
        &self,
        name: &str,
        asset_type: EntryType,
        options: &TagOptions,
    ) -> Arc<str> {
        self.memoized(Helper::PreloadFile(asset_type), &[name], options, || {
            Ok(self.render_preload_file_tag(name, asset_type, options))
        })
        .unwrap_or_default()
    }

    fn render_preload_file_tag(
        &self,
        name: &str,
        asset_type: EntryType,
        options: &TagOptions,
    ) -> String {
        let Ok(entry) = self
            .manifest
            .path_and_integrity_for(self.config, name, Some(asset_type))
        else {
            return String::new();
        };
        self.vite_preload_tag(
            &entry.file,
            entry.integrity.as_deref(),
            options.crossorigin.as_deref().unwrap_or("anonymous"),
            &options.extra,
        )
        .unwrap_or_default()
    }

    pub fn vite_polyfills_tag(&self, options: &TagOptions) -> Option<Arc<str>> {
        self.memoized(Helper::Polyfills, &[], options, || {
            let entry = self.manifest.virtual_path_and_integrity_for("polyfills")?;
            let mut ordered: Vec<(String, AttrValue)> =
                vec![("type".to_owned(), AttrValue::str(DEFAULT_TYPE))];
            push_integrity(&mut ordered, entry.integrity.as_deref());
            merge(&mut ordered, &options.extra);
            self.javascript_include_tag(
                &entry.file,
                options.crossorigin.as_deref().unwrap_or("anonymous"),
                &ordered,
            )
        })
        .ok()
    }

    fn javascript_include_tag(
        &self,
        source: &str,
        crossorigin: &str,
        ordered: &[(String, AttrValue)],
    ) -> Result<String, Error> {
        let href = self.path_to_asset(source)?;
        let mut attributes: Vec<(String, AttrValue)> = vec![
            ("src".to_owned(), AttrValue::str(href)),
            ("crossorigin".to_owned(), AttrValue::str(crossorigin)),
        ];
        merge(&mut attributes, ordered);
        self.propshaft_integrity(&mut attributes);
        Ok(action_view::content_tag("script", None, &attributes))
    }

    fn stylesheet_link_tag(
        &self,
        source: &str,
        integrity: Option<&str>,
        crossorigin: Option<&str>,
        media: Option<&str>,
        extra: &[(String, AttrValue)],
    ) -> Result<String, Error> {
        let href = self.path_to_asset(source)?;
        let mut attributes: Vec<(String, AttrValue)> = vec![
            ("rel".to_owned(), AttrValue::str("stylesheet")),
            (
                "crossorigin".to_owned(),
                crossorigin.map_or(AttrValue::Nil, AttrValue::str),
            ),
            ("href".to_owned(), AttrValue::str(href)),
        ];
        push_integrity(&mut attributes, integrity);
        if let Some(media) = media {
            attributes.push(("media".to_owned(), AttrValue::str(media)));
        }
        merge(&mut attributes, extra);
        self.propshaft_integrity(&mut attributes);
        Ok(action_view::self_closing("link", &attributes))
    }

    /// Propshaft's `_compute_integrity?`: outside a secure context no `integrity`. Inside one,
    /// `true` asks Propshaft for the file's hash, and it has none for Vite's files: only a hash
    /// given as a string is kept.
    fn propshaft_integrity(&self, attributes: &mut Vec<(String, AttrValue)>) {
        attributes.retain(|(name, value)| {
            name != "integrity"
                || (self.secure && matches!(value, AttrValue::Str(_) | AttrValue::Safe(_)))
        });
    }

    /// `vite_preload_tag`: a `tag.link`, which takes the options as they are, `integrity: true`
    /// included.
    fn vite_preload_tag(
        &self,
        source: &str,
        integrity: Option<&str>,
        crossorigin: &str,
        extra: &[(String, AttrValue)],
    ) -> Result<String, Error> {
        let href = self.path_to_asset(source)?;
        let mut attributes: Vec<(String, AttrValue)> = vec![
            ("rel".to_owned(), AttrValue::str("modulepreload")),
            ("href".to_owned(), AttrValue::str(href)),
            ("as".to_owned(), AttrValue::str("script")),
            ("crossorigin".to_owned(), AttrValue::str(crossorigin)),
        ];
        push_integrity(&mut attributes, integrity);
        merge(&mut attributes, extra);
        Ok(action_view::void("link", &attributes))
    }
}

fn push_integrity(attributes: &mut Vec<(String, AttrValue)>, integrity: Option<&str>) {
    if let Some(integrity) = integrity {
        attributes.push(("integrity".to_owned(), AttrValue::str(integrity)));
    }
}

fn merge(attributes: &mut Vec<(String, AttrValue)>, extra: &[(String, AttrValue)]) {
    for (name, value) in extra {
        match attributes.iter_mut().find(|(key, _)| key == name) {
            Some(slot) => slot.1 = value.clone(),
            None => attributes.push((name.clone(), value.clone())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> Config {
        Config {
            source_code_dir: "app".into(),
            entrypoints_dir: "entrypoints".into(),
            public_dir: "public".into(),
            public_output_dir: "packs".into(),
            root: "/srv/mastodon".into(),
            asset_host: None,
            base: String::new(),
            mode: "production".to_owned(),
            auto_build: false,
            build_command: crate::vendor::vite_ruby::DEFAULT_BUILD_COMMAND.to_owned(),
        }
    }

    fn assets() -> AssetConfig {
        AssetConfig {
            asset_host: None,
            relative_url_root: None,
            use_s3: false,
            use_swift: false,
        }
    }

    const RAW: &str = r#"{
        "entrypoints/common.ts": {
            "file": "assets/common-a.js",
            "integrity": "sha384-common",
            "css": ["assets/common-a.css"],
            "imports": ["_chunk-b.js"]
        },
        "_chunk-b.js": { "file": "assets/chunk-b.js", "integrity": "sha384-chunk" },
        "assets/common-a.css": { "file": "assets/common-a.css", "integrity": "sha384-sheet" },
        "styles/entrypoints/inert.scss": {
            "file": "assets/inert-c.css",
            "integrity": "sha384-inert"
        },
        "polyfills-d.js": {
            "file": "assets/polyfills-d.js",
            "integrity": "sha384-poly",
            "name": "polyfills",
            "isEntry": true
        }
    }"#;

    fn manifest() -> Manifest {
        Manifest::load(&config(), &[RAW])
    }

    fn runtime<'a>(
        config: &'a Config,
        manifest: &'a Manifest,
        assets: &'a AssetConfig,
    ) -> Runtime<'a> {
        Runtime {
            config,
            manifest,
            assets,
            secure: true,
        }
    }

    #[test]
    fn a_typescript_entrypoint_emits_its_script_preloads_and_stylesheets() {
        let config = config();
        let manifest = manifest();
        let assets = assets();
        let runtime = runtime(&config, &manifest, &assets);

        let options = TagOptions {
            crossorigin: Some("anonymous".to_owned()),
            ..TagOptions::default()
        };
        let rendered = runtime
            .vite_typescript_tag(&["common.ts"], &options)
            .unwrap();

        assert_eq!(
            &*rendered,
            concat!(
                "<script src=\"/packs/assets/common-a.js\" crossorigin=\"anonymous\" ",
                "integrity=\"sha384-common\" type=\"module\"></script>",
                "<link rel=\"modulepreload\" href=\"/packs/assets/chunk-b.js\" as=\"script\" ",
                "crossorigin=\"anonymous\" integrity=\"sha384-chunk\">",
                "<link rel=\"stylesheet\" crossorigin=\"anonymous\" ",
                "href=\"/packs/assets/common-a.css\" integrity=\"sha384-sheet\" />",
            )
        );
    }

    #[test]
    fn rendered_tags_are_kept_per_option_and_asset_host() {
        let config = config();
        let manifest = manifest();
        let assets = assets();
        let cdn = AssetConfig {
            asset_host: Some("https://cdn.example".to_owned()),
            ..assets.clone()
        };
        let anonymous = TagOptions {
            crossorigin: Some("anonymous".to_owned()),
            ..TagOptions::default()
        };
        let credentials = TagOptions {
            crossorigin: Some("use-credentials".to_owned()),
            ..TagOptions::default()
        };
        let render = |assets: &AssetConfig, options: &TagOptions| {
            runtime(&config, &manifest, assets)
                .vite_typescript_tag(&["common.ts"], options)
                .unwrap()
        };

        let first = render(&assets, &anonymous);
        assert_eq!(render(&assets, &anonymous), first);
        assert_eq!(
            &*render(&assets, &credentials),
            first.replace("\"anonymous\"", "\"use-credentials\"")
        );
        let on_cdn = render(&cdn, &anonymous);
        assert!(on_cdn.contains("src=\"https://cdn.example/packs/assets/common-a.js\""));
        assert_eq!(render(&assets, &anonymous), first);
        assert_eq!(
            &*runtime(&config, &manifest, &assets).vite_preload_file_tag(
                "common.ts",
                EntryType::Typescript,
                &TagOptions::default()
            ),
            "<link rel=\"modulepreload\" href=\"/packs/assets/common-a.js\" as=\"script\" \
             crossorigin=\"anonymous\" integrity=\"sha384-common\">"
        );
    }

    #[test]
    fn a_stylesheet_entry_and_the_virtual_polyfills_entry_carry_their_hashes() {
        let config = config();
        let manifest = manifest();
        let assets = assets();
        let runtime = runtime(&config, &manifest, &assets);

        let options = TagOptions {
            media: Some("all".to_owned()),
            crossorigin: Some("anonymous".to_owned()),
            extra: vec![("id".to_owned(), AttrValue::str("inert-style"))],
            ..TagOptions::default()
        };
        assert_eq!(
            &*runtime
                .vite_stylesheet_tag(&["styles/entrypoints/inert.scss"], &options)
                .unwrap(),
            concat!(
                "<link rel=\"stylesheet\" crossorigin=\"anonymous\" ",
                "href=\"/packs/assets/inert-c.css\" integrity=\"sha384-inert\" ",
                "media=\"all\" id=\"inert-style\" />"
            )
        );
        assert_eq!(
            &*runtime.vite_polyfills_tag(&TagOptions::default()).unwrap(),
            concat!(
                "<script src=\"/packs/assets/polyfills-d.js\" crossorigin=\"anonymous\" ",
                "type=\"module\" integrity=\"sha384-poly\"></script>"
            )
        );
    }

    /// `spec/fixtures/files/vite-manifest.json` and `vite-manifest-assets.json`.
    const UPSTREAM: [&str; 2] = [
        r#"{
            "mastodon/locales/en-GB.json": { "file": "intl/en-GB.js", "name": "en-GB", "src": "mastodon/locales/en-GB.json", "isDynamicEntry": true, "integrity": "abc-1" },
            "entrypoints/application.ts": { "file": "application.js", "name": "application", "src": "entrypoints/application.ts", "isEntry": true, "imports": ["_no-deps.js", "_dep-1.js", "_dep-2.js"], "css": ["assets/main.css", "assets/unlisted.css"], "integrity": "abc-2" },
            "entrypoints/admin.ts": { "file": "admin.js", "name": "admin", "src": "entrypoints/admin.ts", "isEntry": true, "imports": ["_no-deps.js", "_dep-1.js", "_dep-2.js", "_dep-3.js"], "css": ["assets/main.css", "assets/unlisted.css"], "integrity": "cba-2" },
            "_no-deps.js": { "file": "no-deps.js", "name": "no-deps", "integrity": "abc-3" },
            "_dep-1.js": { "file": "dep-1.js", "name": "dep-1", "imports": ["_dep-1-1.js", "_dep-1-2.js"], "css": ["assets/dep-1.css", "assets/dep-2.css"], "integrity": "abc-4" },
            "_dep-2.js": { "file": "dep-2.js", "name": "dep-2", "imports": ["_dep-1-1.js"], "css": ["assets/dep-2.css"], "integrity": "abc-5" },
            "_dep-3.js": { "file": "dep-3.js", "name": "dep-3", "integrity": "cba-5" },
            "_dep-1-1.js": { "file": "dep-1-1.js", "name": "dep-1-1", "css": ["assets/dep-1-1.css"], "integrity": "abc-6" },
            "_dep-1-2.js": { "file": "dep-1-2.js", "name": "dep-1-2", "integrity": "abc-7" },
            "../legacy/polyfills.js": { "file": "polyfills.js", "name": "polyfills", "isEntry": true, "integrity": "abc-8" },
            "styles/entrypoints/inert.scss": { "file": "assets/inert-xyz.css", "name": "inert", "names": ["inert.css"], "src": "styles/entrypoints/inert.scss", "isEntry": true, "integrity": "abc-10" },
            "_main.css": { "file": "assets/main.css", "src": "_main.css", "integrity": "abc-11" },
            "_dep-1.css": { "file": "assets/dep-1.css", "src": "_dep-1.css", "integrity": "abc-12" },
            "_dep-2.css": { "file": "assets/dep-2.css", "src": "_dep-2.css", "integrity": "abc-13" },
            "_dep-1-1.css": { "file": "assets/dep-1-1.css", "src": "_dep-1-1.css", "integrity": "abc-14" },
            "node_modules/somepackage.js": { "file": "package.js", "src": "node_modules/somepackage.js", "integrity": "noop" }
        }"#,
        r#"{ "icons/main.png": { "file": "assets/main-abc.png", "integrity": "abc-9" } }"#,
    ];

    /// `spec/lib/vite/manifest_spec.rb`: imports and stylesheets bottom to top, without
    /// duplicates, the entry's own stylesheets last.
    #[test]
    fn an_entry_resolves_its_imports_and_stylesheets_bottom_to_top() {
        let config = config();
        let manifest = Manifest::load(&config, &UPSTREAM);
        let resolve = |name: &str| {
            manifest
                .resolve_entries_with_integrity(&config, &[name], Some(EntryType::Typescript))
                .unwrap()
        };
        let files = |assets: &[crate::vendor::vite_ruby::Asset]| -> Vec<String> {
            assets.iter().map(|asset| asset.file.clone()).collect()
        };
        let stylesheets: Vec<String> = ["dep-1-1", "dep-1", "dep-2", "main", "unlisted"]
            .iter()
            .map(|name| format!("/packs/assets/{name}.css"))
            .collect();

        let application = resolve("application.ts");
        assert_eq!(
            files(&application.imports),
            ["no-deps", "dep-1-1", "dep-1-2", "dep-1", "dep-2"]
                .map(|name| format!("/packs/{name}.js"))
        );
        assert_eq!(application.stylesheets, stylesheets);

        let admin = resolve("admin.ts");
        assert_eq!(
            files(&admin.imports),
            ["no-deps", "dep-1-1", "dep-1-2", "dep-1", "dep-2", "dep-3"]
                .map(|name| format!("/packs/{name}.js"))
        );
        assert_eq!(admin.stylesheets, stylesheets);
    }

    /// `spec/lib/vite/tagger_spec.rb`, manifest strategy. Its helper's request is neither local
    /// nor over HTTPS, so only the module preloads keep their `integrity`.
    #[test]
    fn tags_outside_a_secure_context_match_upstream() {
        let config = config();
        let manifest = Manifest::load(&config, &UPSTREAM);
        let assets = assets();
        let runtime = Runtime {
            secure: false,
            ..runtime(&config, &manifest, &assets)
        };
        let none = TagOptions::default();

        assert_eq!(
            &*runtime
                .vite_typescript_tag(&["application.ts"], &none)
                .unwrap(),
            concat!(
                r#"<script src="/packs/application.js" crossorigin="" type="module"></script>"#,
                r#"<link rel="modulepreload" href="/packs/no-deps.js" as="script" crossorigin="" integrity="abc-3">"#,
                r#"<link rel="modulepreload" href="/packs/dep-1-1.js" as="script" crossorigin="" integrity="abc-6">"#,
                r#"<link rel="modulepreload" href="/packs/dep-1-2.js" as="script" crossorigin="" integrity="abc-7">"#,
                r#"<link rel="modulepreload" href="/packs/dep-1.js" as="script" crossorigin="" integrity="abc-4">"#,
                r#"<link rel="modulepreload" href="/packs/dep-2.js" as="script" crossorigin="" integrity="abc-5">"#,
                r#"<link rel="stylesheet" crossorigin="" href="/packs/assets/dep-1-1.css" />"#,
                r#"<link rel="stylesheet" crossorigin="" href="/packs/assets/dep-1.css" />"#,
                r#"<link rel="stylesheet" crossorigin="" href="/packs/assets/dep-2.css" />"#,
                r#"<link rel="stylesheet" crossorigin="" href="/packs/assets/main.css" />"#,
                r#"<link rel="stylesheet" crossorigin="" href="/packs/assets/unlisted.css" />"#,
            )
        );
        assert_eq!(
            &*runtime
                .vite_stylesheet_tag(&["styles/entrypoints/inert.scss"], &none)
                .unwrap(),
            r#"<link rel="stylesheet" href="/packs/assets/inert-xyz.css" />"#
        );
        assert_eq!(
            &*runtime.vite_polyfills_tag(&none).unwrap(),
            r#"<script src="/packs/polyfills.js" crossorigin="anonymous" type="module"></script>"#
        );
        assert_eq!(
            &*runtime.vite_preload_file_tag(
                "mastodon/locales/en-GB.json",
                EntryType::Javascript,
                &none
            ),
            r#"<link rel="modulepreload" href="/packs/intl/en-GB.js" as="script" crossorigin="anonymous" integrity="abc-1">"#
        );
    }

    /// The embed layout's `integrity: true` reaches every tag: Propshaft has no hash for the
    /// scripts and stylesheets, and `tag.link` writes it out on the module preloads.
    #[test]
    fn integrity_true_leaves_only_the_preloads_with_it() {
        let config = config();
        let manifest = Manifest::load(&config, &UPSTREAM);
        let assets = assets();
        let runtime = runtime(&config, &manifest, &assets);
        let embed = TagOptions {
            crossorigin: Some("anonymous".to_owned()),
            extra: vec![("integrity".to_owned(), AttrValue::Boolean(true))],
            ..TagOptions::default()
        };

        let rendered = runtime.vite_typescript_tag(&["admin.ts"], &embed).unwrap();
        assert!(rendered.starts_with(
            r#"<script src="/packs/admin.js" crossorigin="anonymous" type="module"></script><link rel="modulepreload" href="/packs/no-deps.js" as="script" crossorigin="anonymous" integrity="true">"#
        ));
        assert_eq!(rendered.matches(r#"integrity="true""#).count(), 6);
        assert_eq!(rendered.matches("integrity").count(), 6);
        assert!(rendered.ends_with(
            r#"<link rel="stylesheet" crossorigin="anonymous" href="/packs/assets/unlisted.css" />"#
        ));

        let plain = TagOptions {
            crossorigin: Some("anonymous".to_owned()),
            ..TagOptions::default()
        };
        let rendered = runtime.vite_typescript_tag(&["admin.ts"], &plain).unwrap();
        assert!(rendered.contains(r#"href="/packs/assets/dep-1-1.css" integrity="abc-14" />"#));
        assert!(rendered.contains(r#"integrity="cba-2" type="module">"#));
    }
}
