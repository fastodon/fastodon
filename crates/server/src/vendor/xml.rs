//! A small XML tree on quick-xml, for the places upstream parses XML with Nokogiri (libxml2) or Ox:
//! oEmbed XML (`ox_load`), host-meta (`webfinger`), SAML responses (`omniauth`) and the SVG icons
//! (`inline_svg`). It keeps what those callers depend on: libxml2's strict parse and its recovering
//! one, namespace resolution, and its HTML serializer as it writes SVG markup.

use std::collections::HashMap;

use quick_xml::escape::{resolve_predefined_entity, unescape_with};
use quick_xml::events::{BytesStart, Event};
use quick_xml::{Reader, XmlVersion};

/// How malformed input is treated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Any well-formedness error fails the parse.
    Strict,
    /// libxml2's `RECOVER`: parsing stops at the first error it cannot step over, and the
    /// elements still open are closed. An end tag that matches no open element is skipped.
    Recover,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Node {
    Element(Element),
    Text(String),
    CData(String),
    Comment(String),
    Pi { target: String, content: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Element {
    /// The name as written, prefix included.
    pub name: String,
    /// The namespace the name is in, if any.
    pub namespace: Option<String>,
    /// The default namespace in scope here.
    pub default_namespace: Option<String>,
    /// The namespaces this element declares, in order, as (prefix, URI); the default namespace
    /// has the prefix "".
    pub declarations: Vec<(String, String)>,
    /// The other attributes, in order, as (name as written, value).
    pub attributes: Vec<(String, String)>,
    pub children: Vec<Node>,
}

impl Element {
    pub fn local_name(&self) -> &str {
        self.name
            .rsplit_once(':')
            .map_or(self.name.as_str(), |(_, local)| local)
    }

    /// The attribute with this name as written.
    pub fn attribute(&self, name: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    /// libxml2's `xmlSetProp` for an unprefixed name: replaces the value in place, or appends the
    /// attribute.
    pub fn set_attribute(&mut self, name: &str, value: &str) {
        match self.attributes.iter_mut().find(|(key, _)| key == name) {
            Some((_, existing)) => value.clone_into(existing),
            None => self.attributes.push((name.to_owned(), value.to_owned())),
        }
    }

    pub fn child_elements(&self) -> impl Iterator<Item = &Element> {
        self.children.iter().filter_map(|child| match child {
            Node::Element(element) => Some(element),
            _ => None,
        })
    }

    /// libxml2's `xmlNodeGetContent`: the text and CDATA of every descendant, in order.
    pub fn text_content(&self) -> String {
        let mut text = String::new();
        self.collect_text(&mut text);
        text
    }

    fn collect_text(&self, text: &mut String) {
        for child in &self.children {
            match child {
                Node::Text(content) | Node::CData(content) => text.push_str(content),
                Node::Element(element) => element.collect_text(text),
                Node::Comment(_) | Node::Pi { .. } => {}
            }
        }
    }

    /// The first element, in document order from this one, that `predicate` accepts.
    pub fn find(&self, predicate: &impl Fn(&Element) -> bool) -> Option<&Element> {
        if predicate(self) {
            return Some(self);
        }
        self.child_elements()
            .find_map(|element| element.find(predicate))
    }

    pub fn find_mut(&mut self, predicate: &impl Fn(&Element) -> bool) -> Option<&mut Element> {
        if predicate(self) {
            return Some(self);
        }
        for child in &mut self.children {
            if let Node::Element(element) = child {
                if let Some(found) = element.find_mut(predicate) {
                    return Some(found);
                }
            }
        }
        None
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Doctype {
    name: String,
    public_id: Option<String>,
    system_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Document {
    /// The root element, and the comments and processing instructions around it.
    children: Vec<Node>,
    doctype: Option<Doctype>,
    /// Whether the XML declaration names an encoding; libxml2 then writes non-ASCII text as is.
    declared_encoding: bool,
}

impl Document {
    /// Parses `text`. A document without a root element is an error in both modes.
    pub fn parse(text: &str, mode: Mode) -> Result<Document, ParseError> {
        Parser::new(mode).parse(text)
    }

    pub fn root(&self) -> &Element {
        self.children
            .iter()
            .find_map(|child| match child {
                Node::Element(element) => Some(element),
                _ => None,
            })
            .expect("a parsed document has a root element")
    }

    pub fn root_mut(&mut self) -> &mut Element {
        self.children
            .iter_mut()
            .find_map(|child| match child {
                Node::Element(element) => Some(element),
                _ => None,
            })
            .expect("a parsed document has a root element")
    }

    /// libxml2's HTML serialization of an XML document (`to_html`, as Nokogiri calls it):
    /// end tags for every element, attributes and text escaped as its HTML writer does, and
    /// non-ASCII characters as character references unless the document declared an encoding.
    /// Markup outside any namespace is written the same way; libxml2 would apply HTML 4 rules
    /// (void elements, line breaks around block elements) to it, which SVG never needs.
    pub fn to_html(&self) -> String {
        let mut out = String::new();
        if let Some(doctype) = &self.doctype {
            out.push_str("<!DOCTYPE ");
            out.push_str(&doctype.name);
            match (&doctype.public_id, &doctype.system_id) {
                (Some(public_id), system_id) => {
                    out.push_str(" PUBLIC ");
                    push_quoted(&mut out, public_id);
                    if let Some(system_id) = system_id {
                        out.push(' ');
                        push_quoted(&mut out, system_id);
                    }
                }
                (None, Some(system_id)) if system_id != "about:legacy-compat" => {
                    out.push_str(" SYSTEM ");
                    push_quoted(&mut out, system_id);
                }
                (None, _) => {}
            }
            out.push_str(">\n");
        }
        for child in &self.children {
            write_node(&mut out, child, None);
        }
        out.push('\n');
        if self.declared_encoding {
            return out;
        }
        let mut encoded = String::with_capacity(out.len());
        for character in out.chars() {
            if character.is_ascii() {
                encoded.push(character);
            } else {
                encoded.push_str(&format!("&#{};", u32::from(character)));
            }
        }
        encoded
    }
}

fn write_node(out: &mut String, node: &Node, parent: Option<&Element>) {
    match node {
        Node::Element(element) => write_element(out, element),
        Node::Text(text) => {
            let raw = parent.is_some_and(|parent| {
                parent.local_name().eq_ignore_ascii_case("script")
                    || parent.local_name().eq_ignore_ascii_case("style")
            });
            if raw {
                out.push_str(text);
            } else {
                push_escaped(out, text, false);
            }
        }
        // libxml2's HTML writer emits CDATA content as is.
        Node::CData(text) => out.push_str(text),
        Node::Comment(text) => {
            out.push_str("<!--");
            out.push_str(text);
            out.push_str("-->");
        }
        Node::Pi { target, content } => {
            out.push_str("<?");
            out.push_str(target);
            if !content.is_empty() {
                out.push(' ');
                out.push_str(content);
            }
            out.push('>');
        }
    }
}

const BOOLEAN_ATTRIBUTES: [&str; 13] = [
    "checked", "compact", "declare", "defer", "disabled", "ismap", "multiple", "nohref",
    "noresize", "noshade", "nowrap", "readonly", "selected",
];

fn write_element(out: &mut String, element: &Element) {
    out.push('<');
    out.push_str(&element.name);
    for (prefix, uri) in &element.declarations {
        if prefix == "xml" {
            continue;
        }
        out.push_str(" xmlns");
        if !prefix.is_empty() {
            out.push(':');
            out.push_str(prefix);
        }
        out.push('=');
        push_quoted(out, uri);
    }
    for (name, value) in &element.attributes {
        out.push(' ');
        out.push_str(name);
        let local = name
            .rsplit_once(':')
            .map_or(name.as_str(), |(_, local)| local);
        if BOOLEAN_ATTRIBUTES
            .iter()
            .any(|boolean| boolean.eq_ignore_ascii_case(local))
        {
            continue;
        }
        let mut escaped = String::with_capacity(value.len());
        push_escaped(&mut escaped, value, true);
        out.push('=');
        push_quoted(out, &escaped);
    }
    out.push('>');
    for child in &element.children {
        write_node(out, child, Some(element));
    }
    out.push_str("</");
    out.push_str(&element.name);
    out.push('>');
}

/// libxml2's `xmlEncodeEntitiesInternal` for an HTML document.
fn push_escaped(out: &mut String, text: &str, attribute: bool) {
    let mut rest = text;
    while let Some(character) = rest.chars().next() {
        let width = character.len_utf8();
        match character {
            // Server-side includes and HTML 4 `&{...}` script entities pass through attributes.
            '<' if attribute && rest.starts_with("<!--") => match rest.find("-->") {
                Some(end) => {
                    out.push_str(&rest[..end + 3]);
                    rest = &rest[end + 3..];
                    continue;
                }
                None => out.push_str("&lt;"),
            },
            '&' if attribute && rest[1..].starts_with('{') && rest.contains('}') => out.push('&'),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '&' => out.push_str("&amp;"),
            '\t' | '\n' | '\r' => out.push(character),
            control if u32::from(control) < 0x20 => {
                out.push_str(&format!("&#{};", u32::from(control)));
            }
            other => out.push(other),
        }
        rest = &rest[width..];
    }
}

/// libxml2's `xmlBufWriteQuotedString`.
fn push_quoted(out: &mut String, value: &str) {
    if !value.contains('"') {
        out.push('"');
        out.push_str(value);
        out.push('"');
    } else if !value.contains('\'') {
        out.push('\'');
        out.push_str(value);
        out.push('\'');
    } else {
        out.push('"');
        out.push_str(&value.replace('"', "&quot;"));
        out.push('"');
    }
}

const XML_NAMESPACE: &str = "http://www.w3.org/XML/1998/namespace";

struct Parser {
    mode: Mode,
    stack: Vec<Element>,
    document: Document,
    root_closed: bool,
    /// The general entities the internal DTD subset declares; external ones read as "".
    entities: HashMap<String, String>,
}

impl Parser {
    fn new(mode: Mode) -> Self {
        Parser {
            mode,
            stack: Vec::new(),
            document: Document {
                children: Vec::new(),
                doctype: None,
                declared_encoding: false,
            },
            root_closed: false,
            entities: HashMap::new(),
        }
    }

    fn strict(&self) -> bool {
        self.mode == Mode::Strict
    }

    fn parse(mut self, text: &str) -> Result<Document, ParseError> {
        let mut reader = Reader::from_str(text);
        let config = reader.config_mut();
        config.check_end_names = false;
        config.allow_unmatched_ends = true;
        config.check_comments = self.strict();
        config.allow_dangling_amp = !self.strict();

        loop {
            let event = match reader.read_event() {
                Ok(event) => event,
                Err(_) if self.strict() => return Err(ParseError),
                Err(_) => break,
            };
            let keep_going = match event {
                Event::Eof => break,
                Event::Decl(declaration) => {
                    self.document.declared_encoding = declaration.encoding().is_some();
                    Ok(true)
                }
                Event::DocType(doctype) => {
                    self.doctype(&doctype.xml10_content());
                    Ok(true)
                }
                Event::Start(start) => self.start(&start, false),
                Event::Empty(start) => self.start(&start, true),
                Event::End(end) => self.end(end.name().as_ref()),
                Event::Text(content) => self.text(&content.xml10_content()),
                Event::GeneralRef(reference) => match reference.resolve_char_ref() {
                    Ok(Some(character)) => self.text(character.encode_utf8(&mut [0; 4])),
                    Ok(None) => match self.entity(&reference).map(str::to_owned) {
                        Some(value) => {
                            // An entity's replacement text can hold references of its own.
                            let expanded = unescape_with(&value, |name| self.entity(name))
                                .map(|text| text.into_owned())
                                .unwrap_or(value);
                            self.text(&expanded)
                        }
                        None if self.strict() => Err(ParseError),
                        None => Ok(true),
                    },
                    Err(_) if self.strict() => Err(ParseError),
                    Err(_) => Ok(true),
                },
                Event::CData(content) => {
                    self.append(Node::CData(content.xml10_content().into_owned()));
                    Ok(true)
                }
                Event::Comment(content) => {
                    self.append(Node::Comment(content.xml10_content().into_owned()));
                    Ok(true)
                }
                Event::PI(instruction) => {
                    self.append(Node::Pi {
                        target: instruction.target().to_owned(),
                        content: instruction.content().trim_start().to_owned(),
                    });
                    Ok(true)
                }
            };
            match keep_going {
                Ok(true) => {}
                Ok(false) => break,
                Err(error) => return Err(error),
            }
        }

        if !self.stack.is_empty() {
            if self.strict() {
                return Err(ParseError);
            }
            while !self.stack.is_empty() {
                self.close();
            }
        }
        if !self.root_closed {
            return Err(ParseError);
        }
        Ok(self.document)
    }

    fn entity(&self, name: &str) -> Option<&str> {
        resolve_predefined_entity(name).or_else(|| self.entities.get(name).map(String::as_str))
    }

    /// Reads the document type's name and identifiers, and the general entities its internal
    /// subset declares.
    fn doctype(&mut self, content: &str) {
        let content = content.trim_start();
        let (head, subset) = content.split_once('[').unwrap_or((content, ""));
        let mut words = QuotedWords::new(head);
        let name = words.next().unwrap_or_default();
        let (public_id, system_id) = match words.next().as_deref() {
            Some("PUBLIC") => (words.next(), words.next()),
            Some("SYSTEM") => (None, words.next()),
            _ => (None, None),
        };
        self.document.doctype = Some(Doctype {
            name,
            public_id,
            system_id,
        });

        let mut rest = subset;
        while let Some(start) = rest.find("<!ENTITY") {
            rest = &rest[start + "<!ENTITY".len()..];
            let declaration = rest
                .split_once('>')
                .map_or(rest, |(declaration, _)| declaration);
            let mut words = QuotedWords::new(declaration);
            let Some(name) = words.next() else { continue };
            if name == "%" {
                continue;
            }
            let value = match words.next_with_quote() {
                Some((value, true)) => value,
                // SYSTEM or PUBLIC: an external entity, which is never fetched.
                _ => String::new(),
            };
            self.entities.entry(name).or_insert(value);
        }
    }

    fn start(&mut self, start: &BytesStart<'_>, empty: bool) -> Result<bool, ParseError> {
        if self.root_closed {
            return if self.strict() {
                Err(ParseError)
            } else {
                Ok(false)
            };
        }

        let mut declarations = Vec::new();
        let mut attributes = Vec::new();
        for attribute in start.attributes().with_checks(true) {
            let Ok(attribute) = attribute else {
                if self.strict() {
                    return Err(ParseError);
                }
                continue;
            };
            let key = attribute.key.as_ref().to_owned();
            let value = match attribute
                .normalized_value_with(XmlVersion::Implicit1_0, 8, |name| self.entity(name))
            {
                Ok(value) => value.into_owned(),
                Err(_) if self.strict() => return Err(ParseError),
                Err(_) => attribute.value.into_owned(),
            };
            if key == "xmlns" {
                declarations.push((String::new(), value));
            } else if let Some(prefix) = key.strip_prefix("xmlns:") {
                declarations.push((prefix.to_owned(), value));
            } else {
                attributes.push((key, value));
            }
        }

        let name = start.name().as_ref().to_owned();
        let prefix = name.split_once(':').map_or("", |(prefix, _)| prefix);
        let namespace = self.resolve(&declarations, prefix);
        let default_namespace = self.resolve(&declarations, "");
        self.stack.push(Element {
            name,
            namespace,
            default_namespace,
            declarations,
            attributes,
            children: Vec::new(),
        });
        if empty {
            self.close();
        }
        Ok(true)
    }

    /// The namespace `prefix` is bound to at an element declaring `declarations`; an undeclared
    /// prefix leaves the name outside any namespace, as libxml2 does after its namespace error.
    fn resolve(&self, declarations: &[(String, String)], prefix: &str) -> Option<String> {
        if prefix == "xml" {
            return Some(XML_NAMESPACE.to_owned());
        }
        declarations
            .iter()
            .rev()
            .chain(
                self.stack
                    .iter()
                    .rev()
                    .flat_map(|open| open.declarations.iter().rev()),
            )
            .find(|(declared, _)| declared == prefix)
            .map(|(_, uri)| uri.clone())
            .filter(|uri| !uri.is_empty())
    }

    fn end(&mut self, name: &str) -> Result<bool, ParseError> {
        match self.stack.iter().rposition(|open| open.name == name) {
            Some(position) if position + 1 == self.stack.len() => {
                self.close();
                Ok(true)
            }
            _ if self.strict() => Err(ParseError),
            Some(position) => {
                while self.stack.len() > position {
                    self.close();
                }
                Ok(true)
            }
            None => Ok(true),
        }
    }

    fn close(&mut self) {
        let element = self.stack.pop().expect("an open element");
        match self.stack.last_mut() {
            Some(parent) => parent.children.push(Node::Element(element)),
            None => {
                self.document.children.push(Node::Element(element));
                self.root_closed = true;
            }
        }
    }

    fn text(&mut self, text: &str) -> Result<bool, ParseError> {
        let Some(open) = self.stack.last_mut() else {
            let blank = text
                .chars()
                .all(|character| matches!(character, ' ' | '\t' | '\r' | '\n'));
            return if blank || !self.strict() {
                Ok(true)
            } else {
                Err(ParseError)
            };
        };
        match open.children.last_mut() {
            Some(Node::Text(existing)) => existing.push_str(text),
            _ => open.children.push(Node::Text(text.to_owned())),
        }
        Ok(true)
    }

    /// Adds a comment, CDATA section or processing instruction where the parser is.
    fn append(&mut self, node: Node) {
        match self.stack.last_mut() {
            Some(open) => open.children.push(node),
            None if matches!(node, Node::CData(_)) => {}
            None => self.document.children.push(node),
        }
    }
}

/// Splits DTD declarations into words, a quoted string being one word.
struct QuotedWords<'a> {
    rest: &'a str,
}

impl<'a> QuotedWords<'a> {
    fn new(text: &'a str) -> Self {
        QuotedWords { rest: text }
    }

    fn next_with_quote(&mut self) -> Option<(String, bool)> {
        self.rest = self.rest.trim_start();
        let quote = self.rest.chars().next()?;
        if quote == '"' || quote == '\'' {
            let body = &self.rest[1..];
            let end = body.find(quote).unwrap_or(body.len());
            let word = body[..end].to_owned();
            self.rest = body.get(end + 1..).unwrap_or_default();
            return Some((word, true));
        }
        let end = self
            .rest
            .find(|character: char| {
                character.is_ascii_whitespace() || character == '"' || character == '\''
            })
            .unwrap_or(self.rest.len());
        let word = self.rest[..end].to_owned();
        self.rest = &self.rest[end..];
        Some((word, false))
    }
}

impl Iterator for QuotedWords<'_> {
    type Item = String;

    fn next(&mut self) -> Option<String> {
        self.next_with_quote().map(|(word, _)| word)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strict(text: &str) -> Result<Document, ParseError> {
        Document::parse(text, Mode::Strict)
    }

    fn recover(text: &str) -> Result<Document, ParseError> {
        Document::parse(text, Mode::Recover)
    }

    #[test]
    fn strict_parsing_rejects_what_libxml2_rejects() {
        for text in [
            "",
            "  \n",
            "not xml",
            "<a><b></a>",
            "<a>",
            "<a/><b/>",
            "<a/>trailing",
            "<a x=\"1\" x=\"2\"/>",
            "<a>&undefined;</a>",
        ] {
            assert_eq!(strict(text), Err(ParseError), "{text:?}");
        }
    }

    #[test]
    fn recovery_closes_open_elements_and_skips_stray_end_tags() {
        let document = recover("<a><b x=\"1\"></c></a").unwrap();
        assert_eq!(document.root().name, "a");
        assert_eq!(document.root().child_elements().next().unwrap().name, "b");
        assert_eq!(recover("<a><b rel=\"x").unwrap().root().children, vec![]);
        assert_eq!(recover("not xml"), Err(ParseError));
    }

    #[test]
    fn text_merges_entities_and_normalizes_line_ends() {
        let document = strict("<a>x &amp; &#121;\r\nz<![CDATA[c]]></a>").unwrap();
        assert_eq!(
            document.root().children,
            vec![
                Node::Text("x & y\nz".to_owned()),
                Node::CData("c".to_owned())
            ]
        );
        assert_eq!(document.root().text_content(), "x & y\nzc");
    }

    #[test]
    fn attribute_values_are_normalized_and_dtd_entities_expanded() {
        let document = strict(
            "<!DOCTYPE a [<!ENTITY e \"from &#100;td\"><!ENTITY f SYSTEM \"file:///etc/passwd\">]>\
             <a v=\"1\n2\" w=\"&e;\" x=\"&f;\" y=\"&#10;\"/>",
        )
        .unwrap();
        let root = document.root();
        assert_eq!(root.attribute("v"), Some("1 2"));
        assert_eq!(root.attribute("w"), Some("from dtd"));
        assert_eq!(root.attribute("x"), Some(""));
        assert_eq!(root.attribute("y"), Some("\n"));
    }

    #[test]
    fn namespaces_resolve_through_ancestors() {
        let document =
            strict("<r xmlns=\"urn:d\" xmlns:p=\"urn:p\"><p:a><b xmlns=\"\"/></p:a><q:c/></r>")
                .unwrap();
        let root = document.root();
        assert_eq!(root.namespace.as_deref(), Some("urn:d"));
        let a = root.child_elements().next().unwrap();
        assert_eq!(
            (a.local_name(), a.namespace.as_deref()),
            ("a", Some("urn:p"))
        );
        assert_eq!(a.child_elements().next().unwrap().namespace, None);
        assert_eq!(root.child_elements().nth(1).unwrap().namespace, None);
    }

    #[test]
    fn html_output_matches_libxml2() {
        let document = strict(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" a=\"x &lt; &amp; &quot;y&quot;\" b='it&apos;s \"q\"'>\
             <!--c--><path d=\"M0\"/><style>a &gt; b</style><text>caf\u{e9} &amp;</text></svg>",
        )
        .unwrap();
        assert_eq!(
            document.to_html(),
            "<svg xmlns=\"http://www.w3.org/2000/svg\" a='x &lt; &amp; \"y\"' \
             b=\"it's &quot;q&quot;\"><!--c--><path d=\"M0\"></path><style>a > b</style>\
             <text>caf&#233; &amp;</text></svg>\n"
        );
        let declared = strict("<?xml version=\"1.0\" encoding=\"UTF-8\"?><a>\u{e9}</a>").unwrap();
        assert_eq!(declared.to_html(), "<a>\u{e9}</a>\n");
    }

    #[test]
    fn set_attribute_replaces_in_place_or_appends() {
        let mut document = strict("<a x=\"1\" y=\"2\"/>").unwrap();
        let root = document.root_mut();
        root.set_attribute("x", "3");
        root.set_attribute("z", "4");
        assert_eq!(document.to_html(), "<a x=\"3\" y=\"2\" z=\"4\"></a>\n");
    }
}
