use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use crate::error::{AppError, AppResult};

pub use mastodon_data::PluralTable;
pub fn lookup_plural(
    table: PluralTable,
    locale: &str,
    key: &str,
    form: &str,
) -> Option<&'static str> {
    let translations = table
        .binary_search_by(|entry| entry.0.cmp(locale))
        .ok()
        .map(|index| table[index].1)?;
    translations
        .binary_search_by(|entry| entry.0.cmp(key).then_with(|| entry.1.cmp(form)))
        .ok()
        .map(|index| translations[index].2)
}

pub fn interpolate<V: AsRef<str>>(template: &str, replacements: &[(&str, V)]) -> String {
    let mut output = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find("%{") {
        let tail = &rest[start + 2..];
        let Some(end) = tail.find('}') else {
            break;
        };
        let name = &tail[..end];
        let Some(value) = replacements
            .iter()
            .find(|(candidate, _)| *candidate == name)
            .map(|(_, value)| value.as_ref())
        else {
            output.push_str(&rest[..start + 2]);
            rest = tail;
            continue;
        };
        output.push_str(&rest[..start]);
        output.push_str(value);
        rest = &tail[end + 1..];
    }
    output.push_str(rest);
    output
}

type LocaleCache = Mutex<HashMap<PathBuf, Arc<serde_yaml::Value>>>;

static RAILS_LOCALES: OnceLock<LocaleCache> = OnceLock::new();

fn rails_locales() -> std::sync::MutexGuard<'static, HashMap<PathBuf, Arc<serde_yaml::Value>>> {
    RAILS_LOCALES
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|error| error.into_inner())
}

fn read_locale_file(path: &Path) -> AppResult<serde_yaml::Value> {
    let source = std::fs::read_to_string(path)
        .map_err(|error| AppError::Internal(format!("{}: {error}", path.display())))?;
    serde_yaml::from_str(&source).map_err(|error| AppError::Internal(error.to_string()))
}

fn locales_directory(rails_root: &Path) -> PathBuf {
    rails_root.join("config").join("locales")
}

fn cached_rails_locale(rails_root: &Path, locale: &str) -> Option<Arc<serde_yaml::Value>> {
    rails_locales()
        .get(&locales_directory(rails_root).join(locale))
        .cloned()
}

fn rails_locale(rails_root: &Path, locale: &str) -> AppResult<Arc<serde_yaml::Value>> {
    if let Some(value) = cached_rails_locale(rails_root, locale) {
        return Ok(value);
    }
    let directory = locales_directory(rails_root);
    let mut merged = serde_yaml::Value::Mapping(Default::default());
    for path in locale_paths(&directory, locale)? {
        merge(&mut merged, read_locale_file(&path)?);
    }
    Ok(Arc::clone(
        rails_locales()
            .entry(directory.join(locale))
            .or_insert_with(|| Arc::new(merged)),
    ))
}

fn locale_paths(directory: &Path, locale: &str) -> AppResult<Vec<PathBuf>> {
    let suffix = format!(".{locale}.yml");
    let exact = format!("{locale}.yml");
    let mut paths = std::fs::read_dir(directory)
        .map_err(|error| AppError::Internal(format!("{}: {error}", directory.display())))?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name == exact || name.ends_with(&suffix))
                && path.is_file()
        })
        .collect::<Vec<_>>();
    paths.sort();
    Ok(paths)
}

fn merge(target: &mut serde_yaml::Value, source: serde_yaml::Value) {
    match (target, source) {
        (serde_yaml::Value::Mapping(target), serde_yaml::Value::Mapping(source)) => {
            for (key, value) in source {
                match target.get_mut(&key) {
                    Some(target) => merge(target, value),
                    None => {
                        target.insert(key, value);
                    }
                }
            }
        }
        (target, source) => *target = source,
    }
}

#[derive(Debug, Clone)]
pub struct Translations {
    locale: String,
    localized: Arc<serde_yaml::Value>,
    english: Arc<serde_yaml::Value>,
}

impl Translations {
    pub fn load(rails_root: &Path, locale: &str) -> AppResult<Self> {
        let english = rails_locale(rails_root, "en")?;
        let localized = if locale == "en" {
            english.clone()
        } else {
            rails_locale(rails_root, locale)?
        };
        Ok(Self {
            locale: locale.to_owned(),
            localized,
            english,
        })
    }

    pub async fn load_detached(rails_root: &Path, locale: &str) -> AppResult<Self> {
        if let Some(translations) = Self::cached(rails_root, locale) {
            return Ok(translations);
        }
        let (rails_root, locale) = (rails_root.to_path_buf(), locale.to_owned());
        crate::app::lib::request::detached(move || Self::load(&rails_root, &locale)).await
    }

    fn cached(rails_root: &Path, locale: &str) -> Option<Self> {
        let english = cached_rails_locale(rails_root, "en")?;
        let localized = if locale == "en" {
            english.clone()
        } else {
            cached_rails_locale(rails_root, locale)?
        };
        Some(Self {
            locale: locale.to_owned(),
            localized,
            english,
        })
    }

    pub fn locale(&self) -> &str {
        &self.locale
    }

    pub fn localized_value(&self, path: &[&str]) -> Option<&serde_yaml::Value> {
        document_value(&self.localized, &self.locale, path)
    }

    pub fn english_value(&self, path: &[&str]) -> Option<&serde_yaml::Value> {
        document_value(&self.english, "en", path)
    }

    pub fn get(&self, path: &[&str]) -> Option<&str> {
        self.localized_value(path)
            .and_then(serde_yaml::Value::as_str)
            .or_else(|| self.english_value(path)?.as_str())
    }

    pub fn missing(&self, path: &[&str]) -> String {
        format!("Translation missing: {}.{}", self.locale, path.join("."))
    }

    pub fn text(&self, path: &[&str]) -> String {
        self.get(path)
            .map(str::to_owned)
            .unwrap_or_else(|| self.missing(path))
    }

    pub fn text_or(&self, path: &[&str], default: &str) -> String {
        self.get(path).unwrap_or(default).to_owned()
    }

    pub fn list(&self, path: &[&str]) -> Vec<String> {
        self.localized_value(path)
            .or_else(|| self.english_value(path))
            .and_then(serde_yaml::Value::as_sequence)
            .map(|values| {
                values
                    .iter()
                    .map(|value| value.as_str().unwrap_or_default().to_owned())
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn plural_text(&self, path: &[&str], count: i64) -> String {
        let fallback = if count == 1 { "one" } else { "other" };
        let category =
            crate::vendor::number_helper::plural_category_for_locale(&self.locale, count)
                .unwrap_or(fallback);
        let at = |key: &'static str| [path, &[key]].concat();
        let localized = |key| self.localized_value(&at(key))?.as_str();
        let english = |key| self.english_value(&at(key))?.as_str();
        localized(category)
            .or_else(|| localized("other"))
            .or_else(|| english(fallback))
            .or_else(|| english("other"))
            .map(str::to_owned)
            .unwrap_or_else(|| self.missing(path))
    }
}

fn document_value<'a>(
    document: &'a serde_yaml::Value,
    locale: &str,
    path: &[&str],
) -> Option<&'a serde_yaml::Value> {
    let mut value = document.get(locale)?;
    for key in path {
        value = value.get(*key)?;
    }
    Some(value)
}
