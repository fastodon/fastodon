use ego_tree::NodeRef;
use scraper::node::Node;
use scraper::Html;

const VOID_ELEMENTS: [&str; 18] = [
    "area", "base", "basefont", "bgsound", "br", "col", "embed", "frame", "hr", "img", "input",
    "keygen", "link", "meta", "param", "source", "track", "wbr",
];

const RAW_TEXT_ELEMENTS: [&str; 8] = [
    "style",
    "script",
    "xmp",
    "iframe",
    "noembed",
    "noframes",
    "plaintext",
    "noscript",
];

pub fn escape_text(text: &str, out: &mut String) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\u{a0}' => out.push_str("&nbsp;"),
            other => out.push(other),
        }
    }
}

fn escape_attribute(value: &str, out: &mut String) {
    for c in value.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '"' => out.push_str("&quot;"),
            '\u{a0}' => out.push_str("&nbsp;"),
            other => out.push(other),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Dom {
    Element {
        name: String,
        attributes: Vec<(String, String)>,
        children: Vec<Dom>,
    },
    Text(String),
    Comment(String),
    Doctype(String),
    Raw(String),
}

impl Dom {
    pub fn from_html(document: &Html) -> Vec<Dom> {
        let root = document.tree.root();
        let start = root
            .children()
            .find(|child| match child.value() {
                Node::Element(element) => element.name() == "html",
                _ => false,
            })
            .unwrap_or(root);

        start.children().filter_map(Dom::from_node).collect()
    }

    fn from_node(node: NodeRef<'_, Node>) -> Option<Dom> {
        match node.value() {
            Node::Text(text) => Some(Dom::Text(text.to_string())),
            Node::Comment(comment) => Some(Dom::Comment(comment.to_string())),
            Node::Doctype(doctype) => Some(Dom::Doctype(doctype.name().to_string())),
            Node::Element(element) => Some(Dom::Element {
                name: element.name().to_string(),
                attributes: element
                    .attrs()
                    .map(|(name, value)| (name.to_string(), value.to_string()))
                    .collect(),
                children: node.children().filter_map(Dom::from_node).collect(),
            }),
            _ => None,
        }
    }

    pub fn element_name(&self) -> Option<&str> {
        match self {
            Dom::Element { name, .. } => Some(name),
            _ => None,
        }
    }

    pub fn text_content(&self) -> String {
        match self {
            Dom::Text(text) => text.clone(),
            Dom::Element { children, .. } => children.iter().map(Dom::text_content).collect(),
            _ => String::new(),
        }
    }
}

pub fn serialize(nodes: &[Dom]) -> String {
    let mut out = String::new();
    for node in nodes {
        serialize_dom(node, false, &mut out);
    }
    out
}

fn serialize_dom(node: &Dom, in_raw_text: bool, out: &mut String) {
    match node {
        Dom::Raw(html) => out.push_str(html),
        Dom::Text(text) => {
            if in_raw_text {
                out.push_str(text);
            } else {
                escape_text(text, out);
            }
        }
        Dom::Element {
            name,
            attributes,
            children,
        } => {
            out.push('<');
            out.push_str(name);
            for (attribute, value) in attributes {
                out.push(' ');
                out.push_str(attribute);
                out.push_str("=\"");
                escape_attribute(value, out);
                out.push('"');
            }
            out.push('>');

            if VOID_ELEMENTS.contains(&name.as_str()) {
                return;
            }

            let raw = RAW_TEXT_ELEMENTS.contains(&name.as_str());
            for child in children {
                serialize_dom(child, raw, out);
            }

            out.push_str("</");
            out.push_str(name);
            out.push('>');
        }
        Dom::Comment(comment) => {
            out.push_str("<!--");
            out.push_str(comment);
            out.push_str("-->");
        }
        Dom::Doctype(doctype) => {
            out.push_str("<!DOCTYPE ");
            out.push_str(doctype);
            out.push('>');
        }
    }
}

pub fn serialize_fragment(document: &Html) -> String {
    serialize(&Dom::from_html(document))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trip(html: &str) -> String {
        serialize_fragment(&crate::vendor::html_parse::parse_fragment(html))
    }

    #[test]
    fn attribute_values_keep_angle_brackets() {
        assert_eq!(
            round_trip(r#"<a href="a<b">l</a>"#),
            r#"<a href="a<b">l</a>"#
        );
        assert_eq!(
            round_trip(r#"<a href="a>b">l</a>"#),
            r#"<a href="a>b">l</a>"#
        );
    }

    #[test]
    fn attribute_values_escape_quotes_and_ampersands() {
        assert_eq!(
            round_trip(r#"<a href="a&quot;b">l</a>"#),
            r#"<a href="a&quot;b">l</a>"#
        );
        assert_eq!(
            round_trip(r#"<a href="a&amp;b">l</a>"#),
            r#"<a href="a&amp;b">l</a>"#
        );
    }

    #[test]
    fn text_escapes_angle_brackets_but_not_quotes() {
        assert_eq!(round_trip("<p>a < b</p>"), "<p>a &lt; b</p>");
        assert_eq!(round_trip("<p>a > b</p>"), "<p>a &gt; b</p>");
        assert_eq!(round_trip("<p>a & b</p>"), "<p>a &amp; b</p>");
        assert_eq!(round_trip(r#"<p>"quoted"</p>"#), r#"<p>"quoted"</p>"#);
    }

    #[test]
    fn raw_text_elements_are_not_escaped() {
        assert_eq!(
            round_trip("<script>a < b</script>"),
            "<script>a < b</script>"
        );
        assert_eq!(round_trip("<style>a < b</style>"), "<style>a < b</style>");
        assert_eq!(
            round_trip("<textarea>a < b</textarea>"),
            "<textarea>a &lt; b</textarea>"
        );
    }

    #[test]
    fn void_elements_have_no_closing_tag_or_slash() {
        assert_eq!(round_trip("<br>"), "<br>");
        assert_eq!(round_trip("<br/>"), "<br>");
        assert_eq!(round_trip("<hr>"), "<hr>");
        assert_eq!(round_trip(r#"<img src="x">"#), r#"<img src="x">"#);
    }

    #[test]
    fn non_breaking_space_becomes_an_entity() {
        assert_eq!(round_trip("<p>a\u{a0}b</p>"), "<p>a&nbsp;b</p>");
    }
}
