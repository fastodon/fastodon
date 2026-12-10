use std::sync::OnceLock;

use regex::Regex;

pub const HTTP_PROTOCOLS: [&str; 2] = ["http", "https"];

pub const LINK_PROTOCOLS: [&str; 11] = [
    "http", "https", "dat", "dweb", "ipfs", "ipns", "ssb", "gopher", "xmpp", "magnet", "gemini",
];

pub const ALLOWED_ELEMENTS: [&str; 20] = [
    "p",
    "br",
    "span",
    "a",
    "del",
    "s",
    "pre",
    "blockquote",
    "code",
    "b",
    "strong",
    "u",
    "i",
    "em",
    "ul",
    "ol",
    "li",
    "ruby",
    "rt",
    "rp",
];

pub const ALLOWED_ATTRIBUTES: [(&str, &[&str]); 6] = [
    ("__all__", &["lang"]),
    ("a", &["href", "rel", "class", "translate"]),
    ("span", &["class", "translate"]),
    ("ol", &["start", "reversed"]),
    ("li", &["value"]),
    ("p", &["class"]),
];

pub const ADDED_ANCHOR_ATTRIBUTES: [(&str, &str); 2] =
    [("rel", "nofollow noopener"), ("target", "_blank")];

fn protocol_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)^[ \t\r\n\x0c\x0b]*([^/#]*?)(?::|&#0*58|&#x0*3a)")
            .expect("protocol regex is valid")
    })
}

pub fn scheme_of(href: Option<&str>) -> Option<String> {
    let href = href?;
    let captures = protocol_regex().captures(href)?;
    Some(captures.get(1)?.as_str().to_lowercase())
}

pub fn href_is_linkable(href: Option<&str>) -> bool {
    match scheme_of(href) {
        Some(scheme) => LINK_PROTOCOLS.contains(&scheme.as_str()),
        None => false,
    }
}

pub fn filter_class(class_attribute: Option<&str>) -> Option<String> {
    let class_list = class_attribute?;

    let kept: Vec<&str> = class_list
        .split(['\t', '\n', '\u{c}', '\r', ' '])
        .filter(|entry| is_allowed_class(entry))
        .collect();

    Some(kept.join(" "))
}

fn is_allowed_class(entry: &str) -> bool {
    for prefix in ["h-", "p-", "u-", "dt-", "e-"] {
        if entry.starts_with(prefix) {
            return true;
        }
    }

    matches!(
        entry,
        "mention" | "hashtag" | "ellipsis" | "invisible" | "quote-inline"
    )
}

pub fn keep_translate_attribute(value: Option<&str>) -> bool {
    value == Some("no")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allowed_schemes_are_linkable() {
        for scheme in LINK_PROTOCOLS {
            let href = format!("{scheme}://example.com");
            assert!(href_is_linkable(Some(&href)), "{href}");
        }
    }

    #[test]
    fn dangerous_schemes_are_rejected() {
        for href in [
            "javascript:alert(1)",
            "JaVaScRiPt:alert(1)",
            "  javascript:alert(1)",
            "\u{b}javascript:alert(1)",
            "data:text/html,<script>alert(1)</script>",
            "vbscript:msgbox(1)",
            "file:///etc/passwd",
            "mailto:a@b.com",
            ":x",
            "x:y",
        ] {
            assert!(!href_is_linkable(Some(href)), "{href} should be rejected");
        }
    }

    #[test]
    fn entity_encoded_colons_are_recognised_as_schemes() {
        for href in [
            "javascript&#58;alert(1)",
            "javascript&#058;alert(1)",
            "javascript&#x3a;alert(1)",
            "javascript&#X3A;alert(1)",
            "javascript&#x03a;alert(1)",
        ] {
            assert_eq!(
                scheme_of(Some(href)).as_deref(),
                Some("javascript"),
                "{href}"
            );
            assert!(!href_is_linkable(Some(href)), "{href}");
        }
    }

    #[test]
    fn a_hash_before_the_colon_makes_it_relative() {
        assert_eq!(scheme_of(Some("&#106;avascript:x")), None);
        assert_eq!(scheme_of(Some("#frag")), None);
    }

    #[test]
    fn relative_references_have_no_scheme_and_are_not_linkable() {
        for href in ["/rel", "rel", "#frag", "?q", "//host/x", ""] {
            assert_eq!(scheme_of(Some(href)), None, "{href}");
            assert!(!href_is_linkable(Some(href)), "{href}");
        }

        assert_eq!(scheme_of(None), None);
        assert!(!href_is_linkable(None));
    }

    #[test]
    fn embedded_nul_does_not_smuggle_a_scheme() {
        assert_eq!(
            scheme_of(Some("java\0script:x")).as_deref(),
            Some("java\0script")
        );
        assert!(!href_is_linkable(Some("java\0script:x")));
        assert!(!href_is_linkable(Some("\0javascript:x")));
    }

    #[test]
    fn a_scheme_needs_no_slashes() {
        assert_eq!(scheme_of(Some("http:x")).as_deref(), Some("http"));
        assert!(href_is_linkable(Some("http:x")));
    }

    #[test]
    fn class_filtering_keeps_only_the_allowlist() {
        assert_eq!(filter_class(Some("h-card")).as_deref(), Some("h-card"));
        assert_eq!(
            filter_class(Some("mention hashtag foo")).as_deref(),
            Some("mention hashtag")
        );
        assert_eq!(filter_class(Some("foo")).as_deref(), Some(""));
        assert_eq!(filter_class(None), None);
    }

    #[test]
    fn class_matching_is_case_sensitive() {
        assert_eq!(filter_class(Some("H-CARD")).as_deref(), Some(""));
        assert_eq!(filter_class(Some("Mention")).as_deref(), Some(""));
    }

    #[test]
    fn a_bare_microformat_prefix_is_kept() {
        assert_eq!(filter_class(Some("p-")).as_deref(), Some("p-"));
        assert_eq!(filter_class(Some("e-")).as_deref(), Some("e-"));
        assert_eq!(filter_class(Some("p")).as_deref(), Some(""));
        assert_eq!(filter_class(Some("-mention")).as_deref(), Some(""));
        assert_eq!(filter_class(Some("invisible2")).as_deref(), Some(""));
    }

    #[test]
    fn class_splitting_uses_its_own_whitespace_set() {
        assert_eq!(
            filter_class(Some("mention\thashtag")).as_deref(),
            Some("mention hashtag")
        );
        assert_eq!(
            filter_class(Some("mention\nhashtag")).as_deref(),
            Some("mention hashtag")
        );
        assert_eq!(
            filter_class(Some("mention\u{b}hashtag")).as_deref(),
            Some("")
        );
        assert_eq!(
            filter_class(Some("mention  hashtag")).as_deref(),
            Some("mention hashtag")
        );
    }

    #[test]
    fn translate_survives_only_as_no() {
        assert!(keep_translate_attribute(Some("no")));
        assert!(!keep_translate_attribute(Some("yes")));
        assert!(!keep_translate_attribute(Some("NO")));
        assert!(!keep_translate_attribute(None));
    }
}

pub const REMOVE_CONTENTS: [&str; 10] = [
    "iframe",
    "math",
    "noembed",
    "noframes",
    "noscript",
    "plaintext",
    "script",
    "style",
    "svg",
    "xmp",
];

pub const WHITESPACE_ELEMENTS: [&str; 26] = [
    "address",
    "article",
    "aside",
    "blockquote",
    "br",
    "dd",
    "div",
    "dl",
    "dt",
    "footer",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "hgroup",
    "hr",
    "li",
    "nav",
    "ol",
    "p",
    "pre",
    "section",
    "ul",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Disposition {
    Keep,
    Unwrap { whitespace: bool },
    RemoveWithContents { whitespace: bool },
}

pub fn disposition(element: &str) -> Disposition {
    if ALLOWED_ELEMENTS.contains(&element) {
        return Disposition::Keep;
    }

    let whitespace = WHITESPACE_ELEMENTS.contains(&element);

    if REMOVE_CONTENTS.contains(&element) {
        Disposition::RemoveWithContents { whitespace }
    } else {
        Disposition::Unwrap { whitespace }
    }
}

pub fn allowed_attributes(element: &str) -> Vec<&'static str> {
    let all: &[&str] = ALLOWED_ATTRIBUTES
        .iter()
        .find(|(name, _)| *name == "__all__")
        .map(|(_, attrs)| *attrs)
        .unwrap_or(&[]);

    let own = ALLOWED_ATTRIBUTES
        .iter()
        .find(|(name, _)| *name == element)
        .map(|(_, attrs)| *attrs);

    let mut allowed: Vec<&'static str> = match own {
        Some(own) => own.iter().chain(all.iter()).copied().collect(),
        None => all.to_vec(),
    };

    allowed.sort_unstable();
    allowed.dedup();
    allowed
}

pub const OEMBED_ELEMENTS: [&str; 4] = ["audio", "iframe", "source", "video"];

pub const OEMBED_ATTRIBUTES: [(&str, &[&str]); 4] = [
    ("audio", &["controls"]),
    (
        "iframe",
        &[
            "allowfullscreen",
            "frameborder",
            "height",
            "scrolling",
            "src",
            "width",
        ],
    ),
    ("source", &["src", "type"]),
    ("video", &["controls", "height", "loop", "width"]),
];

pub const IFRAME_SANDBOX: &str =
    "allow-scripts allow-same-origin allow-popups allow-popups-to-escape-sandbox allow-forms";

pub fn oembed_disposition(element: &str) -> Disposition {
    if OEMBED_ELEMENTS.contains(&element) {
        return Disposition::Keep;
    }

    let whitespace = WHITESPACE_ELEMENTS.contains(&element);

    if REMOVE_CONTENTS.contains(&element) {
        Disposition::RemoveWithContents { whitespace }
    } else {
        Disposition::Unwrap { whitespace }
    }
}

pub fn oembed_allowed_attributes(element: &str) -> &'static [&'static str] {
    OEMBED_ATTRIBUTES
        .iter()
        .find(|(name, _)| *name == element)
        .map(|(_, attrs)| *attrs)
        .unwrap_or(&[])
}

pub fn oembed_needs_protocol_check(element: &str, attribute: &str) -> bool {
    matches!(element, "iframe" | "source") && attribute == "src"
}

pub const UNSAFE_LIBXML_ATTRS_GLOBAL: [&str; 3] = ["action", "href", "src"];

pub const UNSAFE_LIBXML_ATTRS_A: [&str; 1] = ["name"];

pub fn needs_libxml_escaping(element: &str, attribute: &str) -> bool {
    UNSAFE_LIBXML_ATTRS_GLOBAL.contains(&attribute)
        || (element == "a" && UNSAFE_LIBXML_ATTRS_A.contains(&attribute))
}

pub fn escape_unsafe_libxml(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for c in value.chars() {
        match c {
            ' ' => escaped.push_str("%20"),
            '"' => escaped.push_str("%22"),
            other => escaped.push(other),
        }
    }
    escaped
}

#[cfg(test)]
mod engine_tests {
    use super::*;

    #[test]
    fn allowed_elements_are_kept() {
        for element in ALLOWED_ELEMENTS {
            assert_eq!(disposition(element), Disposition::Keep, "{element}");
        }
    }

    #[test]
    fn rejected_elements_unwrap_unless_their_contents_must_go() {
        for element in REMOVE_CONTENTS {
            assert!(
                matches!(disposition(element), Disposition::RemoveWithContents { .. }),
                "{element} must lose its contents"
            );
        }

        assert_eq!(disposition("div"), Disposition::Unwrap { whitespace: true });
        assert_eq!(
            disposition("font"),
            Disposition::Unwrap { whitespace: false }
        );
    }

    #[test]
    fn headings_would_unwrap_with_whitespace_if_not_rewritten_first() {
        for element in ["h1", "h2", "h3", "h4", "h5", "h6"] {
            assert_eq!(
                disposition(element),
                Disposition::Unwrap { whitespace: true },
                "{element}"
            );
        }
    }

    #[test]
    fn every_allowed_element_permits_lang() {
        for element in ALLOWED_ELEMENTS {
            assert!(
                allowed_attributes(element).contains(&"lang"),
                "{element} should allow lang"
            );
        }
    }

    #[test]
    fn element_specific_attributes_are_unioned_with_the_global_ones() {
        assert_eq!(
            allowed_attributes("a"),
            vec!["class", "href", "lang", "rel", "translate"]
        );
        assert_eq!(allowed_attributes("ol"), vec!["lang", "reversed", "start"]);
        assert_eq!(allowed_attributes("code"), vec!["lang"]);
    }

    #[test]
    fn libxml_escaping_targets_only_space_and_quote() {
        assert_eq!(escape_unsafe_libxml("http://x/a b"), "http://x/a%20b");
        assert_eq!(escape_unsafe_libxml("a\"b"), "a%22b");
        assert_eq!(escape_unsafe_libxml("a b\"c"), "a%20b%22c");
        assert_eq!(escape_unsafe_libxml("a\tb\nc"), "a\tb\nc");
        assert_eq!(escape_unsafe_libxml(""), "");
    }

    #[test]
    fn href_is_escaped_but_arbitrary_attributes_are_not() {
        assert!(needs_libxml_escaping("a", "href"));
        assert!(needs_libxml_escaping("span", "href"));
        assert!(needs_libxml_escaping("a", "name"));
        assert!(!needs_libxml_escaping("span", "name"));
        assert!(!needs_libxml_escaping("a", "class"));
    }
}
