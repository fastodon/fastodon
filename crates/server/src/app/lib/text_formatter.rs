use crate::app::lib::extractor::{extract_entities, Entity};
use crate::vendor::action_view::escape_once_html;
use crate::vendor::ruby_string::is_blank;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SafeHtml(String);

impl SafeHtml {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn into_string(self) -> String {
        self.0
    }
}

impl std::ops::Deref for SafeHtml {
    type Target = str;

    fn deref(&self) -> &Self::Target {
        self.as_str()
    }
}

impl std::fmt::Display for SafeHtml {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.as_str())
    }
}

impl From<String> for SafeHtml {
    fn from(html: String) -> Self {
        Self(html)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    pub username: String,

    pub domain: Option<String>,

    pub pretty_acct: String,

    pub url: String,
}

pub trait Context {
    fn tag_url(&self, hashtag: &str) -> String;

    fn is_local_domain(&self, domain: Option<&str>) -> bool;

    fn find_mention(&self, username: &str, domain: Option<&str>) -> Option<Account>;
}

#[derive(Debug, Clone)]
pub struct Options {
    pub multiline: bool,
    pub with_domains: bool,
    pub with_rel_me: bool,

    pub preloaded_accounts: Option<Vec<Account>>,

    pub quoted_status_url: Option<String>,
}

impl Options {
    pub fn new() -> Self {
        Self {
            multiline: true,
            with_domains: false,
            with_rel_me: false,
            preloaded_accounts: None,
            quoted_status_url: None,
        }
    }
}

impl Default for Options {
    fn default() -> Self {
        Self::new()
    }
}

pub const DEFAULT_REL: [&str; 2] = ["nofollow", "noopener"];

fn squish(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_space = false;
    for c in s.trim_matches(|c: char| c.is_whitespace()).chars() {
        if c.is_whitespace() {
            in_space = true;
            continue;
        }
        if in_space {
            out.push(' ');
            in_space = false;
        }
        out.push(c);
    }
    out
}

pub fn simple_format(text: &str) -> String {
    if is_blank(text) {
        return "<p></p>".to_string();
    }

    let normalized = {
        let mut out = String::with_capacity(text.len());
        let mut chars = text.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '\r' {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                out.push('\n');
            } else {
                out.push(c);
            }
        }
        out
    };

    let paragraphs: Vec<String> = split_paragraphs(&normalized)
        .into_iter()
        .map(|paragraph| format!("<p>{}</p>", insert_breaks(&paragraph)))
        .collect();

    if paragraphs.is_empty() {
        return "<p></p>".to_string();
    }
    paragraphs.join("\n\n")
}

fn split_paragraphs(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut parts: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '\n' && i + 1 < chars.len() && chars[i + 1] == '\n' {
            while i < chars.len() && chars[i] == '\n' {
                i += 1;
            }
            parts.push(std::mem::take(&mut current));
            continue;
        }
        current.push(chars[i]);
        i += 1;
    }
    parts.push(current);
    while parts.last().is_some_and(String::is_empty) {
        parts.pop();
    }
    parts
}

fn insert_breaks(paragraph: &str) -> String {
    let chars: Vec<char> = paragraph.chars().collect();
    let mut out = String::with_capacity(paragraph.len());
    for (i, &c) in chars.iter().enumerate() {
        out.push(c);
        let preceded = i > 0 && chars[i - 1] != '\n';
        let followed = chars.get(i + 1).is_some_and(|&next| next != '\n');
        if c == '\n' && preceded && followed {
            out.push_str("<br />");
        }
    }
    out
}

fn url_prefix_len(url: &str) -> usize {
    for scheme in ["https://", "http://"] {
        if let Some(rest) = url.strip_prefix(scheme) {
            let www = if rest.starts_with("www.") { 4 } else { 0 };
            return scheme.chars().count() + www;
        }
    }
    if url.starts_with("xmpp:") {
        return 5;
    }
    0
}

pub fn shortened_link(url: &str, rel_me: bool) -> String {
    let Ok(parsed) = crate::vendor::addressable_uri::Uri::parse_str(url) else {
        return escape_once_html(url);
    };

    let url = &parsed.to_s();
    let url = url.as_str();

    let chars: Vec<char> = url.chars().collect();
    let prefix_len = url_prefix_len(url);
    let prefix: String = chars[..prefix_len].iter().collect();

    let rest_len = chars.len() - prefix_len;
    let display_end = (prefix_len + 30).min(chars.len());
    let mut display: String = chars[prefix_len..display_end].iter().collect();
    let mut suffix: String = chars[display_end..].iter().collect();
    let mut cutoff = rest_len > 30;

    if suffix.chars().count() == 1 {
        display.push_str(&suffix);
        suffix = String::new();
        cutoff = false;
    }

    let mut rel = DEFAULT_REL.to_vec();
    if rel_me {
        rel.push("me");
    }
    let rel = rel.join(" ");
    format!(
        "<a href=\"{}\" target=\"_blank\" rel=\"{}\" translate=\"no\">\
         <span class=\"invisible\">{}</span>\
         <span class=\"{}\">{}</span>\
         <span class=\"invisible\">{}</span></a>",
        escape_once_html(url),
        escape_once_html(&rel),
        escape_once_html(&prefix),
        if cutoff { "ellipsis" } else { "" },
        escape_once_html(&display),
        escape_once_html(&suffix)
    )
}

pub fn link_to_mention(account: &Account, with_domain: bool) -> String {
    let display = if with_domain {
        &account.pretty_acct
    } else {
        &account.username
    };
    squish(&format!(
        "<span class=\"h-card\" translate=\"no\"><a href=\"{}\" class=\"u-url mention\">@<span>{}</span></a></span>",
        escape_once_html(&account.url),
        escape_once_html(display)
    ))
}

pub struct TextFormatter<'a> {
    text: &'a str,
    options: Options,
    context: &'a dyn Context,
}

impl<'a> TextFormatter<'a> {
    pub fn new(text: &'a str, options: Options, context: &'a dyn Context) -> Self {
        Self {
            text,
            options,
            context,
        }
    }

    pub fn with_defaults(text: &'a str, context: &'a dyn Context) -> Self {
        Self::new(text, Options::default(), context)
    }

    pub fn text(&self) -> &str {
        self.text
    }

    pub fn options(&self) -> &Options {
        &self.options
    }

    pub fn entities(&self) -> Vec<Entity> {
        extract_entities(self.text)
    }

    pub fn to_html(&self) -> String {
        if is_blank(self.text) {
            return self.add_quote_fallback(String::new());
        }

        let mut html = self.rewrite();
        if self.options.multiline {
            html = simple_format(&html).replace('\n', "");
        }
        if self.options.quoted_status_url.is_some() {
            html = self.add_quote_fallback(html);
        }
        html
    }

    pub fn to_safe_html(&self) -> SafeHtml {
        SafeHtml(self.to_html())
    }

    fn rewrite(&self) -> String {
        let chars: Vec<char> = self.text.chars().collect();
        let mut entities = self.entities();
        entities.sort_by_key(|entity| entity.indices()[0]);

        let mut result = String::new();
        let mut last_index = 0usize;
        for entity in &entities {
            let [start, end] = entity.indices();
            let gap: String = chars[last_index.min(chars.len())..start.min(chars.len())]
                .iter()
                .collect();
            result.push_str(&escape_once_html(&gap));
            result.push_str(&self.link_for(entity));
            last_index = end;
        }
        let tail: String = chars[last_index.min(chars.len())..].iter().collect();
        result.push_str(&escape_once_html(&tail));
        result
    }

    fn link_for(&self, entity: &Entity) -> String {
        match entity {
            Entity::Url(url) => shortened_link(&url.url, self.options.with_rel_me),
            Entity::Hashtag(hashtag) => self.link_to_hashtag(&hashtag.hashtag),
            Entity::Mention(mention) => self.link_to_mention(&mention.screen_name),
        }
    }

    fn link_to_hashtag(&self, hashtag: &str) -> String {
        squish(&format!(
            "<a href=\"{}\" class=\"mention hashtag\" rel=\"tag\">#<span>{}</span></a>",
            escape_once_html(&self.context.tag_url(hashtag)),
            escape_once_html(hashtag)
        ))
    }

    fn link_to_mention(&self, screen_name: &str) -> String {
        let (username, domain) = match screen_name.split_once('@') {
            Some((username, domain)) => (username, Some(domain)),
            None => (screen_name, None),
        };

        let domain = if self.context.is_local_domain(domain) {
            None
        } else {
            domain
        };

        let mut same_username_hits: Option<usize> = None;

        let preloaded = self
            .options
            .preloaded_accounts
            .as_ref()
            .filter(|accounts| !accounts.is_empty());
        let account = match preloaded {
            Some(preloaded) => {
                let mut hits = 0usize;
                let mut found: Option<&Account> = None;
                for other in preloaded {
                    let same_username = other.username.eq_ignore_ascii_case(username);

                    let same_domain = match (&other.domain, domain) {
                        (None, None) => true,
                        (None, Some(_)) => false,
                        (Some(_), None) => false,
                        (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
                    };
                    if same_username && !same_domain {
                        hits += 1;
                    } else if same_username && same_domain {
                        found = Some(other);
                    }
                }
                same_username_hits = Some(hits);
                found.cloned()
            }
            None => self.context.find_mention(username, domain),
        };

        let Some(account) = account else {
            return format!("@{}", escape_once_html(screen_name));
        };

        let with_domain =
            same_username_hits.is_some_and(|hits| hits > 0) || self.options.with_domains;
        link_to_mention(&account, with_domain)
    }

    fn add_quote_fallback(&self, html: String) -> String {
        let Some(url) = &self.options.quoted_status_url else {
            return html;
        };
        if is_blank(url) || html.contains(url.as_str()) {
            return html;
        }
        squish(&format!(
            "<p class=\"quote-inline\">RE: {}</p>{html}",
            shortened_link(url, false)
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestContext;

    impl Context for TestContext {
        fn tag_url(&self, hashtag: &str) -> String {
            format!("https://local.example/tags/{hashtag}")
        }
        fn is_local_domain(&self, domain: Option<&str>) -> bool {
            domain == Some("local.example")
        }
        fn find_mention(&self, username: &str, domain: Option<&str>) -> Option<Account> {
            if username.starts_with("missing") {
                return None;
            }
            Some(Account {
                username: username.to_string(),
                domain: domain.map(str::to_string),
                pretty_acct: match domain {
                    Some(domain) => format!("{username}@{domain}"),
                    None => username.to_string(),
                },
                url: format!("https://local.example/@{username}"),
            })
        }
    }

    fn render(text: &str) -> String {
        TextFormatter::with_defaults(text, &TestContext).to_html()
    }

    #[test]
    fn escapes_exactly_the_erb_set() {
        assert_eq!(
            escape_once_html("a&b<c>d\"e'f"),
            "a&amp;b&lt;c&gt;d&quot;e&#39;f"
        );

        assert_eq!(escape_once_html("a/b`c"), "a/b`c");
    }

    #[test]
    fn plain_text_is_wrapped_in_a_paragraph() {
        assert_eq!(render("hello"), "<p>hello</p>");
    }

    #[test]
    fn single_newlines_become_breaks_and_double_newlines_split_paragraphs() {
        assert_eq!(render("a\nb"), "<p>a<br />b</p>");
        assert_eq!(render("a\n\nb"), "<p>a</p><p>b</p>");
        assert_eq!(render("a\n\n\nb"), "<p>a</p><p>b</p>");
    }

    #[test]
    fn a_trailing_or_leading_newline_gets_no_break() {
        assert_eq!(render("a\n"), "<p>a</p>");
        assert_eq!(render("\na"), "<p>a</p>");
    }

    #[test]
    fn blank_text_renders_nothing() {
        assert_eq!(render(""), "");
        assert_eq!(render("   "), "");
    }

    #[test]
    fn default_options_and_public_surface_match_the_class() {
        assert!(Options::default().multiline);
        assert_eq!(DEFAULT_REL, ["nofollow", "noopener"]);
        let formatter = TextFormatter::with_defaults("#tag", &TestContext);
        assert_eq!(formatter.text(), "#tag");
        assert!(formatter.options().multiline);
        assert_eq!(formatter.entities().len(), 1);
        assert_eq!(formatter.to_safe_html().as_str(), formatter.to_html());
    }

    #[test]
    fn a_url_becomes_a_shortened_link() {
        let html = render("see https://example.com/ here");
        assert!(html.contains("href=\"https://example.com/\""), "{html}");
        assert!(
            html.contains("<span class=\"invisible\">https://</span>"),
            "{html}"
        );
        assert!(
            html.contains("<span class=\"\">example.com/</span>"),
            "{html}"
        );
    }

    #[test]
    fn a_long_url_is_truncated_with_an_ellipsis_class() {
        let url = format!("https://example.com/{}", "a".repeat(40));
        let html = shortened_link(&url, false);
        assert!(html.contains("class=\"ellipsis\""), "{html}");

        assert!(
            html.contains("<span class=\"ellipsis\">example.com/aaaaaaaaaaaaaaaaaa</span>"),
            "{html}"
        );
    }

    #[test]
    fn a_one_character_overflow_reverts_the_truncation() {
        let url = format!("https://{}", "a".repeat(31));
        let html = shortened_link(&url, false);
        assert!(html.contains("class=\"\""), "should not be cut off: {html}");
        assert!(
            html.contains(&format!("<span class=\"\">{}</span>", "a".repeat(31))),
            "{html}"
        );
        assert!(
            html.ends_with("<span class=\"invisible\"></span></a>"),
            "{html}"
        );
    }

    #[test]
    fn magnet_links_show_their_scheme_but_xmpp_hides_it() {
        let magnet = shortened_link(
            "magnet:?xt=urn:btih:abcdefghijklmnopqrstuvwxyz012345",
            false,
        );
        assert!(
            magnet.contains("<span class=\"invisible\"></span>"),
            "{magnet}"
        );

        let xmpp = shortened_link("xmpp:user@example.com", false);
        assert!(
            xmpp.contains("<span class=\"invisible\">xmpp:</span>"),
            "{xmpp}"
        );
    }

    #[test]
    fn rel_me_appends_to_the_default_rel() {
        assert!(shortened_link("https://e.com/", true).contains("rel=\"nofollow noopener me\""));
        assert!(shortened_link("https://e.com/", false).contains("rel=\"nofollow noopener\""));
    }

    #[test]
    fn an_unparseable_url_falls_back_to_escaped_text() {
        assert_eq!(shortened_link("http://a b/", false), "http://a b/");
        assert_eq!(shortened_link("http://", false), "http://");
    }

    #[test]
    fn a_hashtag_becomes_a_tag_link() {
        assert_eq!(
            render("#cats"),
            "<p><a href=\"https://local.example/tags/cats\" class=\"mention hashtag\" rel=\"tag\">#<span>cats</span></a></p>"
        );
    }

    #[test]
    fn a_mention_becomes_an_h_card() {
        let html = render("@bob");
        assert!(html.contains("class=\"h-card\""), "{html}");
        assert!(html.contains("<a href=\"https://local.example/@bob\" class=\"u-url mention\">@<span>bob</span></a>"), "{html}");
    }

    #[test]
    fn an_unresolvable_mention_stays_plain_text() {
        assert_eq!(render("@missing"), "<p>@missing</p>");
    }

    #[test]
    fn text_around_entities_is_escaped() {
        assert_eq!(
            render("<b> #tag"),
            "<p>&lt;b&gt; <a href=\"https://local.example/tags/tag\" class=\"mention hashtag\" rel=\"tag\">#<span>tag</span></a></p>"
        );
    }

    #[test]
    fn multiline_false_skips_the_paragraph_wrapping() {
        let options = Options {
            multiline: false,
            ..Options::new()
        };
        let html = TextFormatter::new("a\nb", options, &TestContext).to_html();
        assert_eq!(html, "a\nb");
    }

    #[test]
    fn ambiguous_preloaded_usernames_render_with_a_domain() {
        let accounts = vec![
            Account {
                username: "bob".into(),
                domain: None,
                pretty_acct: "bob".into(),
                url: "https://local.example/@bob".into(),
            },
            Account {
                username: "bob".into(),
                domain: Some("other.example".into()),
                pretty_acct: "bob@other.example".into(),
                url: "https://other.example/@bob".into(),
            },
        ];
        let options = Options {
            preloaded_accounts: Some(accounts),
            ..Options::new()
        };
        let html = TextFormatter::new("@bob", options, &TestContext).to_html();
        assert!(
            html.contains("<span>bob</span>"),
            "one hit on another domain: {html}"
        );
    }

    #[test]
    fn an_empty_preloaded_list_falls_back_to_the_cache() {
        let options = Options {
            preloaded_accounts: Some(Vec::new()),
            ..Options::new()
        };
        let html = TextFormatter::new("@bob", options, &TestContext).to_html();
        assert!(
            html.contains("class=\"h-card\""),
            "should resolve via the cache: {html}"
        );
    }

    #[test]
    fn a_quoted_status_prepends_a_quote_line() {
        let options = Options {
            quoted_status_url: Some("https://example.com/s/1".into()),
            ..Options::new()
        };
        let html = TextFormatter::new("hi", options, &TestContext).to_html();
        assert!(
            html.starts_with("<p class=\"quote-inline\">RE: <a href=\"https://example.com/s/1\""),
            "{html}"
        );
        assert!(html.ends_with("<p>hi</p>"), "{html}");
    }

    #[test]
    fn a_quoted_status_already_present_is_not_repeated() {
        let options = Options {
            quoted_status_url: Some("https://example.com/s/1".into()),
            ..Options::new()
        };
        let html =
            TextFormatter::new("see https://example.com/s/1", options, &TestContext).to_html();
        assert!(!html.contains("quote-inline"), "{html}");
    }

    #[test]
    fn squish_collapses_whitespace_runs() {
        assert_eq!(squish("  a   b \n c  "), "a b c");
        assert_eq!(squish(""), "");
    }
}
