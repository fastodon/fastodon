use crate::app::helpers::routing_helper::{self, AssetConfig};
use crate::vendor::action_view::{self, AttrValue};
use crate::vendor::vite_ruby::{Asset, Config, EntryType, Error, Manifest};

pub const DEFAULT_TYPE: &str = "module";

pub const DEFAULT_CROSSORIGIN: &str = "";

pub const DEFAULT_MEDIA: &str = "screen";

pub struct Runtime<'a> {
    pub config: &'a Config,
    pub manifest: &'a Manifest,
    pub assets: &'a AssetConfig,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StylesheetKind {
    Stylesheet,
    Virtual,
}

#[derive(Debug, Clone, Default)]
pub struct TagOptions {
    pub crossorigin: Option<String>,
    pub media: Option<String>,
    pub script_type: Option<String>,
    pub skip_preload_tags: bool,
    pub skip_style_tags: bool,
    pub extra: Vec<(String, AttrValue)>,
}

impl<'a> Runtime<'a> {
    fn path_to_asset(&self, source: &str) -> Result<String, Error> {
        routing_helper::asset_url(source, self.assets)
            .map_err(|_| Error::MissingEntrypoint(source.to_owned()))
    }

    /// The tags' output depends only on these inputs and the manifest, so it is rendered
    /// once per combination and kept on the manifest.
    fn memoized(
        &self,
        helper: &str,
        inputs: impl std::fmt::Debug,
        render: impl FnOnce() -> Result<String, Error>,
    ) -> Result<String, Error> {
        let key = format!("{helper}\0{inputs:?}\0{:?}\0{:?}", self.assets, self.config);
        self.manifest
            .rendered_tags(key, render)
            .map(|tags| tags.to_string())
    }

    pub fn vite_javascript_tag(
        &self,
        names: &[&str],
        asset_type: EntryType,
        options: &TagOptions,
    ) -> Result<String, Error> {
        self.memoized("javascript", (names, asset_type, options), || {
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
            .clone()
            .unwrap_or_else(|| DEFAULT_CROSSORIGIN.to_owned());
        let script_type = options
            .script_type
            .clone()
            .unwrap_or_else(|| DEFAULT_TYPE.to_owned());
        let media = options
            .media
            .clone()
            .unwrap_or_else(|| DEFAULT_MEDIA.to_owned());

        let mut tags = String::new();
        for script in &entries.scripts {
            let mut ordered: Vec<(String, AttrValue)> = Vec::new();
            push_integrity(&mut ordered, script.integrity.as_deref());
            ordered.push(("type".to_owned(), AttrValue::str(&script_type)));
            merge(&mut ordered, &options.extra);
            tags.push_str(&self.javascript_include_tag(&script.file, &crossorigin, &ordered)?);
        }

        if !options.skip_preload_tags {
            for import in &entries.imports {
                tags.push_str(&self.vite_preload_tag(
                    &import.file,
                    import.integrity.as_deref(),
                    &crossorigin,
                    &options.extra,
                )?);
            }
        }

        if !options.skip_style_tags {
            for stylesheet in &entries.stylesheets {
                tags.push_str(&self.stylesheet_link_tag(
                    stylesheet,
                    self.manifest.integrity_hash_for_file(stylesheet),
                    Some(&crossorigin),
                    Some(&media),
                    &options.extra,
                )?);
            }
        }

        Ok(tags)
    }

    pub fn vite_typescript_tag(
        &self,
        names: &[&str],
        options: &TagOptions,
    ) -> Result<String, Error> {
        self.vite_javascript_tag(names, EntryType::Typescript, options)
    }

    pub fn vite_stylesheet_tag(
        &self,
        names: &[&str],
        options: &TagOptions,
    ) -> Result<String, Error> {
        self.vite_stylesheet_tag_of(names, StylesheetKind::Stylesheet, options)
    }

    pub fn vite_stylesheet_tag_of(
        &self,
        names: &[&str],
        kind: StylesheetKind,
        options: &TagOptions,
    ) -> Result<String, Error> {
        self.memoized("stylesheet", (names, kind, options), || {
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

    pub fn vite_preload_file_tag(
        &self,
        name: &str,
        asset_type: EntryType,
        crossorigin: &str,
        extra: &[(String, AttrValue)],
    ) -> String {
        self.memoized(
            "preload_file",
            (name, asset_type, crossorigin, extra),
            || Ok(self.render_preload_file_tag(name, asset_type, crossorigin, extra)),
        )
        .unwrap_or_default()
    }

    fn render_preload_file_tag(
        &self,
        name: &str,
        asset_type: EntryType,
        crossorigin: &str,
        extra: &[(String, AttrValue)],
    ) -> String {
        let Ok(entries) =
            self.manifest
                .resolve_entries_with_integrity(self.config, &[name], Some(asset_type))
        else {
            return String::new();
        };
        let mut tags = String::new();
        for script in &entries.scripts {
            if let Ok(tag) = self.vite_preload_tag(
                &script.file,
                script.integrity.as_deref(),
                crossorigin,
                extra,
            ) {
                tags.push_str(&tag);
            }
        }
        tags
    }

    pub fn vite_polyfills_tag(&self, crossorigin: &str) -> Option<String> {
        let entry = self
            .manifest
            .virtual_path_and_integrity_for("polyfills")
            .ok()?;
        let mut ordered: Vec<(String, AttrValue)> =
            vec![("type".to_owned(), AttrValue::str(DEFAULT_TYPE))];
        push_integrity(&mut ordered, entry.integrity.as_deref());
        self.javascript_include_tag(&entry.file, crossorigin, &ordered)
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
                match crossorigin {
                    Some(value) => AttrValue::str(value),
                    None => AttrValue::Nil,
                },
            ),
            ("href".to_owned(), AttrValue::str(href)),
        ];
        push_integrity(&mut attributes, integrity);
        if let Some(media) = media {
            attributes.push(("media".to_owned(), AttrValue::str(media)));
        }
        merge(&mut attributes, extra);
        Ok(action_view::self_closing("link", &attributes))
    }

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

pub fn asset(file: impl Into<String>, integrity: Option<&str>) -> Asset {
    Asset {
        file: file.into(),
        integrity: integrity.map(str::to_owned),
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
            rendered,
            concat!(
                "<script src=\"/packs/assets/common-a.js\" crossorigin=\"anonymous\" ",
                "integrity=\"sha384-common\" type=\"module\"></script>",
                "<link rel=\"modulepreload\" href=\"/packs/assets/chunk-b.js\" as=\"script\" ",
                "crossorigin=\"anonymous\" integrity=\"sha384-chunk\">",
                "<link rel=\"stylesheet\" crossorigin=\"anonymous\" ",
                "href=\"/packs/assets/common-a.css\" integrity=\"sha384-sheet\" media=\"screen\" />",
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
            render(&assets, &credentials),
            first.replace("\"anonymous\"", "\"use-credentials\"")
        );
        let on_cdn = render(&cdn, &anonymous);
        assert!(on_cdn.contains("src=\"https://cdn.example/packs/assets/common-a.js\""));
        assert_eq!(render(&assets, &anonymous), first);
        assert_eq!(
            runtime(&config, &manifest, &assets).vite_preload_file_tag(
                "common.ts",
                EntryType::Typescript,
                "anonymous",
                &[]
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
            runtime
                .vite_stylesheet_tag(&["styles/entrypoints/inert.scss"], &options)
                .unwrap(),
            concat!(
                "<link rel=\"stylesheet\" crossorigin=\"anonymous\" ",
                "href=\"/packs/assets/inert-c.css\" integrity=\"sha384-inert\" ",
                "media=\"all\" id=\"inert-style\" />"
            )
        );
        assert_eq!(
            runtime.vite_polyfills_tag("anonymous").unwrap(),
            concat!(
                "<script src=\"/packs/assets/polyfills-d.js\" crossorigin=\"anonymous\" ",
                "type=\"module\" integrity=\"sha384-poly\"></script>"
            )
        );
    }
}
