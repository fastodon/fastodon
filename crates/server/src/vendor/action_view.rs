#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Content {
    Text(String),
    Safe(String),
}

impl Content {
    pub fn text(value: impl Into<String>) -> Self {
        Content::Text(value.into())
    }

    pub fn safe(value: impl Into<String>) -> Self {
        Content::Safe(value.into())
    }

    pub fn render(&self) -> String {
        match self {
            Content::Text(value) => escape_once_html(value),
            Content::Safe(value) => value.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum AttrValue {
    Str(String),
    Safe(String),
    Boolean(bool),
    Nil,
    List(Vec<String>),
    Conditional(Vec<(String, bool)>),
}

impl AttrValue {
    pub fn str(value: impl Into<String>) -> Self {
        AttrValue::Str(value.into())
    }

    pub fn safe(value: impl Into<String>) -> Self {
        AttrValue::Safe(value.into())
    }
}

pub const BOOLEAN_ATTRIBUTES: [&str; 44] = [
    "allowfullscreen",
    "allowpaymentrequest",
    "async",
    "autofocus",
    "autoplay",
    "checked",
    "compact",
    "controls",
    "declare",
    "default",
    "defaultchecked",
    "defaultmuted",
    "defaultselected",
    "defer",
    "disabled",
    "enabled",
    "formnovalidate",
    "hidden",
    "indeterminate",
    "inert",
    "ismap",
    "itemscope",
    "loop",
    "multiple",
    "muted",
    "nohref",
    "nomodule",
    "noresize",
    "noshade",
    "novalidate",
    "nowrap",
    "open",
    "pauseonexit",
    "playsinline",
    "readonly",
    "required",
    "reversed",
    "scoped",
    "seamless",
    "selected",
    "sortable",
    "truespeed",
    "typemustmatch",
    "visible",
];

fn is_boolean_attribute(name: &str) -> bool {
    BOOLEAN_ATTRIBUTES.contains(&name)
}

pub fn escape_once_html(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for character in value.chars() {
        match character {
            '&' => out.push_str("&amp;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            other => out.push(other),
        }
    }
    out
}

fn render_attribute(name: &str, value: &AttrValue) -> Option<String> {
    let rendered = match value {
        AttrValue::Nil => return None,
        AttrValue::Boolean(true) if is_boolean_attribute(name) => name.to_owned(),
        AttrValue::Boolean(false) if is_boolean_attribute(name) => return None,
        AttrValue::Boolean(flag) => flag.to_string(),
        AttrValue::Str(value) => value.clone(),
        AttrValue::Safe(value) => {
            return Some(format!("{name}=\"{}\"", value.replace('"', "&quot;")));
        }
        AttrValue::List(items) => {
            if items.is_empty() {
                return None;
            }
            items.join(" ")
        }
        AttrValue::Conditional(pairs) => {
            let kept: Vec<&str> = pairs
                .iter()
                .filter(|(_, on)| *on)
                .map(|(key, _)| key.as_str())
                .collect();
            if kept.is_empty() {
                return None;
            }
            kept.join(" ")
        }
    };
    Some(format!("{name}=\"{}\"", escape_once_html(&rendered)))
}

pub fn data_attributes(pairs: &[(&str, AttrValue)]) -> Vec<(String, AttrValue)> {
    pairs
        .iter()
        .filter(|(_, value)| !matches!(value, AttrValue::Nil))
        .map(|(key, value)| (format!("data-{}", key.replace('_', "-")), value.clone()))
        .collect()
}

fn render_attributes(attributes: &[(String, AttrValue)]) -> String {
    attributes
        .iter()
        .filter_map(|(name, value)| render_attribute(name, value))
        .map(|rendered| format!(" {rendered}"))
        .collect()
}

pub fn tag(name: &str, content: Option<&Content>, attributes: &[(String, AttrValue)]) -> String {
    format!(
        "<{name}{}>{}</{name}>",
        render_attributes(attributes),
        content.map(Content::render).unwrap_or_default()
    )
}

pub fn void(name: &str, attributes: &[(String, AttrValue)]) -> String {
    format!("<{name}{}>", render_attributes(attributes))
}

pub fn self_closing(name: &str, attributes: &[(String, AttrValue)]) -> String {
    format!("<{name}{} />", render_attributes(attributes))
}

/// The `authenticity_token` hidden input `form_with` adds.
pub fn authenticity_token_field(token: &str) -> String {
    self_closing(
        "input",
        &[
            ("type".to_owned(), AttrValue::str("hidden")),
            ("name".to_owned(), AttrValue::str("authenticity_token")),
            ("value".to_owned(), AttrValue::str(token)),
        ],
    )
}

pub fn hidden_field_tag(name: &str, value: Option<&str>) -> String {
    let mut attributes = vec![
        ("type".to_owned(), AttrValue::str("hidden")),
        ("name".to_owned(), AttrValue::str(name)),
        ("id".to_owned(), AttrValue::str(name)),
    ];
    if let Some(value) = value {
        attributes.push(("value".to_owned(), AttrValue::str(value)));
    }
    self_closing("input", &attributes)
}

pub fn builder_hidden_field(name: &str, value: Option<&str>) -> String {
    let mut attributes = Vec::with_capacity(4);
    if let Some(value) = value {
        attributes.push(("value".to_owned(), AttrValue::str(value)));
    }
    attributes.extend([
        ("type".to_owned(), AttrValue::str("hidden")),
        ("name".to_owned(), AttrValue::str(name)),
        ("id".to_owned(), AttrValue::str(name)),
    ]);
    self_closing("input", &attributes)
}

pub use crate::vendor::hex::url_encode;

pub fn mail_to(email_address: &str, attributes: &[(String, AttrValue)]) -> String {
    let href = format!("mailto:{}", url_encode(email_address).replace("%40", "@"));
    let mut rendered: Vec<(String, AttrValue)> = attributes.to_vec();
    rendered.push(("href".to_owned(), AttrValue::Str(href)));
    tag("a", Some(&Content::text(email_address)), &rendered)
}

pub fn content_tag(
    name: &str,
    content: Option<&Content>,
    attributes: &[(String, AttrValue)],
) -> String {
    tag(name, content, attributes)
}

pub fn button_tag(content: &Content, attributes: &[(String, AttrValue)]) -> String {
    let mut merged: Vec<(String, AttrValue)> = vec![
        ("name".to_owned(), AttrValue::str("button")),
        ("type".to_owned(), AttrValue::str("submit")),
    ];
    for (key, value) in attributes {
        match merged.iter_mut().find(|(name, _)| name == key) {
            Some(slot) => slot.1 = value.clone(),
            None => merged.push((key.clone(), value.clone())),
        }
    }
    tag("button", Some(content), &merged)
}

pub fn link_to(name: Option<&Content>, url: &str, attributes: &[(String, AttrValue)]) -> String {
    let mut rendered: Vec<(String, AttrValue)> = Vec::new();
    let mut method: Option<String> = None;
    for (key, value) in attributes {
        if key == "method" {
            if let AttrValue::Str(value) = value {
                method = Some(value.clone());
            }
            continue;
        }
        rendered.push((key.clone(), value.clone()));
    }
    if let Some(method) = method {
        add_method_to_attributes(&mut rendered, method);
    }
    rendered.push(("href".to_owned(), AttrValue::str(url)));

    let body = match name {
        Some(content) => content.render(),
        None => escape_once_html(url),
    };
    format!("<a{}>{body}</a>", render_attributes(&rendered))
}

/// `UrlHelper#add_method_to_attributes!`: a method other than GET also marks the link
/// `rel="nofollow"`, unless its `rel` already says so.
fn add_method_to_attributes(rendered: &mut Vec<(String, AttrValue)>, method: String) {
    if !method.eq_ignore_ascii_case("get") {
        let rel = rendered.iter_mut().find(|(key, _)| key == "rel");
        let current = rel.as_ref().and_then(|(_, value)| match value {
            AttrValue::Str(value) | AttrValue::Safe(value) => Some(value.clone()),
            _ => None,
        });
        if !current
            .as_deref()
            .is_some_and(|rel| rel.contains("nofollow"))
        {
            let value = match current.filter(|rel| !rel.trim().is_empty()) {
                Some(rel) => format!("{rel} nofollow"),
                None => "nofollow".to_owned(),
            };
            match rel {
                Some(slot) => slot.1 = AttrValue::Str(value),
                None => rendered.push(("rel".to_owned(), AttrValue::Str(value))),
            }
        }
    }
    rendered.push(("data-method".to_owned(), AttrValue::Str(method)));
}

impl From<&str> for Content {
    fn from(value: &str) -> Self {
        Content::text(value)
    }
}

impl From<String> for Content {
    fn from(value: String) -> Self {
        Content::text(value)
    }
}

pub fn safe_join(parts: &[Content], separator: &str) -> String {
    parts
        .iter()
        .map(Content::render)
        .collect::<Vec<_>>()
        .join(&escape_once_html(separator))
}

/// The `support.array` connectors `to_sentence` joins with.
pub struct SentenceConnectors<'a> {
    pub words_connector: &'a str,
    pub two_words_connector: &'a str,
    pub last_word_connector: &'a str,
}

/// `ActionView::Helpers::OutputSafetyHelper#to_sentence`: the parts joined with the
/// connectors, escaping what is not already HTML.
pub fn to_sentence(parts: &[Content], connectors: &SentenceConnectors<'_>) -> String {
    match parts {
        [] => String::new(),
        [only] => only.render(),
        [first, second] => safe_join(
            &[first.clone(), second.clone()],
            connectors.two_words_connector,
        ),
        [init @ .., last] => format!(
            "{}{}{}",
            safe_join(init, connectors.words_connector),
            escape_once_html(connectors.last_word_connector),
            last.render()
        ),
    }
}

pub const TRUNCATE_LENGTH: usize = 30;

pub const TRUNCATE_OMISSION: &str = "...";

pub fn truncate_text(text: &str, length: usize, omission: &str) -> String {
    let characters: Vec<char> = text.chars().collect();
    if characters.len() <= length {
        return text.to_owned();
    }
    let stop = length.saturating_sub(omission.chars().count());
    let mut out: String = characters[..stop.min(characters.len())].iter().collect();
    out.push_str(omission);
    out
}

pub fn truncate(text: &str) -> String {
    escape_once_html(&truncate_text(text, TRUNCATE_LENGTH, TRUNCATE_OMISSION))
}

pub fn cdata_section(content: &str) -> String {
    format!("<![CDATA[{}]]>", content.replace("]]>", "]]]]><![CDATA[>"))
}

pub fn javascript_cdata_section(content: &str) -> String {
    format!("\n//{}\n", cdata_section(&format!("\n{content}\n//")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nil_is_dropped_but_false_is_a_string() {
        let attributes = vec![
            ("title".to_owned(), AttrValue::Nil),
            ("id".to_owned(), AttrValue::Boolean(false)),
        ];
        assert_eq!(
            tag("span", Some(&Content::text("x")), &attributes),
            r#"<span id="false">x</span>"#
        );
    }

    #[test]
    fn a_boolean_attribute_renders_its_own_name() {
        let attributes = vec![
            ("readonly".to_owned(), AttrValue::Boolean(true)),
            ("disabled".to_owned(), AttrValue::Boolean(false)),
        ];
        assert_eq!(void("input", &attributes), r#"<input readonly="readonly">"#);
    }

    #[test]
    fn safe_content_is_not_escaped_again() {
        assert_eq!(
            safe_join(
                &[
                    Content::safe("<span>x</span>"),
                    Content::text("plain & text")
                ],
                ""
            ),
            "<span>x</span>plain &amp; text"
        );
    }

    #[test]
    fn an_attribute_value_cannot_escape_its_quotes() {
        let attributes = vec![(
            "data-x".to_owned(),
            AttrValue::str(r#"a" onload="alert(1)"#),
        )];
        let rendered = tag("span", None, &attributes);
        assert!(!rendered.contains(r#"onload="alert"#), "{rendered}");
        assert!(rendered.contains("&quot;"), "{rendered}");
    }
}
