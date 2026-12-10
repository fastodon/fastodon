use crate::vendor::ox_dump::{dump, Document, Element, Instruct};
use crate::vendor::rfc822::{to_rfc822, Timestamp};
use crate::vendor::ruby_string::is_blank;

fn create_element(name: &str, content: Option<&str>, build: impl FnOnce(&mut Element)) -> Element {
    let mut element = Element::new(name);
    build(&mut element);
    if let Some(content) = content {
        if !is_blank(content) {
            element.push_text(content);
        }
    }
    element
}

fn append_element(
    root: &mut Element,
    name: &str,
    content: Option<&str>,
    build: impl FnOnce(&mut Element),
) {
    root.push_element(create_element(name, content, build));
}

fn noop(_: &mut Element) {}

pub struct Channel {
    root: Element,
}

impl Channel {
    fn new() -> Self {
        Self {
            root: Element::new("channel"),
        }
    }

    pub fn title(&mut self, str: &str) -> &mut Self {
        append_element(&mut self.root, "title", Some(str), noop);
        self
    }

    pub fn link(&mut self, str: &str) -> &mut Self {
        append_element(&mut self.root, "link", Some(str), noop);
        self
    }

    pub fn last_build_date(&mut self, date: Timestamp) -> &mut Self {
        append_element(
            &mut self.root,
            "lastBuildDate",
            Some(&to_rfc822(date)),
            noop,
        );
        self
    }

    pub fn image(&mut self, url: &str, title: &str, link: &str) -> &mut Self {
        append_element(&mut self.root, "image", None, |image| {
            image.push_element(create_element("url", Some(url), noop));
            image.push_element(create_element("title", Some(title), noop));
            image.push_element(create_element("link", Some(link), noop));
        });
        self
    }

    pub fn description(&mut self, str: &str) -> &mut Self {
        append_element(&mut self.root, "description", Some(str), noop);
        self
    }

    pub fn generator(&mut self, str: &str) -> &mut Self {
        append_element(&mut self.root, "generator", Some(str), noop);
        self
    }

    pub fn icon(&mut self, str: &str) -> &mut Self {
        append_element(&mut self.root, "webfeeds:icon", Some(str), noop);
        self
    }

    pub fn logo(&mut self, str: &str) -> &mut Self {
        append_element(&mut self.root, "webfeeds:logo", Some(str), noop);
        self
    }

    pub fn item(&mut self, build: impl FnOnce(&mut Item)) -> &mut Self {
        let mut item = Item::new();
        build(&mut item);
        self.root.push_element(item.root);
        self
    }
}

pub struct Item {
    root: Element,
}

impl Item {
    fn new() -> Self {
        Self {
            root: Element::new("item"),
        }
    }

    pub fn title(&mut self, str: &str) -> &mut Self {
        append_element(&mut self.root, "title", Some(str), noop);
        self
    }

    pub fn link(&mut self, str: &str) -> &mut Self {
        append_element(&mut self.root, "guid", Some(str), |guid| {
            guid.set("isPermaLink", "true");
        });
        append_element(&mut self.root, "link", Some(str), noop);
        self
    }

    pub fn pub_date(&mut self, date: Timestamp) -> &mut Self {
        append_element(&mut self.root, "pubDate", Some(&to_rfc822(date)), noop);
        self
    }

    pub fn description(&mut self, str: &str) -> &mut Self {
        append_element(&mut self.root, "description", Some(str), noop);
        self
    }

    pub fn category(&mut self, str: &str) -> &mut Self {
        append_element(&mut self.root, "category", Some(str), noop);
        self
    }

    /// A nil `type` or `size` (an attachment without them) is written as an empty attribute,
    /// as Ox writes `nil`.
    pub fn enclosure(&mut self, url: &str, r#type: Option<&str>, size: Option<i64>) -> &mut Self {
        append_element(&mut self.root, "enclosure", None, |enclosure| {
            enclosure
                .set("url", url)
                .set("length", ox_attribute(size))
                .set("type", r#type.unwrap_or_default());
        });
        self
    }

    pub fn media_content(
        &mut self,
        url: &str,
        r#type: Option<&str>,
        size: Option<i64>,
        build: impl FnOnce(&mut MediaContent),
    ) -> &mut Self {
        let mut content = MediaContent::new(url, r#type, size);
        build(&mut content);
        self.root.push_element(content.root);
        self
    }
}

/// `element[name] = value` of an Integer or nil.
fn ox_attribute(value: Option<i64>) -> String {
    value.map(|value| value.to_string()).unwrap_or_default()
}

pub struct MediaContent {
    root: Element,
}

impl MediaContent {
    fn new(url: &str, r#type: Option<&str>, size: Option<i64>) -> Self {
        let mut root = Element::new("media:content");
        root.set("url", url)
            .set("type", r#type.unwrap_or_default())
            .set("fileSize", ox_attribute(size));
        Self { root }
    }

    pub fn medium(&mut self, str: &str) -> &mut Self {
        self.root.set("medium", str);
        self
    }

    pub fn rating(&mut self, str: &str) -> &mut Self {
        append_element(&mut self.root, "media:rating", Some(str), |rating| {
            rating.set("scheme", "urn:simple");
        });
        self
    }

    pub fn description(&mut self, str: &str) -> &mut Self {
        append_element(
            &mut self.root,
            "media:description",
            Some(str),
            |description| {
                description.set("type", "plain");
            },
        );
        self
    }

    pub fn thumbnail(&mut self, str: &str) -> &mut Self {
        append_element(&mut self.root, "media:thumbnail", None, |thumbnail| {
            thumbnail.set("url", str);
        });
        self
    }
}

/// `RSS::Builder.build`; fails where `Ox.dump` raises on a character XML cannot carry.
pub fn build(
    build_channel: impl FnOnce(&mut Channel),
) -> Result<String, crate::vendor::ox_dump::SyntaxError> {
    let mut channel = Channel::new();
    build_channel(&mut channel);

    let mut document = Document::new();
    let mut instruct = Instruct::new("xml");
    instruct.set("version", "1.0").set("encoding", "UTF-8");
    document.push_instruct(instruct);

    let mut rss = Element::new("rss");
    rss.set("version", "2.0")
        .set("xmlns:webfeeds", "http://webfeeds.org/rss/1.0")
        .set("xmlns:media", "http://search.yahoo.com/mrss/");
    rss.push_element(channel.root);
    document.push_element(rss);

    dump(&document)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_feed_has_the_expected_frame() {
        assert_eq!(
            build(|_| {})
        .unwrap(),
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
             <rss version=\"2.0\" xmlns:webfeeds=\"http://webfeeds.org/rss/1.0\" xmlns:media=\"http://search.yahoo.com/mrss/\">\n\
             \x20 <channel/>\n\
             </rss>\n"
        );
    }

    #[test]
    fn blank_content_yields_a_self_closing_tag() {
        let feed = build(|doc| {
            doc.title("   ").description("").generator("x");
        })
        .unwrap();
        assert!(feed.contains("<title/>"), "{feed}");
        assert!(feed.contains("<description/>"), "{feed}");
        assert!(feed.contains("<generator>x</generator>"), "{feed}");
    }

    #[test]
    fn blankness_follows_unicode_whitespace() {
        let feed = build(|doc| {
            doc.title("\u{a0}\u{2003}").description("\u{200b}");
        })
        .unwrap();
        assert!(
            feed.contains("<title/>"),
            "nbsp and em space are blank: {feed}"
        );
        assert!(
            feed.contains("<description>\u{200b}</description>"),
            "zero-width space is NOT blank: {feed}"
        );
    }

    #[test]
    fn an_item_link_emits_a_guid_and_a_link() {
        let feed = build(|doc| {
            doc.item(|item| {
                item.link("https://example.com/1");
            });
        })
        .unwrap();
        assert!(
            feed.contains(
                "<guid isPermaLink=\"true\">https://example.com/1</guid>\n\
                 \x20     <link>https://example.com/1</link>"
            ),
            "{feed}"
        );
    }

    #[test]
    fn enclosure_attribute_order_is_url_length_type() {
        let feed = build(|doc| {
            doc.item(|item| {
                item.enclosure("https://example.com/a.mp3", Some("audio/mpeg"), Some(1234));
            });
        })
        .unwrap();
        assert!(
            feed.contains(
                "<enclosure url=\"https://example.com/a.mp3\" length=\"1234\" type=\"audio/mpeg\"/>"
            ),
            "{feed}"
        );
    }

    #[test]
    fn medium_lands_after_filesize_in_attribute_order() {
        let feed = build(|doc| {
            doc.item(|item| {
                item.media_content(
                    "https://example.com/a.jpg",
                    Some("image/jpeg"),
                    Some(99),
                    |media| {
                        media.medium("image");
                    },
                );
            });
        })
        .unwrap();
        assert!(
            feed.contains(
                "<media:content url=\"https://example.com/a.jpg\" type=\"image/jpeg\" \
                 fileSize=\"99\" medium=\"image\"/>"
            ),
            "{feed}"
        );
    }

    #[test]
    fn text_is_escaped_in_titles_and_descriptions() {
        let feed = build(|doc| {
            doc.title("Alice & Bob").description("<p>hi</p>");
        })
        .unwrap();
        assert!(feed.contains("<title>Alice &amp; Bob</title>"), "{feed}");
        assert!(
            feed.contains("<description>&lt;p&gt;hi&lt;/p&gt;</description>"),
            "{feed}"
        );
    }

    #[test]
    fn dates_render_as_rfc822() {
        let feed = build(|doc| {
            doc.last_build_date(Timestamp::utc(1_730_418_440));
        })
        .unwrap();
        assert!(
            feed.contains("<lastBuildDate>Thu, 31 Oct 2024 23:47:20 +0000</lastBuildDate>"),
            "{feed}"
        );
    }

    #[test]
    fn the_image_element_nests_three_children() {
        let feed = build(|doc| {
            doc.image(
                "https://example.com/a.png",
                "Alice",
                "https://example.com/@alice",
            );
        })
        .unwrap();
        assert!(
            feed.contains(
                "<image>\n\
                 \x20     <url>https://example.com/a.png</url>\n\
                 \x20     <title>Alice</title>\n\
                 \x20     <link>https://example.com/@alice</link>\n\
                 \x20   </image>"
            ),
            "{feed}"
        );
    }
}
