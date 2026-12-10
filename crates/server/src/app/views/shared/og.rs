use crate::app::helpers::application_helper::opengraph;
use crate::app::views::views_i18n::{t, t_with};
use crate::vendor::action_view::{self, AttrValue};

pub const DEFAULT_IMAGE: &str = "images/preview.png";

pub const DEFAULT_WIDTH: &str = "1200";

pub const DEFAULT_HEIGHT: &str = "630";

pub struct Og<'a> {
    pub locale: &'a str,
    pub description: &'a str,
    pub site_hostname: &'a str,
    pub url: &'a str,
    pub title: &'a str,
    pub image_url: &'a str,
    pub image_width: &'a str,
    pub image_height: &'a str,
}

pub fn default_description(locale: &str) -> String {
    let document =
        crate::vendor::html_parse::parse_fragment(t(locale, "about.about_mastodon_html"));
    document
        .tree
        .nodes()
        .filter_map(|node| node.value().as_text().map(|text| text.to_string()))
        .collect()
}

pub fn render(view: &Og<'_>) -> String {
    format!(
        "{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}\n",
        action_view::void(
            "meta",
            &[
                ("content".to_owned(), AttrValue::str(view.description)),
                ("name".to_owned(), AttrValue::str("description")),
            ],
        ),
        opengraph(
            "og:site_name",
            &t_with(
                view.locale,
                "about.hosted_on",
                &[("domain", view.site_hostname)],
            ),
        ),
        opengraph("og:url", view.url),
        opengraph("og:type", "website"),
        opengraph("og:title", view.title),
        opengraph("og:description", view.description),
        opengraph("og:image", view.image_url),
        opengraph("og:image:width", view.image_width),
        opengraph("og:image:height", view.image_height),
        opengraph("twitter:card", "summary_large_image"),
    )
}
