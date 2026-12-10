use std::sync::OnceLock;

use regex::Regex;
use scraper::{node::Node, Html};

fn newline_tags_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)(<br />|<br>|</p>)+").expect("newline tags regex is valid"))
}

const REMOVED_ELEMENTS: [&str; 10] = [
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

fn insert_newlines(text: &str) -> String {
    newline_tags_regex()
        .replace_all(text, |captures: &regex::Captures| {
            format!("{}\n", &captures[0])
        })
        .into_owned()
}

fn chomp(text: &str) -> &str {
    if let Some(stripped) = text.strip_suffix("\r\n") {
        stripped
    } else if let Some(stripped) = text.strip_suffix('\n') {
        stripped
    } else {
        text.strip_suffix('\r').unwrap_or(text)
    }
}

fn is_removed(element: &scraper::node::Element) -> bool {
    REMOVED_ELEMENTS.contains(&element.name())
}

fn text_content(fragment: &Html) -> String {
    let mut out = String::new();
    let mut stack: Vec<_> = fragment.tree.root().children().rev().collect();

    while let Some(node) = stack.pop() {
        match node.value() {
            Node::Element(element) => {
                if is_removed(element) {
                    continue;
                }
                stack.extend(node.children().rev());
            }
            Node::Text(text) => out.push_str(text),
            _ => stack.extend(node.children().rev()),
        }
    }

    out
}

pub fn to_plain_text(text: &str, local: bool) -> String {
    if local {
        return text.to_string();
    }

    let fragment = crate::vendor::html_parse::parse_fragment(&insert_newlines(text));
    chomp(&text_content(&fragment)).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    mod rspec_parity {
        use super::*;

        #[test]
        fn when_status_is_local_returns_the_raw_text() {
            let text = "<p>a text by a nerd who uses an HTML tag in text</p>";
            assert_eq!(to_plain_text(text, true), text);
        }

        #[test]
        fn strips_inline_html_tags() {
            assert_eq!(
                to_plain_text("<b>Lorem</b> <em>ipsum</em>", false),
                "Lorem ipsum"
            );
        }

        #[test]
        fn inserts_a_newline_for_p_tags() {
            assert_eq!(
                to_plain_text("<p>Lorem</p><p>ipsum</p>", false),
                "Lorem\nipsum"
            );
        }

        #[test]
        fn inserts_a_newline_for_a_single_br() {
            assert_eq!(to_plain_text("Lorem<br>ipsum", false), "Lorem\nipsum");
        }

        #[test]
        fn inserts_a_single_newline_for_consecutive_brs() {
            assert_eq!(
                to_plain_text("Lorem<br><br><br>ipsum", false),
                "Lorem\nipsum"
            );
        }

        #[test]
        fn unescapes_html_entities() {
            assert_eq!(
                to_plain_text("Lorem &amp; ipsum &#x2764;", false),
                "Lorem & ipsum ❤"
            );
        }

        #[test]
        fn strips_script_tags_and_their_contents() {
            assert_eq!(
                to_plain_text("Lorem <script> alert(\"Booh!\") </script>ipsum", false),
                "Lorem ipsum"
            );
        }

        #[test]
        fn strips_html_comments() {
            assert_eq!(
                to_plain_text("Lorem <!-- Booh! -->ipsum", false),
                "Lorem ipsum"
            );
        }

        #[test]
        fn keeps_the_text_of_ruby_annotations() {
            assert_eq!(
                to_plain_text(
                    "<p>Lorem <ruby>明日 <rp>(</rp><rt>Ashita</rt><rp>)</rp></ruby> ipsum</p>",
                    false
                ),
                "Lorem 明日 (Ashita) ipsum"
            );
        }
    }

    #[test]
    fn newline_insertion_is_literal_about_the_tags_it_matches() {
        assert_eq!(insert_newlines("a<br>b"), "a<br>\nb");
        assert_eq!(insert_newlines("a<br />b"), "a<br />\nb");
        assert_eq!(insert_newlines("a<br/>b"), "a<br/>b");
        assert_eq!(insert_newlines("a<BR>b"), "a<BR>\nb");
    }

    #[test]
    fn unmatched_br_variants_still_vanish_but_without_a_newline() {
        assert_eq!(to_plain_text("Lorem<br/>ipsum", false), "Loremipsum");
        assert_eq!(to_plain_text("Lorem<br>ipsum", false), "Lorem\nipsum");
    }

    #[test]
    fn chomps_only_one_trailing_newline() {
        assert_eq!(chomp("a\n"), "a");
        assert_eq!(chomp("a\n\n"), "a\n");
        assert_eq!(chomp("a\r\n"), "a");
        assert_eq!(chomp("a"), "a");
        assert_eq!(chomp(""), "");
    }

    #[test]
    fn removes_every_sanitized_element() {
        for element in REMOVED_ELEMENTS {
            let html = format!("before<{element}>hidden</{element}>after");
            let plain = to_plain_text(&html, false);
            assert!(
                !plain.contains("hidden"),
                "{element} contents leaked: {plain:?}"
            );
        }
    }

    #[test]
    fn foreign_content_is_stripped_unlike_in_ruby() {
        assert_eq!(to_plain_text("x<math>SECRET</math>y", false), "xy");
        assert_eq!(to_plain_text("x<svg>SECRET</svg>y", false), "xy");
        assert_eq!(
            to_plain_text("x<svg><script>SECRET</script></svg>y", false),
            "xy"
        );
        assert_eq!(
            to_plain_text("x<math><style>SECRET</style></math>y", false),
            "xy"
        );
    }

    #[test]
    fn local_text_is_never_touched() {
        let text = "<script>x</script><br>&amp;";
        assert_eq!(to_plain_text(text, true), text);
    }
}
