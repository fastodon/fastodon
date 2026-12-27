use html5ever::driver::{self, ParseOpts};
use html5ever::tendril::TendrilSink;
use html5ever::tree_builder::TreeBuilderOpts;
use html5ever::{ns, LocalName, QualName};
use scraper::{Html, HtmlTreeSink};

pub const MAX_TREE_DEPTH: usize = 400;
pub const MAX_ATTRIBUTES: usize = 400;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LimitError {
    TreeDepth,
    Attributes,
}

fn parse_opts() -> ParseOpts {
    ParseOpts {
        tree_builder: TreeBuilderOpts {
            scripting_enabled: false,
            ..TreeBuilderOpts::default()
        },
        ..ParseOpts::default()
    }
}

/// Nokogiri's `Node#text`: the text of `node` and everything under it.
pub fn text_content(node: ego_tree::NodeRef<'_, scraper::Node>) -> String {
    node.descendants()
        .filter_map(|descendant| descendant.value().as_text().map(|text| &**text))
        .collect()
}

/// `strip_tags`: the text nodes of the fragment `html`, in parse order.
pub fn strip_tags(html: &str) -> String {
    parse_fragment(html)
        .tree
        .nodes()
        .filter_map(|node| node.value().as_text().map(|text| text.to_string()))
        .collect()
}

pub fn parse_document(html: &str) -> Html {
    driver::parse_document(HtmlTreeSink::new(Html::new_document()), parse_opts()).one(html)
}

pub fn parse_document_checked(html: &str) -> Result<Html, LimitError> {
    checked(parse_document(html))
}

pub fn parse_fragment(html: &str) -> Html {
    driver::parse_fragment(
        HtmlTreeSink::new(Html::new_fragment()),
        parse_opts(),
        QualName::new(None, ns!(html), LocalName::from("body")),
        Vec::new(),
        false,
    )
    .one(html)
}

pub fn parse_fragment_checked(html: &str) -> Result<Html, LimitError> {
    checked(parse_fragment(html))
}

fn checked(document: Html) -> Result<Html, LimitError> {
    for node in document.tree.nodes() {
        if let Some(element) = node.value().as_element() {
            if element.attrs().count() > MAX_ATTRIBUTES {
                return Err(LimitError::Attributes);
            }
            let depth = node
                .ancestors()
                .filter(|ancestor| ancestor.value().as_element().is_some())
                .count()
                + 1;
            if depth > MAX_TREE_DEPTH + 1 {
                return Err(LimitError::TreeDepth);
            }
        }
    }
    Ok(document)
}

#[cfg(test)]
mod tests {
    use super::*;
    use scraper::Node;

    fn describe_noscript_children(html: &str) -> Vec<String> {
        let document = parse_fragment(html);

        let noscript = document
            .tree
            .nodes()
            .find(|node| {
                node.value()
                    .as_element()
                    .is_some_and(|element| element.name() == "noscript")
            })
            .expect("the fragment has a noscript");

        noscript
            .children()
            .map(|child| match child.value() {
                Node::Element(element) => format!("Element:{}", element.name()),
                Node::Text(text) => format!("Text:{}", &**text),
                other => format!("{other:?}"),
            })
            .collect()
    }

    #[test]
    fn noscript_content_is_parsed_as_markup() {
        assert_eq!(
            describe_noscript_children("<div><noscript><b>x</b></noscript></div>"),
            vec!["Element:b"]
        );
    }

    #[test]
    fn noscript_entities_are_decoded() {
        assert_eq!(
            describe_noscript_children("<div><noscript>a &lt; b</noscript></div>"),
            vec!["Text:a < b"]
        );
    }

    #[test]
    fn noscript_mixed_content_keeps_both_kinds_of_child() {
        assert_eq!(
            describe_noscript_children("<div><noscript><b>x</b>&amp;</noscript></div>"),
            vec!["Element:b", "Text:&"]
        );
    }

    #[test]
    fn a_title_inside_a_head_noscript_is_hoisted_to_be_a_child_of_head() {
        let document = parse_document(
            "<!doctype html><html><head><noscript><title>T</title></noscript></head></html>",
        );

        let head = document
            .tree
            .nodes()
            .find(|node| {
                node.value()
                    .as_element()
                    .is_some_and(|e| e.name() == "head")
            })
            .expect("head exists");

        assert!(
            head.children().any(|child| child
                .value()
                .as_element()
                .is_some_and(|e| e.name() == "title")),
            "the title should be a direct CHILD of head, not nested in the noscript"
        );
    }
}
