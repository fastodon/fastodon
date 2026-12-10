use indexmap::IndexMap;

#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub source_code_dir: String,
    pub entrypoints_dir: String,
    pub public_dir: String,
    pub public_output_dir: String,
    pub root: String,
    pub asset_host: Option<String>,
    pub base: String,
    pub mode: String,
    pub auto_build: bool,
    pub build_command: String,
}

pub const ENV_PREFIX: &str = "VITE_RUBY";

pub const DEFAULT_SOURCE_CODE_DIR: &str = "app";
pub const DEFAULT_ENTRYPOINTS_DIR: &str = "entrypoints";
pub const DEFAULT_PUBLIC_DIR: &str = "public";
pub const DEFAULT_PUBLIC_OUTPUT_DIR: &str = "vite";
pub const DEFAULT_CONFIG_PATH: &str = "config/vite.yml";
pub const DEFAULT_BASE: &str = "";
/// Mastodon's `Vite::Config` defaults to `yarn build:development`.
/// Deviation: Fastodon builds its frontend with Bun, and has no development build.
pub const DEFAULT_BUILD_COMMAND: &str = "bun run build:production";

impl Config {
    pub fn resolve(
        env: &crate::config::Env,
        rails_env: crate::config::RailsEnv,
        root: &str,
    ) -> Self {
        let option = |name: &str| {
            crate::config::env::get(env, &format!("{ENV_PREFIX}_{}", name.to_uppercase()))
                .map(str::to_owned)
        };

        let root = option("root").unwrap_or_else(|| root.to_owned());
        let mode = option("mode").unwrap_or_else(|| rails_env.name().to_owned());
        let config_path = option("config_path").unwrap_or_else(|| DEFAULT_CONFIG_PATH.to_owned());

        let file = read_config_file(&join_path(&root, &config_path), &mode);
        let from_file = |name: &str| {
            file.get(name)
                .and_then(|value| value.as_str())
                .map(str::to_owned)
        };

        let pick = |name: &str, fallback: &str| {
            option(name)
                .or_else(|| from_file(name))
                .unwrap_or_else(|| fallback.to_owned())
        };

        let raw = |name: &str| {
            option(name).or_else(|| {
                file.get(name).map(|value| match value {
                    serde_json::Value::String(value) => value.clone(),
                    other => other.to_string(),
                })
            })
        };

        Self {
            mode: mode.clone(),
            auto_build: raw("auto_build").is_some_and(|value| value == "true"),
            build_command: raw("build_command").unwrap_or_else(|| DEFAULT_BUILD_COMMAND.to_owned()),
            source_code_dir: pick("source_code_dir", DEFAULT_SOURCE_CODE_DIR),
            entrypoints_dir: pick("entrypoints_dir", DEFAULT_ENTRYPOINTS_DIR),
            public_dir: pick("public_dir", DEFAULT_PUBLIC_DIR),
            public_output_dir: raw("out_dir")
                .and_then(|value| value.strip_prefix("public/").map(str::to_owned))
                .unwrap_or_else(|| pick("public_output_dir", DEFAULT_PUBLIC_OUTPUT_DIR)),
            root,
            asset_host: option("asset_host")
                .or_else(|| from_file("asset_host"))
                .filter(|value| !value.is_empty()),
            base: raw("base_path").unwrap_or_else(|| pick("base", DEFAULT_BASE)),
        }
    }

    pub fn load_manifest(&self) -> Manifest {
        let sources: Vec<String> = self
            .known_manifest_paths()
            .iter()
            .filter_map(|path| std::fs::read_to_string(path).ok())
            .collect();
        let raw: Vec<&str> = sources.iter().map(String::as_str).collect();
        Manifest::load(self, &raw)
    }

    /// Mastodon's `Vite::Manifest#load`: with `auto_build` on, a missing manifest file makes it
    /// run the build command once and read the files again.
    pub async fn load_manifest_or_build(&self) -> Manifest {
        let missing = self
            .known_manifest_paths()
            .iter()
            .any(|path| !std::path::Path::new(path).is_file());
        if self.auto_build && missing {
            tracing::debug!(target: "vite", "AutoBuild enabled");
            if let Err(error) = self.build().await {
                tracing::error!(target: "vite", %error, "Build: could not run '{}'", self.build_command);
            }
        }
        self.load_manifest()
    }

    /// Mastodon's `Vite::Builder#build`: runs `build_command` and logs each non-blank line,
    /// stdout as info and stderr as errors.
    pub async fn build(&self) -> std::io::Result<std::process::ExitStatus> {
        use tokio::io::AsyncBufReadExt;

        tracing::info!(
            target: "vite",
            "Build: Building assets with vite with command: '{}'",
            self.build_command
        );
        let mut child = tokio::process::Command::new("/bin/sh")
            .arg("-c")
            .arg(&self.build_command)
            .current_dir(&self.root)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true)
            .spawn()?;
        let stdout = child.stdout.take().map(tokio::io::BufReader::new);
        let stderr = child.stderr.take().map(tokio::io::BufReader::new);
        let read_stdout = async {
            if let Some(stdout) = stdout {
                let mut lines = stdout.lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    if !line.trim().is_empty() {
                        tracing::info!(target: "vite", "{}", line.trim());
                    }
                }
            }
        };
        let read_stderr = async {
            if let Some(stderr) = stderr {
                let mut lines = stderr.lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    if !line.trim().is_empty() {
                        tracing::error!(target: "vite", "{}", line.trim());
                    }
                }
            }
        };
        tokio::join!(read_stdout, read_stderr);
        child.wait().await
    }

    pub fn vite_root_dir(&self) -> String {
        join_path(&self.root, &self.source_code_dir)
    }

    pub fn build_output_dir(&self) -> String {
        join_path(
            &join_path(&self.root, &self.public_dir),
            &self.public_output_dir,
        )
    }

    pub fn known_manifest_paths(&self) -> [String; 2] {
        let dir = self.build_output_dir();
        [
            join_path(&dir, ".vite/manifest.json"),
            join_path(&dir, ".vite/manifest-assets.json"),
        ]
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    RelativeName(String),
    MissingEntrypoint(String),
}

pub fn snake_case(camel_cased_word: &str) -> String {
    let bytes: Vec<char> = camel_cased_word.chars().collect();
    let mut out = String::with_capacity(bytes.len() + 4);
    for (index, character) in bytes.iter().enumerate() {
        if character.is_ascii_uppercase() {
            let previous_lower_or_digit = index > 0
                && (bytes[index - 1].is_ascii_lowercase() || bytes[index - 1].is_ascii_digit());
            let next_lower = bytes
                .get(index + 1)
                .is_some_and(|next| next.is_ascii_lowercase());
            let previous_upper = index > 0 && bytes[index - 1].is_ascii_uppercase();
            if previous_lower_or_digit || (previous_upper && next_lower) {
                out.push('_');
            }
            out.push(character.to_ascii_lowercase());
        } else if *character == '-' {
            out.push('_');
        } else {
            out.push(character.to_ascii_lowercase());
        }
    }
    out
}

pub fn config_from_file(source: &str, mode: &str) -> IndexMap<String, serde_json::Value> {
    let value = serde_json::from_str::<serde_json::Value>(source)
        .ok()
        .or_else(|| {
            serde_yaml::from_str::<serde_yaml::Value>(source)
                .ok()
                .and_then(|value| serde_json::to_value(value).ok())
        });
    let Some(serde_json::Value::Object(sections)) = value else {
        return IndexMap::new();
    };

    let mut merged = IndexMap::new();
    for section in ["shared", "all", mode] {
        let Some(serde_json::Value::Object(values)) = sections.get(section) else {
            continue;
        };
        for (key, value) in values {
            merged.insert(snake_case(key), value.clone());
        }
    }
    merged
}

fn read_config_file(path: &str, mode: &str) -> IndexMap<String, serde_json::Value> {
    match std::fs::read_to_string(path) {
        Ok(source) => config_from_file(&source, mode),
        Err(_) => IndexMap::new(),
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Entry {
    pub file: String,
    pub integrity: Option<String>,
    pub css: Vec<String>,
    pub imports: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Asset {
    pub file: String,
    pub integrity: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ResolvedEntries {
    pub scripts: Vec<Asset>,
    pub imports: Vec<Asset>,
    pub stylesheets: Vec<String>,
}

type ResolvedKey = (Vec<String>, Option<EntryType>);

#[derive(Debug, Default)]
pub struct Manifest {
    entries: IndexMap<String, Entry>,
    /// `Vite::Manifest`'s `@virtual`: an entry's Vite `name` (e.g. `themes/default`,
    /// `polyfills`) to its manifest key, for lookups with `type: :virtual`.
    virtual_entries: IndexMap<String, String>,
    resolved:
        std::sync::Mutex<std::collections::HashMap<ResolvedKey, std::sync::Arc<ResolvedEntries>>>,
    /// Tags `vite_rails` rendered from this manifest, keyed by everything their output
    /// depends on. Rendering an entrypoint's ~140 preload tags was about a third of a web
    /// page's CPU time.
    rendered: std::sync::Mutex<std::collections::HashMap<String, std::sync::Arc<str>>>,
}

impl Manifest {
    pub fn load(config: &Config, raw_manifests: &[&str]) -> Self {
        let mut merged: IndexMap<String, serde_json::Value> = IndexMap::new();
        let mut virtual_entries = IndexMap::new();
        for raw in raw_manifests {
            if let Ok(serde_json::Value::Object(map)) = serde_json::from_str(raw) {
                for (key, value) in map {
                    // `load_manifest` names only main entrypoints and locales; a later
                    // entry with the same name wins, as with the Ruby Hash.
                    if ruby_truthy(value.get("isEntry")) || key.starts_with("mastodon/locales/") {
                        if let Some(name) = value.get("name").and_then(serde_json::Value::as_str) {
                            virtual_entries.insert(name.to_owned(), key.clone());
                        }
                    }
                    merged.insert(key, value);
                }
            }
        }

        let list = |entry: &serde_json::Value, key: &str| -> Vec<String> {
            entry
                .get(key)
                .and_then(serde_json::Value::as_array)
                .map(|values| {
                    values
                        .iter()
                        .filter_map(serde_json::Value::as_str)
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default()
        };

        let entries = merged
            .iter()
            .filter_map(|(key, entry)| {
                let file = entry.get("file")?.as_str()?.to_owned();
                Some((
                    key.clone(),
                    Entry {
                        file: prefix_vite_asset(config, &file),
                        integrity: entry
                            .get("integrity")
                            .and_then(serde_json::Value::as_str)
                            .map(str::to_owned),
                        css: list(entry, "css")
                            .iter()
                            .map(|path| prefix_vite_asset(config, path))
                            .collect(),
                        imports: list(entry, "imports"),
                    },
                ))
            })
            .collect();

        Self {
            entries,
            virtual_entries,
            resolved: Default::default(),
            rendered: Default::default(),
        }
    }

    pub fn entry(&self, entry_name: &str) -> Option<&Entry> {
        self.entries.get(entry_name)
    }

    pub fn file(&self, entry_name: &str) -> Option<&str> {
        self.entries
            .get(entry_name)
            .map(|entry| entry.file.as_str())
    }

    pub fn path_for(
        &self,
        config: &Config,
        name: &str,
        entry_type: Option<EntryType>,
    ) -> Result<String, Error> {
        let entry_name = resolve_entry_name(config, name, entry_type)?;
        self.file(&entry_name)
            .map(str::to_owned)
            .ok_or(Error::MissingEntrypoint(entry_name))
    }

    pub fn resolve_virtual_entry(&self, name: &str) -> Result<String, Error> {
        self.virtual_entries
            .get(name)
            .cloned()
            .ok_or_else(|| Error::MissingEntrypoint(name.to_owned()))
    }

    pub fn virtual_path_for(&self, name: &str) -> Result<String, Error> {
        Ok(self.virtual_lookup(name)?.file)
    }

    fn virtual_lookup(&self, name: &str) -> Result<Entry, Error> {
        let entry_name = self.resolve_virtual_entry(name)?;
        self.entries
            .get(&entry_name)
            .cloned()
            .ok_or(Error::MissingEntrypoint(entry_name))
    }

    pub fn path_and_integrity_for(
        &self,
        config: &Config,
        name: &str,
        entry_type: Option<EntryType>,
    ) -> Result<Asset, Error> {
        let entry = self.lookup(config, name, entry_type)?;
        Ok(Asset {
            file: entry.file,
            integrity: entry.integrity,
        })
    }

    pub fn virtual_path_and_integrity_for(&self, name: &str) -> Result<Asset, Error> {
        let entry = self.virtual_lookup(name)?;
        Ok(Asset {
            file: entry.file,
            integrity: entry.integrity,
        })
    }

    pub fn integrity_hash_for_file(&self, file_name: &str) -> Option<&str> {
        self.entries
            .values()
            .find(|entry| entry.file == file_name)
            .and_then(|entry| entry.integrity.as_deref())
    }

    fn lookup(
        &self,
        config: &Config,
        name: &str,
        entry_type: Option<EntryType>,
    ) -> Result<Entry, Error> {
        let entry_name = resolve_entry_name(config, name, entry_type)?;
        self.entries
            .get(&entry_name)
            .cloned()
            .ok_or(Error::MissingEntrypoint(entry_name))
    }

    fn import_chunks_for<'a>(
        &'a self,
        entry: &Entry,
        seen: &mut std::collections::HashSet<&'a str>,
        chunks: &mut Vec<&'a Entry>,
    ) {
        for name in &entry.imports {
            let Some(chunk) = self.entries.get(name) else {
                continue;
            };
            if !seen.insert(&chunk.file) {
                continue;
            }
            self.import_chunks_for(chunk, seen, chunks);
            chunks.push(chunk);
        }
    }

    pub fn resolve_entries_with_integrity(
        &self,
        config: &Config,
        names: &[&str],
        entry_type: Option<EntryType>,
    ) -> Result<std::sync::Arc<ResolvedEntries>, Error> {
        let key = (
            names.iter().map(|name| (*name).to_owned()).collect(),
            entry_type,
        );
        if let Some(resolved) = self.resolved_entries().get(&key) {
            return Ok(resolved.clone());
        }
        let resolved = std::sync::Arc::new(self.resolve_entries(config, names, entry_type)?);
        self.resolved_entries().insert(key, resolved.clone());
        Ok(resolved)
    }

    /// The tags rendered for `key`, rendering them on the first call. A failed render is
    /// not kept.
    pub fn rendered_tags(
        &self,
        key: String,
        render: impl FnOnce() -> Result<String, Error>,
    ) -> Result<std::sync::Arc<str>, Error> {
        let rendered = || {
            self.rendered
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
        };
        if let Some(tags) = rendered().get(&key) {
            return Ok(tags.clone());
        }
        let tags: std::sync::Arc<str> = render()?.into();
        rendered().insert(key, tags.clone());
        Ok(tags)
    }

    fn resolved_entries(
        &self,
    ) -> std::sync::MutexGuard<
        '_,
        std::collections::HashMap<ResolvedKey, std::sync::Arc<ResolvedEntries>>,
    > {
        self.resolved
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn resolve_entries(
        &self,
        config: &Config,
        names: &[&str],
        entry_type: Option<EntryType>,
    ) -> Result<ResolvedEntries, Error> {
        let mut entries = Vec::with_capacity(names.len());
        for name in names {
            entries.push(self.lookup(config, name, entry_type)?);
        }

        let scripts = entries
            .iter()
            .map(|entry| Asset {
                file: entry.file.clone(),
                integrity: entry.integrity.clone(),
            })
            .collect();

        let mut chunks: Vec<&Entry> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for entry in &entries {
            self.import_chunks_for(entry, &mut seen, &mut chunks);
        }

        let imports = chunks
            .iter()
            .map(|chunk| Asset {
                file: chunk.file.clone(),
                integrity: chunk.integrity.clone(),
            })
            .collect::<indexmap::IndexSet<_>>()
            .into_iter()
            .collect();

        let stylesheets = entries
            .iter()
            .chain(chunks.iter().copied())
            .flat_map(|entry| entry.css.iter().cloned())
            .collect::<indexmap::IndexSet<_>>()
            .into_iter()
            .collect();

        Ok(ResolvedEntries {
            scripts,
            imports,
            stylesheets,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EntryType {
    Javascript,
    Stylesheet,
    Typescript,
}

impl EntryType {
    fn extension(self) -> &'static str {
        match self {
            EntryType::Javascript => "js",
            EntryType::Stylesheet => "css",
            EntryType::Typescript => "ts",
        }
    }
}

pub fn resolve_entry_name(
    config: &Config,
    name: &str,
    entry_type: Option<EntryType>,
) -> Result<String, Error> {
    let name = with_file_extension(name, entry_type);

    if name.starts_with('.') {
        return Err(Error::RelativeName(name));
    }
    if let Some(rest) = name.strip_prefix("~/") {
        if !rest.is_empty() {
            return Ok(rest.to_owned());
        }
    }
    if let Some(rest) = name.strip_prefix('/') {
        if !rest.is_empty() {
            return Ok(resolve_absolute_entry(config, rest));
        }
    }
    Ok(if name.contains('/') {
        name
    } else {
        join_path(&config.entrypoints_dir, &name)
    })
}

fn with_file_extension(name: &str, entry_type: Option<EntryType>) -> String {
    let Some(entry_type) = entry_type else {
        return name.to_owned();
    };
    if extname(name).is_empty() {
        format!("{name}.{}", entry_type.extension())
    } else {
        name.to_owned()
    }
}

fn extname(path: &str) -> String {
    let base = path.rsplit('/').next().unwrap_or(path);
    let Some(index) = base.rfind('.') else {
        return String::new();
    };
    let stem = &base[..index];
    if stem.is_empty() || stem.chars().all(|c| c == '.') {
        return String::new();
    }
    base[index..].to_owned()
}

fn resolve_absolute_entry(config: &Config, name: &str) -> String {
    let absolute = join_path(&config.root, name);
    let base = format!("{}/", config.vite_root_dir());
    match absolute.strip_prefix(&base) {
        Some(relative) => relative.to_owned(),
        None => absolute,
    }
}

fn ruby_truthy(value: Option<&serde_json::Value>) -> bool {
    !matches!(
        value,
        None | Some(serde_json::Value::Null | serde_json::Value::Bool(false))
    )
}

fn prefix_vite_asset(config: &Config, path: &str) -> String {
    join_path(&join_path("/", &config.public_output_dir), path)
}

fn join_path(left: &str, right: &str) -> String {
    if left.is_empty() {
        return right.to_owned();
    }
    if left == "/" {
        return format!("/{}", right.trim_start_matches('/'));
    }
    format!(
        "{}/{}",
        left.trim_end_matches('/'),
        right.trim_start_matches('/')
    )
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
            build_command: DEFAULT_BUILD_COMMAND.to_owned(),
        }
    }

    #[test]
    fn auto_build_and_the_build_command_come_from_vite_yml_per_environment() {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir(root.path().join("config")).unwrap();
        std::fs::write(
            root.path().join("config/vite.yml"),
            include_str!("../../../../config/vite.yml"),
        )
        .unwrap();
        let env = crate::config::env::from_pairs(&[]);
        let resolve = |rails_env| Config::resolve(&env, rails_env, &root.path().to_string_lossy());
        let test = resolve(crate::config::RailsEnv::Test);
        assert!(test.auto_build);
        assert_eq!(test.build_command, "bun run build:production");
        let production = resolve(crate::config::RailsEnv::Production);
        assert!(!production.auto_build);
        assert_eq!(production.build_command, "bun run build:production");

        let unconfigured = tempfile::tempdir().unwrap();
        let defaults = Config::resolve(
            &env,
            crate::config::RailsEnv::Production,
            &unconfigured.path().to_string_lossy(),
        );
        assert!(!defaults.auto_build);
        assert_eq!(defaults.build_command, DEFAULT_BUILD_COMMAND);
    }

    fn building_config(root: &std::path::Path, auto_build: bool) -> Config {
        Config {
            root: root.to_string_lossy().into_owned(),
            auto_build,
            build_command: concat!(
                "echo started >> builds.log && echo '  ' && echo warning >&2 && ",
                "mkdir -p public/packs/.vite && ",
                r#"printf '{"entrypoints/application.ts":{"file":"assets/application-a.js","name":"application","src":"entrypoints/application.ts","isEntry":true}}' > public/packs/.vite/manifest.json && "#,
                "printf '{}' > public/packs/.vite/manifest-assets.json"
            )
            .to_owned(),
            ..config()
        }
    }

    fn builds(root: &std::path::Path) -> usize {
        std::fs::read_to_string(root.join("builds.log"))
            .map(|log| log.lines().count())
            .unwrap_or(0)
    }

    #[tokio::test]
    async fn a_missing_manifest_is_built_once_when_auto_build_is_on() {
        let root = tempfile::tempdir().unwrap();
        let config = building_config(root.path(), true);

        let manifest = config.load_manifest_or_build().await;
        assert_eq!(builds(root.path()), 1);
        assert_eq!(
            manifest.virtual_path_for("application").unwrap(),
            "/packs/assets/application-a.js"
        );

        let manifest = config.load_manifest_or_build().await;
        assert_eq!(
            builds(root.path()),
            1,
            "both files exist, so no second build"
        );
        assert_eq!(
            manifest.virtual_path_for("application").unwrap(),
            "/packs/assets/application-a.js"
        );
    }

    #[tokio::test]
    async fn one_missing_manifest_file_is_enough_to_build() {
        let root = tempfile::tempdir().unwrap();
        let config = building_config(root.path(), true);
        config.load_manifest_or_build().await;
        std::fs::remove_file(root.path().join("public/packs/.vite/manifest-assets.json")).unwrap();

        config.load_manifest_or_build().await;
        assert_eq!(builds(root.path()), 2);
    }

    #[tokio::test]
    async fn a_missing_manifest_is_not_built_without_auto_build() {
        let root = tempfile::tempdir().unwrap();
        let config = building_config(root.path(), false);

        let manifest = config.load_manifest_or_build().await;
        assert_eq!(builds(root.path()), 0);
        assert_eq!(
            manifest.virtual_path_for("application"),
            Err(Error::MissingEntrypoint("application".into()))
        );
    }

    #[tokio::test]
    async fn a_failed_build_reports_its_status_and_leaves_the_manifest_empty() {
        let root = tempfile::tempdir().unwrap();
        let config = Config {
            build_command: "echo broken >&2; exit 3".to_owned(),
            ..building_config(root.path(), true)
        };

        assert_eq!(config.build().await.unwrap().code(), Some(3));
        let manifest = config.load_manifest_or_build().await;
        assert_eq!(
            manifest.virtual_path_for("application"),
            Err(Error::MissingEntrypoint("application".into()))
        );
    }

    #[test]
    fn the_manifest_paths_are_both_vite_files() {
        assert_eq!(
            config().known_manifest_paths(),
            [
                "/srv/mastodon/public/packs/.vite/manifest.json".to_owned(),
                "/srv/mastodon/public/packs/.vite/manifest-assets.json".to_owned(),
            ]
        );
    }

    #[test]
    fn a_nested_name_is_used_as_is_and_a_flat_one_becomes_an_entrypoint() {
        let config = config();
        assert_eq!(
            resolve_entry_name(&config, "images/preview.png", None).unwrap(),
            "images/preview.png"
        );
        assert_eq!(
            resolve_entry_name(&config, "nosuchentry.png", None).unwrap(),
            "entrypoints/nosuchentry.png"
        );
    }

    #[test]
    fn the_type_supplies_an_extension_only_when_there_is_none() {
        let config = config();
        assert_eq!(
            resolve_entry_name(&config, "application", Some(EntryType::Javascript)).unwrap(),
            "entrypoints/application.js"
        );
        assert_eq!(
            resolve_entry_name(&config, "application.js", None).unwrap(),
            "entrypoints/application.js"
        );
        assert_eq!(
            resolve_entry_name(&config, "base", Some(EntryType::Stylesheet)).unwrap(),
            "entrypoints/base.css"
        );
    }

    #[test]
    fn explicit_prefixes_are_re_expressed_against_their_roots() {
        let config = config();
        assert_eq!(
            resolve_entry_name(&config, "~/styles/entrypoints/base.scss", None).unwrap(),
            "styles/entrypoints/base.scss"
        );
        assert_eq!(
            resolve_entry_name(
                &config,
                "/app/styles/entrypoints/base.scss",
                None
            )
            .unwrap(),
            "styles/entrypoints/base.scss"
        );
    }

    #[test]
    fn a_relative_name_is_an_argument_error() {
        assert_eq!(
            resolve_entry_name(&config(), "./relative.png", None),
            Err(Error::RelativeName("./relative.png".into()))
        );
    }

    #[test]
    fn the_manifest_file_is_prefixed_at_load_time() {
        let raw = r#"{"images/preview.png":{"file":"assets/preview-abc123.png"}}"#;
        let manifest = Manifest::load(&config(), &[raw]);
        assert_eq!(
            manifest.file("images/preview.png"),
            Some("/packs/assets/preview-abc123.png")
        );
        assert_eq!(
            manifest
                .path_for(&config(), "images/preview.png", None)
                .unwrap(),
            "/packs/assets/preview-abc123.png"
        );
    }

    #[test]
    fn integrity_travels_with_the_entry_its_imports_and_its_stylesheets() {
        let raw = r#"{
            "entrypoints/application.js": {
                "file": "assets/application-a.js",
                "integrity": "sha384-app",
                "css": ["assets/application-a.css"],
                "imports": ["_common-b.js"]
            },
            "_common-b.js": {
                "file": "assets/common-b.js",
                "integrity": "sha384-common",
                "css": ["assets/common-b.css"],
                "imports": ["_deep-c.js"]
            },
            "_deep-c.js": { "file": "assets/deep-c.js" },
            "polyfills-d.js": {
                "file": "assets/polyfills-d.js",
                "integrity": "sha384-poly",
                "name": "polyfills",
                "isEntry": true
            }
        }"#;
        let manifest = Manifest::load(&config(), &[raw]);

        let resolved = manifest
            .resolve_entries_with_integrity(
                &config(),
                &["application"],
                Some(EntryType::Javascript),
            )
            .unwrap();

        assert_eq!(
            resolved.scripts,
            vec![Asset {
                file: "/packs/assets/application-a.js".into(),
                integrity: Some("sha384-app".into()),
            }]
        );
        assert_eq!(
            resolved.imports,
            vec![
                Asset {
                    file: "/packs/assets/deep-c.js".into(),
                    integrity: None,
                },
                Asset {
                    file: "/packs/assets/common-b.js".into(),
                    integrity: Some("sha384-common".into()),
                },
            ]
        );
        assert_eq!(
            resolved.stylesheets,
            vec![
                "/packs/assets/application-a.css".to_owned(),
                "/packs/assets/common-b.css".to_owned(),
            ]
        );
        assert_eq!(
            manifest.integrity_hash_for_file("/packs/assets/common-b.css"),
            None
        );
        assert_eq!(
            manifest.integrity_hash_for_file("/packs/assets/common-b.js"),
            Some("sha384-common")
        );
        assert_eq!(
            manifest
                .virtual_path_and_integrity_for("polyfills")
                .unwrap(),
            Asset {
                file: "/packs/assets/polyfills-d.js".into(),
                integrity: Some("sha384-poly".into()),
            }
        );
        assert_eq!(
            manifest.virtual_path_for("nosuch"),
            Err(Error::MissingEntrypoint("nosuch".into()))
        );
    }

    #[test]
    fn virtual_names_come_from_entrypoints_and_locales_in_the_manifest() {
        // Shaped like a Mastodon 5 `vite build`: the theme stylesheet is keyed by its
        // source and named `themes/default`, and no separate name lookup file exists.
        let manifest = r#"{
            "styles/application.scss": {
                "file": "assets/themes/default-a.css",
                "name": "themes/default",
                "src": "styles/application.scss",
                "isEntry": true,
                "integrity": "sha384-theme"
            },
            "mastodon/locales/fr.json": {
                "file": "assets/fr-b.js",
                "name": "fr",
                "src": "mastodon/locales/fr.json"
            },
            "_chunk-c.js": { "file": "assets/chunk-c.js", "name": "chunk" },
            "entrypoints/off.ts": {
                "file": "assets/off-d.js",
                "name": "off",
                "isEntry": false
            }
        }"#;
        let assets =
            r#"{"images/preview.png":{"file":"assets/preview-e.png","integrity":"sha384-img"}}"#;
        let manifest = Manifest::load(&config(), &[manifest, assets]);

        assert_eq!(
            manifest
                .virtual_path_and_integrity_for("themes/default")
                .unwrap(),
            Asset {
                file: "/packs/assets/themes/default-a.css".into(),
                integrity: Some("sha384-theme".into()),
            }
        );
        assert_eq!(
            manifest.virtual_path_for("fr").unwrap(),
            "/packs/assets/fr-b.js"
        );
        for name in ["chunk", "off", "images/preview.png"] {
            assert_eq!(
                manifest.virtual_path_for(name),
                Err(Error::MissingEntrypoint(name.into())),
                "{name}"
            );
        }
        assert_eq!(
            manifest.file("images/preview.png"),
            Some("/packs/assets/preview-e.png")
        );
    }

    #[test]
    fn a_missing_entry_reports_the_resolved_name() {
        let manifest = Manifest::load(&config(), &[]);
        assert_eq!(
            manifest.path_for(&config(), "nosuch", Some(EntryType::Javascript)),
            Err(Error::MissingEntrypoint("entrypoints/nosuch.js".into()))
        );
    }
}
