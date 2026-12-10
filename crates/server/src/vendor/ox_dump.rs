#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Node {
    Element(Element),
    Text(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Element {
    pub name: String,
    pub attributes: Vec<(String, String)>,
    pub children: Vec<Node>,
}

impl Element {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            ..Default::default()
        }
    }

    pub fn set(&mut self, name: impl Into<String>, value: impl Into<String>) -> &mut Self {
        let name = name.into();
        let value = value.into();
        match self.attributes.iter_mut().find(|(k, _)| *k == name) {
            Some((_, existing)) => *existing = value,
            None => self.attributes.push((name, value)),
        }
        self
    }

    pub fn push_element(&mut self, child: Element) -> &mut Self {
        self.children.push(Node::Element(child));
        self
    }

    pub fn push_text(&mut self, text: impl Into<String>) -> &mut Self {
        self.children.push(Node::Text(text.into()));
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Instruct {
    pub target: String,
    pub attributes: Vec<(String, String)>,
}

impl Instruct {
    pub fn new(target: impl Into<String>) -> Self {
        Self {
            target: target.into(),
            attributes: Vec::new(),
        }
    }

    pub fn set(&mut self, name: impl Into<String>, value: impl Into<String>) -> &mut Self {
        self.attributes.push((name.into(), value.into()));
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DocChild {
    Instruct(Instruct),
    Element(Element),
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Document {
    pub children: Vec<DocChild>,
}

impl Document {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push_instruct(&mut self, instruct: Instruct) -> &mut Self {
        self.children.push(DocChild::Instruct(instruct));
        self
    }

    pub fn push_element(&mut self, element: Element) -> &mut Self {
        self.children.push(DocChild::Element(element));
        self
    }
}

const INDENT: &str = "  ";

/// `Ox::SyntaxError`. Since Ox 2.14.30 `allow_invalid` defaults to unset, so a character XML 1.0
/// does not allow (a control character other than tab, newline or carriage return) raises
/// instead of being dropped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyntaxError(pub String);

impl std::fmt::Display for SyntaxError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for SyntaxError {}

fn check_valid(c: char) -> Result<(), SyntaxError> {
    if (c as u32) < 0x20 && !matches!(c, '\t' | '\n' | '\r') {
        return Err(SyntaxError(format!(
            "'\\#x{:02x}' is not a valid XML character.",
            c as u32
        )));
    }
    Ok(())
}

fn escape_text(out: &mut String, s: &str) -> Result<(), SyntaxError> {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            c => {
                check_valid(c)?;
                out.push(c);
            }
        }
    }
    Ok(())
}

fn escape_attr(out: &mut String, s: &str) -> Result<(), SyntaxError> {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c => {
                check_valid(c)?;
                out.push(c);
            }
        }
    }
    Ok(())
}

fn write_attributes(out: &mut String, attributes: &[(String, String)]) -> Result<(), SyntaxError> {
    for (name, value) in attributes {
        out.push(' ');
        out.push_str(name);
        out.push_str("=\"");
        escape_attr(out, value)?;
        out.push('"');
    }
    Ok(())
}

fn write_element(out: &mut String, element: &Element, depth: usize) -> Result<(), SyntaxError> {
    for _ in 0..depth {
        out.push_str(INDENT);
    }
    out.push('<');
    out.push_str(&element.name);
    write_attributes(out, &element.attributes)?;

    if element.children.is_empty() {
        out.push_str("/>");
        return Ok(());
    }

    out.push('>');
    for child in &element.children {
        match child {
            Node::Element(child) => {
                out.push('\n');
                write_element(out, child, depth + 1)?;
            }
            Node::Text(text) => escape_text(out, text)?,
        }
    }

    if matches!(element.children.last(), Some(Node::Element(_))) {
        out.push('\n');
        for _ in 0..depth {
            out.push_str(INDENT);
        }
    }
    out.push_str("</");
    out.push_str(&element.name);
    out.push('>');
    Ok(())
}

fn write_instruct(out: &mut String, instruct: &Instruct) -> Result<(), SyntaxError> {
    out.push_str("<?");
    out.push_str(&instruct.target);
    write_attributes(out, &instruct.attributes)?;
    out.push_str("?>");
    Ok(())
}

/// `Ox.dump(document, effort: :tolerant)`.
pub fn dump(document: &Document) -> Result<String, SyntaxError> {
    let mut out = String::new();
    for child in &document.children {
        match child {
            DocChild::Instruct(instruct) => write_instruct(&mut out, instruct)?,
            DocChild::Element(element) => {
                out.push('\n');
                write_element(&mut out, element, 0)?;
            }
        }
    }
    out.push('\n');
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn el(name: &str) -> Element {
        Element::new(name)
    }

    fn text_el(name: &str, text: &str) -> Element {
        let mut e = el(name);
        e.push_text(text);
        e
    }

    fn doc_of(element: Element) -> Document {
        let mut d = Document::new();
        d.push_element(element);
        d
    }

    #[test]
    fn an_element_with_no_children_self_closes() {
        assert_eq!(dump(&doc_of(el("empty"))).unwrap(), "\n<empty/>\n");
    }

    #[test]
    fn a_single_text_child_stays_inline() {
        assert_eq!(
            dump(&doc_of(text_el("t", "Hello"))).unwrap(),
            "\n<t>Hello</t>\n"
        );
    }

    #[test]
    fn adjacent_text_children_concatenate() {
        let mut e = el("t");
        e.push_text("a");
        e.push_text("b");
        assert_eq!(dump(&doc_of(e)).unwrap(), "\n<t>ab</t>\n");
    }

    #[test]
    fn element_children_are_indented_two_spaces_per_level() {
        let mut root = el("root");
        root.push_element(text_el("a", "x"));
        let mut b = el("b");
        b.push_element(text_el("c", "y"));
        root.push_element(b);
        assert_eq!(
            dump(&doc_of(root)).unwrap(),
            "\n<root>\n  <a>x</a>\n  <b>\n    <c>y</c>\n  </b>\n</root>\n"
        );
    }

    #[test]
    fn the_closing_tag_only_gets_a_line_when_the_last_child_is_an_element() {
        let mut r = el("r");
        r.push_text("text");
        r.push_element(text_el("c", "y"));
        assert_eq!(dump(&doc_of(r)).unwrap(), "\n<r>text\n  <c>y</c>\n</r>\n");

        let mut t = el("t");
        t.push_element(text_el("c", "y"));
        t.push_text("tail");
        let mut outer = el("r");
        outer.push_element(t);
        assert_eq!(
            dump(&doc_of(outer)).unwrap(),
            "\n<r>\n  <t>\n    <c>y</c>tail</t>\n</r>\n"
        );
    }

    #[test]
    fn text_escapes_angle_brackets_and_ampersand_but_not_quotes() {
        assert_eq!(
            dump(&doc_of(text_el("t", "a&b"))).unwrap(),
            "\n<t>a&amp;b</t>\n"
        );
        assert_eq!(
            dump(&doc_of(text_el("t", "a<b"))).unwrap(),
            "\n<t>a&lt;b</t>\n"
        );
        assert_eq!(
            dump(&doc_of(text_el("t", "a>b"))).unwrap(),
            "\n<t>a&gt;b</t>\n"
        );
        assert_eq!(
            dump(&doc_of(text_el("t", "a\"b"))).unwrap(),
            "\n<t>a\"b</t>\n"
        );
        assert_eq!(
            dump(&doc_of(text_el("t", "a'b"))).unwrap(),
            "\n<t>a'b</t>\n"
        );
    }

    #[test]
    fn attributes_escape_double_quotes_but_not_single() {
        let mut e = el("t");
        e.set("v", "a\"b");
        assert_eq!(dump(&doc_of(e)).unwrap(), "\n<t v=\"a&quot;b\"/>\n");

        let mut e = el("t");
        e.set("v", "a'b");
        assert_eq!(dump(&doc_of(e)).unwrap(), "\n<t v=\"a'b\"/>\n");
    }

    #[test]
    fn control_characters_raise_like_ox_2_14_30() {
        for cp in (0u32..0x20).filter(|c| !matches!(c, 0x09 | 0x0a | 0x0d)) {
            let c = char::from_u32(cp).unwrap();
            let s = format!("a{c}b");
            let message = format!("'\\#x{cp:02x}' is not a valid XML character.");
            assert_eq!(
                dump(&doc_of(text_el("t", &s))),
                Err(SyntaxError(message.clone())),
                "U+{cp:04X} in text"
            );
            let mut e = el("t");
            e.set("v", &s);
            assert_eq!(
                dump(&doc_of(e)),
                Err(SyntaxError(message)),
                "U+{cp:04X} in an attribute"
            );
        }
    }

    #[test]
    fn tab_and_newline_survive_raw_in_attribute_values() {
        let mut e = el("t");
        e.set("v", "a\nb");
        assert_eq!(dump(&doc_of(e)).unwrap(), "\n<t v=\"a\nb\"/>\n");

        let mut e = el("t");
        e.set("v", "a\tb");
        assert_eq!(dump(&doc_of(e)).unwrap(), "\n<t v=\"a\tb\"/>\n");
    }

    #[test]
    fn an_instruct_leads_without_a_newline_and_attributes_keep_their_order() {
        let mut d = Document::new();
        let mut instruct = Instruct::new("xml");
        instruct.set("version", "1.0").set("encoding", "UTF-8");
        d.push_instruct(instruct);
        let mut rss = el("rss");
        rss.set("version", "2.0")
            .set("xmlns:webfeeds", "http://webfeeds.org/rss/1.0");
        d.push_element(rss);
        assert_eq!(
            dump(&d).unwrap(),
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<rss version=\"2.0\" xmlns:webfeeds=\"http://webfeeds.org/rss/1.0\"/>\n"
        );
    }

    #[test]
    fn setting_an_existing_attribute_keeps_its_position() {
        let mut e = el("t");
        e.set("a", "1").set("b", "2").set("a", "3");
        assert_eq!(dump(&doc_of(e)).unwrap(), "\n<t a=\"3\" b=\"2\"/>\n");
    }

    #[test]
    fn nothing_is_wrapped_however_long() {
        let long = "x".repeat(200);
        let out = dump(&doc_of(text_el("t", &long))).unwrap();
        assert_eq!(out, format!("\n<t>{long}</t>\n"));
    }
}
