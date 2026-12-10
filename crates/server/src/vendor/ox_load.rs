use serde_json::{Map, Value};

use crate::vendor::xml::{Document, Element, Mode, Node};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError;

pub fn load_hash_no_attrs(xml: &str) -> Result<Option<Value>, ParseError> {
    if xml.is_empty() {
        return Ok(None);
    }

    let document = Document::parse(xml, Mode::Strict).map_err(|_| ParseError)?;
    let root = document.root();

    let mut object = Map::new();
    object.insert(root.local_name().to_owned(), node_value(root));
    Ok(Some(Value::Object(object)))
}

fn node_value(node: &Element) -> Value {
    let mut texts: Vec<String> = Vec::new();
    let mut children: Vec<(String, Value)> = Vec::new();
    let mut ordered: Vec<Value> = Vec::new();
    let mut saw_text = false;

    for child in &node.children {
        let child = match child {
            Node::Text(content) => {
                if content.trim().is_empty() {
                    continue;
                }
                saw_text = true;
                texts.push(content.clone());
                ordered.push(Value::String(content.clone()));
                continue;
            }
            Node::Element(child) => child,
            Node::CData(_) | Node::Comment(_) | Node::Pi { .. } => continue,
        };
        let name = child.local_name().to_owned();
        let value = node_value(child);
        let mut single = Map::new();
        single.insert(name.clone(), value.clone());
        ordered.push(Value::Object(single));
        children.push((name, value));
    }

    match (saw_text, children.is_empty()) {
        (false, true) => Value::Null,
        (true, true) => Value::String(texts.concat()),
        (false, false) => {
            let mut object = Map::new();
            for (name, value) in children {
                match object.remove(&name) {
                    Some(Value::Array(mut existing)) => {
                        existing.push(value);
                        object.insert(name, Value::Array(existing));
                    }
                    Some(previous) => {
                        object.insert(name, Value::Array(vec![previous, value]));
                    }
                    None => {
                        object.insert(name, value);
                    }
                }
            }
            Value::Object(object)
        }
        (true, false) => Value::Array(ordered),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load(xml: &str) -> Result<Option<Value>, ParseError> {
        load_hash_no_attrs(xml)
    }

    #[test]
    fn a_document_is_keyed_by_its_root() {
        assert_eq!(
            load("<oembed><version>1.0</version></oembed>").unwrap(),
            Some(serde_json::json!({"oembed": {"version": "1.0"}}))
        );
    }

    #[test]
    fn attributes_are_dropped() {
        assert_eq!(
            load(r#"<oembed a="1"><version b="2">1.0</version></oembed>"#).unwrap(),
            Some(serde_json::json!({"oembed": {"version": "1.0"}}))
        );
    }

    #[test]
    fn cdata_is_dropped() {
        assert_eq!(
            load("<oembed><type><![CDATA[photo]]></type></oembed>").unwrap(),
            Some(serde_json::json!({"oembed": {"type": null}}))
        );
    }

    #[test]
    fn an_empty_element_is_nil_and_a_text_one_is_its_text() {
        assert_eq!(
            load("<oembed/>").unwrap(),
            Some(serde_json::json!({"oembed": null}))
        );
        assert_eq!(
            load("<oembed>text</oembed>").unwrap(),
            Some(serde_json::json!({"oembed": "text"}))
        );
    }

    #[test]
    fn repeated_names_collapse_to_an_array() {
        assert_eq!(
            load("<oembed><t>a</t><t>b</t></oembed>").unwrap(),
            Some(serde_json::json!({"oembed": {"t": ["a", "b"]}}))
        );
    }

    #[test]
    fn mixed_content_becomes_an_ordered_array() {
        assert_eq!(
            load("<oembed>lead<v>1</v>trail</oembed>").unwrap(),
            Some(serde_json::json!({"oembed": ["lead", {"v": "1"}, "trail"]}))
        );
    }

    #[test]
    fn comments_and_whitespace_are_dropped() {
        assert_eq!(
            load("<oembed>\n  <!-- c -->\n  <v>1</v>\n</oembed>").unwrap(),
            Some(serde_json::json!({"oembed": {"v": "1"}}))
        );
    }

    #[test]
    fn the_namespace_prefix_is_not_part_of_the_key() {
        assert_eq!(
            load(r#"<oembed xmlns="http://oembed.com/"><v>1</v></oembed>"#).unwrap(),
            Some(serde_json::json!({"oembed": {"v": "1"}}))
        );
    }

    #[test]
    fn malformed_input_is_a_parse_error_and_empty_is_nil() {
        assert_eq!(load("<oembed><v>1.0</oembed>"), Err(ParseError));
        assert_eq!(load("not xml"), Err(ParseError));
        assert_eq!(load(r#"{"version":"1.0"}"#), Err(ParseError));
        assert_eq!(load("").unwrap(), None);
    }
}
