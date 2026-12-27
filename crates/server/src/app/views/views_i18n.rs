pub use mastodon_data::views_i18n_data::*;

use crate::error::{AppError, AppResult};
use crate::vendor::action_view::{self, AttrValue, Content};

/// A locale's translation, else English's. Every locale's values were resolved through its
/// fallbacks, so the table keeps only those that differ from English (`gen_views_i18n.rb`).
fn find(locale: &str, key: &str) -> Option<&'static str> {
    find_index(locale, VIEW_TRANSLATIONS.keys.position(key)?)
}

fn find_index(locale: &str, key: u32) -> Option<&'static str> {
    VIEW_TRANSLATIONS
        .get_index(locale, key)
        .or_else(|| VIEW_TRANSLATIONS.get_index("en", key))
}

pub fn t(locale: &str, key: &str) -> &'static str {
    find(locale, key).unwrap_or_default()
}

/// A view's `t(key)` of a key that may have no translation (not an `_html` one), as HTML: the
/// escaped translation, or ActionView's missing-translation span. The span is titled with the
/// normalized key and shows its last segment titleized.
///
/// A blank key raises `I18n::ArgumentError`. So does one of only separators here, which I18n
/// would answer with the locale's whole tree.
pub fn translate(locale: &str, key: &str) -> AppResult<String> {
    translate_with(locale, key, &[])
}

/// `translate` with interpolation options, which the missing-translation title lists.
pub fn translate_with(locale: &str, key: &str, options: &[(&str, &str)]) -> AppResult<String> {
    if let Some(translation) = find(locale, key) {
        return Ok(Content::text(crate::vendor::i18n::interpolate(translation, options)).render());
    }
    // `I18n.normalize_keys(locale, key, nil)`
    let segments: Vec<String> = key
        .split('.')
        .filter(|segment| !segment.is_empty())
        .map(normalize_key_segment)
        .collect();
    let Some(last) = segments.last() else {
        return Err(AppError::Internal(format!(
            "I18n::ArgumentError: cannot translate {key:?}"
        )));
    };
    Ok(action_view::content_tag(
        "span",
        Some(&Content::text(crate::vendor::active_model_i18n::titleize(
            last,
        ))),
        &[
            ("class".to_owned(), AttrValue::str("translation_missing")),
            (
                "title".to_owned(),
                AttrValue::str(format!(
                    "translation missing: {locale}.{}{}",
                    segments.join("."),
                    options
                        .iter()
                        .map(|(name, value)| format!(", {name}: {value}"))
                        .collect::<String>()
                )),
            ),
        ],
    ))
}

/// A view's `t(key, **options)` of an `_html` key: the translation with its interpolations
/// escaped, or ActionView's missing-translation span.
pub fn translate_html_with(locale: &str, key: &str, options: &[(&str, &str)]) -> AppResult<String> {
    match find(locale, key) {
        Some(translation) => {
            let escaped: Vec<(&str, String)> = options
                .iter()
                .map(|(name, value)| (*name, action_view::escape_once_html(value)))
                .collect();
            Ok(crate::vendor::i18n::interpolate(translation, &escaped))
        }
        None => translate_with(locale, key, options),
    }
}

/// What a view's `t(key)` of a key that is not `_html` returns: the translation as I18n gives
/// it, unescaped, or ActionView's missing-translation span. A template escapes the former when
/// it outputs it.
pub fn translate_raw(locale: &str, key: &str) -> AppResult<String> {
    match find(locale, key) {
        Some(translation) => Ok(translation.to_owned()),
        None => translate(locale, key),
    }
}

/// A view's `t(key, **options)` of an `_html` key whose interpolations are `html_safe`, so they
/// are inserted as they are.
pub fn translate_html_with_safe(
    locale: &str,
    key: &str,
    options: &[(&str, &str)],
) -> AppResult<String> {
    match find(locale, key) {
        Some(translation) => Ok(crate::vendor::i18n::interpolate(translation, options)),
        None => translate_with(locale, key, options),
    }
}

/// `I18n.t(key, **options)`: the translation, interpolated, or I18n's missing-translation text.
pub fn i18n_t_with(locale: &str, key: &str, options: &[(&str, &str)]) -> String {
    match find(locale, key) {
        Some(translation) => crate::vendor::i18n::interpolate(translation, options),
        None => format!("Translation missing: {locale}.{key}"),
    }
}

/// `I18n.normalize_key` turns a segment matching `/\A[-+]?([1-9]\d*|0)\z/` into its Integer.
fn normalize_key_segment(segment: &str) -> String {
    let digits = segment.strip_prefix(['-', '+']).unwrap_or(segment);
    let integer = digits == "0"
        || (digits.starts_with(|digit: char| ('1'..='9').contains(&digit))
            && digits.bytes().all(|byte| byte.is_ascii_digit()));
    if integer && !(segment.starts_with('-') && digits != "0") {
        digits.to_owned()
    } else {
        segment.to_owned()
    }
}

pub fn title(locale: &str, key: &str) -> String {
    format!(
        "{}\n",
        crate::vendor::action_view::escape_once_html(t(locale, key))
    )
}

/// `content_for :page_title, t(key, name: name)`: the escaped title line.
pub fn name_title(locale: &str, key: &str, name: &str) -> String {
    format!(
        "{}\n",
        crate::vendor::action_view::escape_once_html(&t_with(locale, key, &[("name", name)]))
    )
}

pub fn t_with(locale: &str, key: &str, replacements: &[(&str, &str)]) -> String {
    crate::vendor::i18n::interpolate(t(locale, key), replacements)
}

pub fn t_count_or(locale: &str, key: &str, count: i64) -> String {
    let plural = t_count(locale, key, count);
    if plural.is_empty() {
        t(locale, key).replace("%{count}", &count.to_string())
    } else {
        plural
    }
}

pub fn t_count(locale: &str, key: &str, count: i64) -> String {
    // The packed table keys each form as `key.form`; forms hold no dot.
    let find =
        |locale: &str, form: &str| VIEW_PLURAL_TRANSLATIONS.get(locale, &format!("{key}.{form}"));
    let form = crate::vendor::i18n_pluralization::key(locale, count);
    // `I18n::Backend::Pluralization` answers a count of 0 with a `zero` entry when there is one.
    let zero = || (count == 0).then(|| find(locale, "zero")).flatten();
    let text = zero()
        .or_else(|| find(locale, form))
        .or_else(|| find(locale, "other"))
        .or_else(|| find("en", crate::vendor::i18n_pluralization::key("en", count)))
        .or_else(|| find("en", "other"))
        .unwrap_or_default();
    text.replace("%{count}", &count.to_string())
}

/// A node of a translation subtree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Node {
    Leaf(&'static str),
    Tree(Vec<(String, Node)>),
}

/// `I18n.t(prefix)` when the key names a Hash: the entries under `prefix` in key order, from the
/// first locale of the fallback chain that has the key. Fallbacks do not merge a Hash with `en`,
/// so a partly translated locale lists only its own entries. Those Hashes are in `VIEW_SUBTREES`
/// (`SUBTREES` in `gen_views_i18n.rb`); any other locale's Hash has every one of English's keys,
/// so looking each of them up gives it back.
pub fn subtree(locale: &str, prefix: &str) -> Option<Vec<(String, Node)>> {
    let mut leaves = leaves_under(VIEW_SUBTREES.keys, prefix, |index| {
        VIEW_SUBTREES.get_index(locale, index)
    });
    if leaves.is_empty() {
        leaves = leaves_under(VIEW_TRANSLATIONS.keys, prefix, |index| {
            find_index(locale, index)
        });
    }
    if leaves.is_empty() {
        return None;
    }
    let mut tree: Vec<(String, Node)> = Vec::new();
    for (path, value) in leaves {
        insert(&mut tree, path, value);
    }
    Some(tree)
}

/// The keys under `prefix.` in `keys`, without the prefix, with the values `lookup` finds for them.
fn leaves_under(
    keys: mastodon_data::PackedStrs,
    prefix: &str,
    lookup: impl Fn(u32) -> Option<&'static str>,
) -> Vec<(&'static str, &'static str)> {
    let start = format!("{prefix}.");
    (keys.lower_bound(&start)..keys.len())
        .map_while(|index| {
            let key = keys.get(index).filter(|key| key.starts_with(&start))?;
            Some((index, key))
        })
        .filter_map(|(index, key)| {
            let value = lookup(u32::try_from(index).ok()?)?;
            Some((&key[start.len()..], value))
        })
        .collect()
}

fn insert(tree: &mut Vec<(String, Node)>, path: &str, value: &'static str) {
    match path.split_once('.') {
        None => tree.push((path.to_owned(), Node::Leaf(value))),
        Some((head, rest)) => {
            if !matches!(tree.last(), Some((key, Node::Tree(_))) if key == head) {
                tree.push((head.to_owned(), Node::Tree(Vec::new())));
            }
            if let Some((_, Node::Tree(children))) = tree.last_mut() {
                insert(children, rest, value);
            }
        }
    }
}

/// A subtree as `Hash#to_json`, which a tag's `data-*` attribute value gets.
pub fn subtree_json(tree: &[(String, Node)]) -> String {
    fn value(tree: &[(String, Node)]) -> serde_json::Value {
        serde_json::Value::Object(
            tree.iter()
                .map(|(key, node)| {
                    let node = match node {
                        Node::Leaf(text) => serde_json::Value::String((*text).to_owned()),
                        Node::Tree(children) => value(children),
                    };
                    (key.clone(), node)
                })
                .collect(),
        )
    }
    crate::vendor::active_support_json::encode(&value(tree))
}

/// A subtree as `Hash#inspect` (Ruby 3.4+), which a view's `to_s` of it renders.
pub fn subtree_inspect(tree: &[(String, Node)]) -> String {
    let entries: Vec<String> = tree
        .iter()
        .map(|(key, node)| {
            let simple = key
                .strip_suffix(['?', '!'])
                .unwrap_or(key)
                .chars()
                .enumerate()
                .all(|(index, character)| {
                    character == '_'
                        || character.is_ascii_alphabetic()
                        || (index > 0 && character.is_ascii_digit())
                })
                && !key.is_empty();
            let key = if simple {
                format!("{key}:")
            } else {
                format!("{}:", crate::vendor::ruby_string::inspect(key))
            };
            let node = match node {
                Node::Leaf(text) => crate::vendor::ruby_string::inspect(text),
                Node::Tree(children) => subtree_inspect(children),
            };
            format!("{key} {node}")
        })
        .collect();
    format!("{{{}}}", entries.join(", "))
}
