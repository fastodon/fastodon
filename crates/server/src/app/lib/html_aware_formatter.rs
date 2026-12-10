use crate::app::lib::text_formatter::{Context, Options, SafeHtml, TextFormatter};
use crate::vendor::ruby_string::is_blank;
use crate::vendor::sanitize::{sanitize_fragment, sanitize_fragment_checked};

pub struct HtmlAwareFormatter<'a> {
    text: &'a str,
    local: bool,
    options: Options,
    context: &'a dyn Context,
}

impl<'a> HtmlAwareFormatter<'a> {
    pub fn new(text: &'a str, local: bool, options: Options, context: &'a dyn Context) -> Self {
        Self {
            text,
            local,
            options,
            context,
        }
    }

    pub fn text(&self) -> &str {
        self.text
    }

    pub fn local(&self) -> bool {
        self.local
    }

    pub fn options(&self) -> &Options {
        &self.options
    }

    pub fn to_html(&self) -> String {
        to_s(self.text, self.local, self.options.clone(), self.context)
    }

    pub fn to_safe_html(&self) -> SafeHtml {
        to_safe_html(self.text, self.local, self.options.clone(), self.context)
    }
}

pub fn reformat(text: &str) -> String {
    if is_blank(text) {
        return String::new();
    }

    sanitize_fragment(text)
}

pub fn to_s_remote(text: &str) -> String {
    if is_blank(text) {
        return String::new();
    }
    sanitize_fragment_checked(text).unwrap_or_default()
}

pub fn to_s_local(text: &str, options: Options, context: &dyn Context) -> String {
    TextFormatter::new(text, options, context).to_html()
}

pub fn to_s(text: &str, local: bool, options: Options, context: &dyn Context) -> String {
    if local {
        to_s_local(text, options, context)
    } else {
        to_s_remote(text)
    }
}

pub fn to_safe_html(text: &str, local: bool, options: Options, context: &dyn Context) -> SafeHtml {
    if local {
        TextFormatter::new(text, options, context).to_safe_html()
    } else {
        SafeHtml::from(to_s_remote(text))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blank_text_yields_the_empty_string() {
        for text in ["", " ", "   ", "\t", "\n", " \t\n ", "\u{a0}", "\u{3000}"] {
            assert_eq!(reformat(text), "", "{text:?} should be blank");
        }
    }

    #[test]
    fn a_byte_order_mark_is_not_blank() {
        assert!(!is_blank("\u{feff}"));
    }

    #[test]
    fn remote_html_is_sanitized() {
        assert_eq!(to_s_remote("<p>hello</p>"), "<p>hello</p>");
        assert_eq!(to_s_remote("<script>alert(1)</script>"), "");
        assert_eq!(to_s_remote("<div>x</div>"), " x ");
    }

    struct TestContext;

    impl Context for TestContext {
        fn tag_url(&self, hashtag: &str) -> String {
            format!("https://local.example/tags/{hashtag}")
        }
        fn is_local_domain(&self, domain: Option<&str>) -> bool {
            domain == Some("local.example")
        }
        fn find_mention(
            &self,
            username: &str,
            domain: Option<&str>,
        ) -> Option<crate::app::lib::text_formatter::Account> {
            Some(crate::app::lib::text_formatter::Account {
                username: username.to_string(),
                domain: domain.map(str::to_string),
                pretty_acct: username.to_string(),
                url: format!("https://local.example/@{username}"),
            })
        }
    }

    #[test]
    fn local_text_is_linkified_not_sanitized() {
        assert_eq!(
            to_s("<b>hi</b>", true, Options::new(), &TestContext),
            "<p>&lt;b&gt;hi&lt;/b&gt;</p>"
        );
        assert_eq!(
            to_s("<b>hi</b>", false, Options::new(), &TestContext),
            "<b>hi</b>"
        );
    }

    #[test]
    fn local_entities_become_links() {
        let html = to_s("hi #tag", true, Options::new(), &TestContext);
        assert!(html.contains("class=\"mention hashtag\""), "{html}");
    }

    #[test]
    fn blank_local_text_still_renders_a_quoted_status() {
        let options = Options {
            quoted_status_url: Some("https://example.com/s/1".into()),
            ..Options::new()
        };
        let html = to_s("", true, options, &TestContext);
        assert!(html.contains("quote-inline"), "{html}");
        assert_eq!(to_s("", false, Options::new(), &TestContext), "");
    }

    #[test]
    fn remote_anchors_get_the_added_attributes() {
        assert_eq!(
            to_s_remote(r#"<a href="https://x/">l</a>"#),
            r#"<a href="https://x/" rel="nofollow noopener" target="_blank">l</a>"#
        );
    }

    #[test]
    fn object_surface_and_safe_result_match_the_class() {
        let formatter =
            HtmlAwareFormatter::new("<b>x</b>", false, Options::default(), &TestContext);
        assert_eq!(formatter.text(), "<b>x</b>");
        assert!(!formatter.local());
        assert!(formatter.options().multiline);
        assert_eq!(formatter.to_html(), "<b>x</b>");
        assert_eq!(formatter.to_safe_html().as_str(), "<b>x</b>");
    }
}
