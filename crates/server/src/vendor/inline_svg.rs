use crate::vendor::xml::{Document, Element, Mode, Node};

fn parse_xml(source: &str) -> Option<Document> {
    Document::parse(source, Mode::Recover).ok()
}

fn first_svg(document: &mut Document) -> Option<&mut Element> {
    document
        .root_mut()
        .find_mut(&|element| element.local_name().eq_ignore_ascii_case("svg"))
}

/// The gem's transformations each reparse the previous one's HTML, then change the first `<svg>`.
fn with_svg(document: Document, mutate: impl FnOnce(&mut Element)) -> Document {
    let Some(mut reparsed) = parse_xml(&document.to_html()) else {
        return document;
    };
    if let Some(svg) = first_svg(&mut reparsed) {
        mutate(svg);
    }
    reparsed
}

fn apply_class(svg: &mut Element, value: &str) {
    let existing = svg.attribute("class").unwrap_or_default();
    let mut classes: Vec<String> = existing
        .split_ascii_whitespace()
        .map(str::to_owned)
        .collect();
    classes.push(value.to_owned());
    svg.set_attribute("class", &classes.join(" "));
}

fn apply_data(svg: &mut Element, pairs: &[(String, String)]) {
    for (name, value) in pairs {
        svg.set_attribute(&format!("data-{}", name.replace('_', "-")), value);
    }
}

/// `Transformations::Title`: drops the file's own `<title>` elements and makes a new one the
/// first child of the `<svg>`.
fn apply_title(svg: &mut Element, value: &str) {
    remove_titles(svg);
    // Nokogiri's `relink_namespace`: a reparented element without a namespace takes the default
    // one in scope, so the HTML serializer treats it as foreign content rather than an HTML
    // `<title>` followed by a newline.
    let title = Element {
        name: "title".to_owned(),
        namespace: svg.default_namespace.clone(),
        default_namespace: svg.default_namespace.clone(),
        declarations: Vec::new(),
        attributes: Vec::new(),
        // `content=` stores the text as it is.
        children: vec![Node::Text(value.to_owned())],
    };
    svg.children.insert(0, Node::Element(title));
}

fn remove_titles(element: &mut Element) {
    element
        .children
        .retain(|child| !matches!(child, Node::Element(child) if child.local_name() == "title"));
    for child in &mut element.children {
        if let Node::Element(child) = child {
            remove_titles(child);
        }
    }
}

/// The options of `inline_svg_tag` this app uses, applied in the gem's priority order: `title`
/// first, then `class`, `data` and `view_box`.
#[derive(Debug, Clone, Copy, Default)]
pub struct Transformations<'a> {
    pub title: Option<&'a str>,
    /// `aria_hidden:`, applied before `class` as in the gem's pipeline.
    pub aria_hidden: Option<&'a str>,
    pub class: Option<&'a str>,
    pub data: &'a [(String, String)],
    pub view_box: Option<&'a str>,
}

/// `without_empty_values`: a blank option is no transformation.
fn given(value: Option<&str>) -> Option<&str> {
    value.filter(|value| !value.is_empty())
}

pub fn generate_html_from(svg_source: &str, transformations: &Transformations<'_>) -> String {
    let Some(mut document) = parse_xml(svg_source) else {
        return String::new();
    };

    if let Some(title) = given(transformations.title) {
        document = with_svg(document, |svg| apply_title(svg, title));
    }
    if let Some(value) = given(transformations.aria_hidden) {
        document = with_svg(document, |svg| svg.set_attribute("aria-hidden", value));
    }
    if let Some(class) = given(transformations.class) {
        document = with_svg(document, |svg| apply_class(svg, class));
    }
    if !transformations.data.is_empty() {
        document = with_svg(document, |svg| apply_data(svg, transformations.data));
    }
    if let Some(view_box) = given(transformations.view_box) {
        document = with_svg(document, |svg| svg.set_attribute("viewBox", view_box));
    }

    document.to_html().trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SVG: &str =
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="24"><path d="M0 0"/></svg>"#;

    #[test]
    fn a_bare_render_serializes_once() {
        let out = generate_html_from(SVG, &Transformations::default());
        assert!(out.starts_with("<svg"), "{out}");
        assert!(out.contains("<path d=\"M0 0\"></path>"), "{out}");
        assert!(!out.contains("class="), "{out}");
    }

    #[test]
    fn a_class_is_appended_to_the_files_own() {
        let out = generate_html_from(
            r#"<svg xmlns="http://www.w3.org/2000/svg" class="  a   b "><path d="M0 0"/></svg>"#,
            &Transformations {
                class: Some("icon material-check"),
                ..Transformations::default()
            },
        );
        assert!(out.contains(r#"class="a b icon material-check""#), "{out}");
    }

    #[test]
    fn data_keys_are_dasherized() {
        let data = [("a_b_c".to_owned(), "1".to_owned())];
        let out = generate_html_from(
            SVG,
            &Transformations {
                data: &data,
                ..Transformations::default()
            },
        );
        assert!(out.contains(r#"data-a-b-c="1""#), "{out}");
    }

    #[test]
    fn a_document_without_an_svg_element_is_left_alone() {
        let out = generate_html_from(
            "<div><p>x</p></div>",
            &Transformations {
                class: Some("icon"),
                ..Transformations::default()
            },
        );
        assert!(!out.contains("class="), "{out}");
    }

    #[test]
    fn a_truncated_file_keeps_the_elements_it_completed() {
        // libxml2 would also recover the unfinished `<svg` tag itself; no shipped icon is broken.
        assert_eq!(generate_html_from("<svg", &Transformations::default()), "");
        assert_eq!(
            generate_html_from("<svg><path d=\"M0\"/><g", &Transformations::default()),
            "<svg><path d=\"M0\"></path></svg>"
        );
    }

    #[test]
    fn a_title_replaces_the_files_own_and_comes_first() {
        let out = generate_html_from(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1 1"><g><title>old</title></g><path d="M0 0"/></svg>"#,
            &Transformations {
                title: Some("A & B"),
                view_box: Some("0 0 2 2"),
                ..Transformations::default()
            },
        );
        assert!(out.contains(r#"viewBox="0 0 2 2""#), "{out}");
        // The inline_svg gem's output for the same input and options.
        assert_eq!(
            out,
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 2 2"><title>A &amp; B</title><g></g><path d="M0 0"></path></svg>"#
        );
    }

    #[test]
    fn input_with_no_root_yields_nothing() {
        for source in ["", "not xml"] {
            assert_eq!(
                generate_html_from(source, &Transformations::default()),
                "",
                "{source:?}"
            );
        }
    }
}
