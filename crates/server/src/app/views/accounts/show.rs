use crate::app::helpers::application_helper::opengraph;
use crate::vendor::action_view::{self, AttrValue};

pub struct Show<'a> {
    pub page_title: &'a str,
    pub noindex: bool,
    /// `render_seo_schema @account`, rendered unless the account prefers noindex.
    pub seo_schema: Option<&'a str>,
    pub rss_url: &'a str,
    pub actor_url: &'a str,
    pub verifiable_urls: &'a [String],
    pub description: &'a str,
    pub url: &'a str,
    pub site_title: &'a str,
    pub avatar_url: &'a str,
    pub acct_without_at: &'a str,
}

pub struct Collection<'a> {
    pub description: &'a str,
    pub url: &'a str,
    pub site_title: &'a str,
    pub avatar_url: &'a str,
    pub acct_without_at: &'a str,
}

pub fn collection_header_tags(view: &Collection<'_>) -> String {
    let tags = [
        action_view::void(
            "meta",
            &[
                ("content".to_owned(), AttrValue::str("noindex")),
                ("name".to_owned(), AttrValue::str("robots")),
            ],
        ),
        action_view::void(
            "meta",
            &[
                ("content".to_owned(), AttrValue::str(view.description)),
                ("name".to_owned(), AttrValue::str("description")),
            ],
        ),
        opengraph("og:url", view.url),
        opengraph("og:site_name", view.site_title),
        opengraph("og:title", ""),
        opengraph("og:description", view.description),
        opengraph("og:image", view.avatar_url),
        opengraph("og:image:width", "400"),
        opengraph("og:image:height", "400"),
        opengraph("twitter:card", "summary"),
        opengraph("profile:username", view.acct_without_at),
    ];
    format!("{}\n\n", tags.join("\n"))
}

pub fn header_tags(view: &Show<'_>) -> String {
    let mut tags = Vec::new();
    if view.noindex {
        tags.push(action_view::void(
            "meta",
            &[
                ("content".to_owned(), AttrValue::str("noindex, noarchive")),
                ("name".to_owned(), AttrValue::str("robots")),
            ],
        ));
    } else if let Some(schema) = view.seo_schema {
        tags.push(schema.to_owned());
    }
    for (href, content_type) in [
        (view.rss_url, "application/rss+xml"),
        (view.actor_url, "application/activity+json"),
        (
            view.actor_url,
            "application/ld+json; profile=\"https://www.w3.org/ns/activitystreams\"",
        ),
    ] {
        tags.push(action_view::void(
            "link",
            &[
                ("href".to_owned(), AttrValue::str(href)),
                ("rel".to_owned(), AttrValue::str("alternate")),
                ("type".to_owned(), AttrValue::str(content_type)),
            ],
        ));
    }
    for url in view.verifiable_urls {
        tags.push(action_view::void(
            "link",
            &[
                ("href".to_owned(), AttrValue::str(url)),
                ("rel".to_owned(), AttrValue::str("me")),
                ("type".to_owned(), AttrValue::str("text/html")),
            ],
        ));
    }
    tags.extend([
        opengraph("og:type", "profile"),
        action_view::void(
            "meta",
            &[
                ("content".to_owned(), AttrValue::str(view.description)),
                ("name".to_owned(), AttrValue::str("description")),
            ],
        ),
        opengraph("og:url", view.url),
        opengraph("og:site_name", view.site_title),
        opengraph("og:title", view.page_title),
        opengraph("og:description", view.description),
        opengraph("og:image", view.avatar_url),
        opengraph("og:image:width", "400"),
        opengraph("og:image:height", "400"),
        opengraph("twitter:card", "summary"),
        opengraph("profile:username", view.acct_without_at),
    ]);
    format!("{}\n\n", tags.join("\n"))
}
