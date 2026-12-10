use crate::vendor::ruby_string::strip as ruby_strip;
use std::sync::OnceLock;

use regex::Regex;

use crate::support::sanitize_config::{
    allowed_attributes, disposition, escape_unsafe_libxml, filter_class, href_is_linkable,
    keep_translate_attribute, needs_libxml_escaping, oembed_allowed_attributes, oembed_disposition,
    oembed_needs_protocol_check, scheme_of, Disposition, ADDED_ANCHOR_ATTRIBUTES, HTTP_PROTOCOLS,
    IFRAME_SANDBOX,
};
use crate::vendor::html5_serialize::{serialize, Dom};

fn unsuitable_chars_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(concat!(
            r"[\x{1}-\x{8}\x{b}\x{e}-\x{1f}\x{7f}-\x{9f}",
            r"\x{fdd0}-\x{fdef}",
            r"\x{fffe}\x{ffff}\x{1fffe}\x{1ffff}\x{2fffe}\x{2ffff}\x{3fffe}\x{3ffff}",
            r"\x{4fffe}\x{4ffff}\x{5fffe}\x{5ffff}\x{6fffe}\x{6ffff}\x{7fffe}\x{7ffff}",
            r"\x{8fffe}\x{8ffff}\x{9fffe}\x{9ffff}\x{afffe}\x{affff}\x{bfffe}\x{bffff}",
            r"\x{cfffe}\x{cffff}\x{dfffe}\x{dffff}\x{efffe}\x{effff}\x{ffffe}\x{fffff}",
            r"\x{10fffe}\x{10ffff}]+"
        ))
        .expect("unsuitable chars regex is valid")
    })
}

pub fn preprocess(html: &str) -> String {
    unsuitable_chars_regex().replace_all(html, "").into_owned()
}

pub fn sanitize_fragment(html: &str) -> String {
    let document = crate::vendor::html_parse::parse_fragment(&preprocess(html));
    let nodes = Dom::from_html(&document);
    serialize(&transform_nodes(nodes))
}

pub fn sanitize_fragment_checked(
    html: &str,
) -> Result<String, crate::vendor::html_parse::LimitError> {
    let document = crate::vendor::html_parse::parse_fragment_checked(&preprocess(html))?;
    let nodes = Dom::from_html(&document);
    Ok(serialize(&transform_nodes(nodes)))
}

pub fn sanitize_oembed_fragment(html: &str) -> String {
    let document = crate::vendor::html_parse::parse_fragment(&preprocess(html));
    let nodes = Dom::from_html(&document);
    serialize(&transform_nodes_oembed(nodes))
}

fn transform_nodes_oembed(nodes: Vec<Dom>) -> Vec<Dom> {
    let mut out = Vec::with_capacity(nodes.len());
    for node in nodes {
        out.extend(transform_node_oembed(node));
    }
    out
}

fn transform_node_oembed(node: Dom) -> Vec<Dom> {
    let node = match node {
        Dom::Comment(_) => return Vec::new(),
        Dom::Doctype(_) => return Vec::new(),
        Dom::Text(text) => return vec![Dom::Text(text)],
        element => element,
    };

    let Dom::Element {
        name,
        attributes,
        children,
    } = node
    else {
        unreachable!("non-elements are handled above");
    };

    match oembed_disposition(&name) {
        Disposition::Keep => {
            let attributes = clean_attributes_oembed(&name, attributes);
            let children = if name == "iframe" {
                Vec::new()
            } else {
                transform_nodes_oembed(children)
            };
            vec![Dom::Element {
                name,
                attributes,
                children,
            }]
        }

        Disposition::Unwrap { whitespace } => {
            let mut out = Vec::new();
            let children = transform_nodes_oembed(children);
            let had_children = !children.is_empty();

            if whitespace {
                out.push(Dom::Text(" ".to_string()));
            }
            out.extend(children);
            if whitespace && had_children {
                out.push(Dom::Text(" ".to_string()));
            }
            out
        }

        Disposition::RemoveWithContents { whitespace } => {
            if whitespace {
                vec![Dom::Text(" ".to_string())]
            } else {
                Vec::new()
            }
        }
    }
}

fn clean_attributes_oembed(
    element: &str,
    attributes: Vec<(String, String)>,
) -> Vec<(String, String)> {
    let allowed = oembed_allowed_attributes(element);
    let mut kept: Vec<(String, String)> = Vec::new();

    for (attribute, value) in attributes {
        if !allowed.contains(&attribute.as_str()) {
            continue;
        }

        let value = if oembed_needs_protocol_check(element, &attribute) {
            match scheme_of(Some(&value)) {
                Some(scheme) if HTTP_PROTOCOLS.contains(&scheme.as_str()) => {}
                _ => continue,
            }
            ruby_strip(&value).to_string()
        } else {
            value
        };

        let value = if needs_libxml_escaping(element, &attribute) {
            escape_unsafe_libxml(&value)
        } else {
            value
        };

        kept.push((attribute, value));
    }

    if element == "iframe" {
        kept.push(("sandbox".to_string(), IFRAME_SANDBOX.to_string()));
    }

    kept
}

fn transform_nodes(nodes: Vec<Dom>) -> Vec<Dom> {
    let mut out = Vec::with_capacity(nodes.len());
    for node in nodes {
        out.extend(transform_node(node));
    }
    out
}

fn transform_node(node: Dom) -> Vec<Dom> {
    let node = match node {
        Dom::Comment(_) => return Vec::new(),
        Dom::Doctype(_) => return Vec::new(),
        Dom::Text(text) => return vec![Dom::Text(text)],
        element => element,
    };

    let Dom::Element {
        name,
        mut attributes,
        children,
    } = node
    else {
        unreachable!("non-elements are handled above");
    };

    if let Some(class) = attributes
        .iter()
        .position(|(attribute, _)| attribute == "class")
    {
        let filtered = filter_class(Some(&attributes[class].1)).unwrap_or_default();
        attributes[class].1 = filtered;
    }

    attributes.retain(|(attribute, value)| {
        attribute != "translate" || keep_translate_attribute(Some(value))
    });

    if name == "math" {
        return math_replacement(&attributes, &children);
    }

    if matches!(name.as_str(), "h1" | "h2" | "h3" | "h4" | "h5" | "h6") {
        let strong = Dom::Element {
            name: "strong".to_string(),
            attributes,
            children,
        };
        return transform_node(Dom::Element {
            name: "p".to_string(),
            attributes: Vec::new(),
            children: vec![strong],
        });
    }

    if name == "a" {
        let href = attributes
            .iter()
            .find(|(attribute, _)| attribute == "href")
            .map(|(_, value)| value.as_str());

        if !href_is_linkable(href) {
            let text: String = children.iter().map(Dom::text_content).collect();
            return vec![Dom::Text(text)];
        }
    }

    match disposition(&name) {
        Disposition::Keep => {
            let attributes = clean_attributes(&name, attributes);
            vec![Dom::Element {
                name,
                attributes,
                children: transform_nodes(children),
            }]
        }

        Disposition::Unwrap { whitespace } => {
            let mut out = Vec::new();
            let children = transform_nodes(children);
            let had_children = !children.is_empty();

            if whitespace {
                out.push(Dom::Text(" ".to_string()));
            }
            out.extend(children);
            if whitespace && had_children {
                out.push(Dom::Text(" ".to_string()));
            }
            out
        }

        Disposition::RemoveWithContents { whitespace } => {
            if whitespace {
                vec![Dom::Text(" ".to_string())]
            } else {
                Vec::new()
            }
        }
    }
}

fn clean_attributes(element: &str, attributes: Vec<(String, String)>) -> Vec<(String, String)> {
    let allowed = allowed_attributes(element);

    let mut kept: Vec<(String, String)> = attributes
        .into_iter()
        .filter(|(attribute, _)| allowed.contains(&attribute.as_str()))
        .map(|(attribute, value)| {
            let value = if needs_libxml_escaping(element, &attribute) {
                escape_unsafe_libxml(&value)
            } else {
                value
            };
            (attribute, value)
        })
        .collect();

    if element == "a" {
        for (attribute, value) in ADDED_ANCHOR_ATTRIBUTES {
            match kept.iter_mut().find(|(name, _)| name == attribute) {
                Some(existing) => existing.1 = value.to_string(),
                None => kept.push((attribute.to_string(), value.to_string())),
            }
        }
    }

    kept
}

fn math_replacement(attributes: &[(String, String)], children: &[Dom]) -> Vec<Dom> {
    let semantics = children.iter().find(|child| child.element_name().is_some());

    let Some(Dom::Element { name, children, .. }) = semantics else {
        return math_fallback();
    };

    if name != "semantics" {
        return math_fallback();
    }

    if let Some(annotation) = annotation_with_encoding(children, "application/x-tex") {
        let is_block = attributes
            .iter()
            .any(|(name, value)| name == "display" && value == "block");

        let text = if is_block {
            format!("$${annotation}$$")
        } else {
            format!("${annotation}$")
        };
        return vec![Dom::Text(text)];
    }

    if let Some(annotation) = annotation_with_encoding(children, "text/plain") {
        return vec![Dom::Text(annotation)];
    }

    Vec::new()
}

fn math_fallback() -> Vec<Dom> {
    Vec::new()
}

fn annotation_with_encoding(children: &[Dom], encoding: &str) -> Option<String> {
    children.iter().find_map(|child| match child {
        Dom::Element {
            name,
            attributes,
            children,
        } if name == "annotation" => {
            let matches = attributes
                .iter()
                .any(|(name, value)| name == "encoding" && value == encoding);

            matches.then(|| children.iter().map(Dom::text_content).collect())
        }
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_allowlisted_markup() {
        assert_eq!(sanitize_fragment("<p>hello</p>"), "<p>hello</p>");
        assert_eq!(sanitize_fragment("<b>x</b>"), "<b>x</b>");
    }

    #[test]
    fn unwraps_rejected_elements_but_keeps_their_text() {
        assert_eq!(sanitize_fragment("<div>x</div>"), " x ");
        assert_eq!(sanitize_fragment("<font>x</font>"), "x");
    }

    #[test]
    fn removes_script_like_elements_with_their_contents() {
        assert_eq!(sanitize_fragment("<script>alert(1)</script>"), "");
        assert_eq!(sanitize_fragment("<style>body{}</style>"), "");
        assert_eq!(sanitize_fragment("a<script>SECRET</script>b"), "ab");
    }

    #[test]
    fn strips_comments() {
        assert_eq!(sanitize_fragment("<p>a<!-- c -->b</p>"), "<p>ab</p>");
    }

    #[test]
    fn anchors_keep_only_usable_schemes() {
        assert_eq!(
            sanitize_fragment(r#"<a href="https://x/">l</a>"#),
            r#"<a href="https://x/" rel="nofollow noopener" target="_blank">l</a>"#
        );
        assert_eq!(
            sanitize_fragment(r#"<a href="javascript:alert(1)">l</a>"#),
            "l"
        );
        assert_eq!(sanitize_fragment(r#"<a href="/rel">l</a>"#), "l");
    }

    #[test]
    fn headings_become_strong_wrapped_in_a_paragraph() {
        assert_eq!(sanitize_fragment("<h1>x</h1>"), "<p><strong>x</strong></p>");
        assert_eq!(sanitize_fragment("<h6>x</h6>"), "<p><strong>x</strong></p>");
    }

    #[test]
    fn math_becomes_its_annotation() {
        assert_eq!(
            sanitize_fragment(
                r#"<math><semantics><annotation encoding="application/x-tex">x^2</annotation></semantics></math>"#
            ),
            "$x^2$"
        );
        assert_eq!(
            sanitize_fragment(
                r#"<math display="block"><semantics><annotation encoding="application/x-tex">x^2</annotation></semantics></math>"#
            ),
            "$$x^2$$"
        );
        assert_eq!(
            sanitize_fragment(
                r#"<math><semantics><annotation encoding="text/plain">x squared</annotation></semantics></math>"#
            ),
            "x squared"
        );
    }

    #[test]
    fn disallowed_attributes_are_dropped() {
        assert_eq!(sanitize_fragment(r#"<p onclick="x()">a</p>"#), "<p>a</p>");
        assert_eq!(
            sanitize_fragment(r#"<p lang="en">a</p>"#),
            r#"<p lang="en">a</p>"#
        );
    }

    #[test]
    fn classes_are_filtered_not_removed() {
        assert_eq!(
            sanitize_fragment(r#"<span class="mention evil">a</span>"#),
            r#"<span class="mention">a</span>"#
        );
    }

    #[test]
    fn control_characters_are_stripped_before_parsing() {
        assert_eq!(sanitize_fragment("<p>a\u{1}b</p>"), "<p>ab</p>");
        assert_eq!(sanitize_fragment("<p>a\tb</p>"), "<p>a\tb</p>");
    }
}
