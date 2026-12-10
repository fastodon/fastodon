use crate::app::helpers::application_helper::opengraph;
use crate::vendor::action_view::{self, AttrValue};

pub struct Show<'a> {
    pub id: i64,
    pub account_id: i64,
    pub name: &'a str,
    pub description: Option<&'a str>,
    pub language: Option<&'a str>,
    pub sensitive: bool,
    pub site_title: &'a str,
    pub collection_url: &'a str,
    pub ap_url: &'a str,
}

pub fn page_title(view: &Show<'_>) -> String {
    crate::vendor::action_view::escape_once_html(view.name)
}

fn property(property: &str, content: Option<&str>) -> String {
    action_view::void(
        "meta",
        &[
            (
                "content".to_owned(),
                content.map_or(AttrValue::Nil, AttrValue::str),
            ),
            ("property".to_owned(), AttrValue::str(property)),
        ],
    )
}

pub fn header_tags(view: &Show<'_>) -> String {
    let mut tags = vec![
        action_view::void(
            "meta",
            &[
                ("content".to_owned(), AttrValue::str("noindex, noarchive")),
                ("name".to_owned(), AttrValue::str("robots")),
            ],
        ),
        action_view::void(
            "link",
            &[
                ("href".to_owned(), AttrValue::str(view.ap_url)),
                ("rel".to_owned(), AttrValue::str("alternate")),
                (
                    "type".to_owned(),
                    AttrValue::str("application/activity+json"),
                ),
            ],
        ),
        action_view::void(
            "link",
            &[
                ("href".to_owned(), AttrValue::str(view.ap_url)),
                ("rel".to_owned(), AttrValue::str("alternate")),
                (
                    "type".to_owned(),
                    AttrValue::str(
                        "application/ld+json; profile=\"https://www.w3.org/ns/activitystreams\"",
                    ),
                ),
            ],
        ),
    ];
    if !view.sensitive {
        tags.push(action_view::void(
            "meta",
            &[
                (
                    "content".to_owned(),
                    AttrValue::str(view.description.unwrap_or_default()),
                ),
                ("name".to_owned(), AttrValue::str("description")),
            ],
        ));
        tags.push(property("og:description", view.description));
    }
    tags.extend([
        opengraph("og:site_name", view.site_title),
        opengraph("og:type", "website"),
        opengraph("og:title", view.name),
        opengraph("og:url", view.collection_url),
    ]);
    if let Some(language) = view.language.filter(|value| !value.is_empty()) {
        tags.push(opengraph("og:locale", language));
    }
    tags.push(opengraph("twitter:card", "summary"));
    format!("{}\n", tags.join("\n"))
}
