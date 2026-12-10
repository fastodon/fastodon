use crate::app::helpers::application_helper;
use crate::app::helpers::application_helper::material_symbol_with;
use crate::app::views::views_i18n::{t, t_with, title};
use crate::config::propshaft::Assets;
use crate::vendor::action_view::{self, escape_once_html, AttrValue, Content};
use crate::vendor::simple_form::{self, Form, Input, Kind, Record};

pub const OBJECT_NAME: &str = "account";

pub const DOM_CLASS: &str = "account";

pub const PREVIEW_ASSET: &str = "images/preview.png";

pub struct Show<'a> {
    pub locale: &'a str,
    pub url: &'a str,
    pub account_id: i64,
    pub authenticity_token: Option<&'a str>,
    pub error_messages: &'a str,
    pub profile_new_notice: &'a str,
    pub account_url: &'a str,
    pub local_username_and_domain: &'a str,
    pub display_name: &'a str,
    pub attribution_name: &'a str,
    pub attribution_domains: &'a [String],
    pub verified_links: &'a [String],
    pub assets: &'a Assets,
    pub preview_url: &'a str,
    pub logo: &'a str,
    pub one_year_ago: &'a str,
}

pub fn page_title(locale: &str) -> String {
    title(locale, "verification.verification")
}

pub fn heading(locale: &str, navigation: &str) -> String {
    format!(
        "<h1>{}</h1>\n{navigation}\n",
        escape_once_html(t(locale, "settings.profile"))
    )
}

fn copy_block(value: &str, locale: &str) -> String {
    format!(
        "<div class=\"input-copy lead\">\n<div class=\"input-copy__wrapper\">\n{}\n</div>\n\
         <button class=\"button\" type=\"button\">{}</button>\n</div>\n",
        application_helper::copyable_input_with(&[("value", AttrValue::safe(value))]),
        escape_once_html(t(locale, "generic.copy"))
    )
}

pub fn render(view: &Show<'_>) -> String {
    let me_link = action_view::link_to(
        Some(&Content::text("Mastodon")),
        view.account_url,
        &[("rel".to_owned(), AttrValue::str("me"))],
    );

    let verified = if view.verified_links.is_empty() {
        String::new()
    } else {
        let items: String = view
            .verified_links
            .iter()
            .map(|value| {
                format!(
                    "<li>\n<span class=\"verified-badge\">\n{}\n<span>{}</span>\n</span>\n</li>\n",
                    material_symbol_with(
                        view.assets,
                        "check",
                        Some("verified-badge__mark"),
                        &[],
                        true
                    ),
                    escape_once_html(value)
                )
            })
            .collect();
        format!(
            "<h3 class=\"heading-small\">{}</h3>\n<ul class=\"lead\">\n{items}</ul>\n",
            escape_once_html(t(view.locale, "verification.verified_links"))
        )
    };

    let section = format!(
        "<div class=\"simple_form form-section\">\n<h2 class=\"heading-medium\">{}</h2>\n\
         <p class=\"lead\">{}</p>\n<h3 class=\"heading-small\">{}</h3>\n<p class=\"lead\">{}</p>\n\
         {}<p class=\"lead\">{}</p>\n{verified}</div>\n",
        escape_once_html(t(view.locale, "verification.website_verification")),
        t(view.locale, "verification.hint_html"),
        escape_once_html(t(view.locale, "verification.here_is_how")),
        t(view.locale, "verification.instructions_html"),
        copy_block(&me_link, view.locale),
        t(view.locale, "verification.extra_instructions_html"),
    );

    let meta = action_view::void(
        "meta",
        &[
            ("name".to_owned(), AttrValue::str("fediverse:creator")),
            (
                "content".to_owned(),
                AttrValue::str(format!("@{}", view.local_username_and_domain)),
            ),
        ],
    );

    let mut domains = Input::new(
        OBJECT_NAME,
        "attribution_domains",
        Kind::Text,
        "with_block_label",
    );
    domains.label = simple_form::translate_from_namespace(
        view.locale,
        "labels",
        &["account"],
        None,
        "attribution_domains",
    )
    .map(str::to_owned);
    domains.hint = simple_form::translate_from_namespace(
        view.locale,
        "hints",
        &["account"],
        None,
        "attribution_domains",
    )
    .map(escape_once_html);
    domains.value = Some(view.attribution_domains.join("\n"));
    domains.input_html = vec![
        (
            "placeholder".to_owned(),
            AttrValue::str("example1.com\nexample2.com\nexample3.com"),
        ),
        ("rows".to_owned(), AttrValue::str("4")),
        ("autocapitalize".to_owned(), AttrValue::str("none")),
        ("autocorrect".to_owned(), AttrValue::str("off")),
    ];

    let preview = format!(
        "<div class=\"fields-group fade-out-top\">\n<div>\n\
         <div class=\"status-card expanded bottomless\">\n<div class=\"status-card__image\">\n\
         <img alt=\"\" class=\"status-card__image-image\" src=\"{}\" />\n</div>\n\
         <div class=\"status-card__content\">\n<span class=\"status-card__host\">\n<span>{}</span>\n\
         ·\n<time class=\"time-ago\" datetime=\"{}\"></time>\n</span>\n\
         <strong class=\"status-card__title\">{}</strong>\n</div>\n</div>\n\
         <div class=\"more-from-author\">\n{}\n{}\n</div>\n</div>\n</div>\n",
        escape_once_html(view.preview_url),
        escape_once_html(&t_with(
            view.locale,
            "author_attribution.s_blog",
            &[("name", view.display_name)],
        )),
        escape_once_html(view.one_year_ago),
        escape_once_html(t(view.locale, "author_attribution.example_title")),
        view.logo,
        t_with(
            view.locale,
            "author_attribution.more_from_html",
            &[("name", view.attribution_name)],
        ),
    );

    let body = format!(
        "{}\n<h2 class=\"heading-medium\">{}</h2>\n<p class=\"lead\">{}</p>\n{preview}\
         <h3 class=\"heading-small\">{}</h3>\n<p class=\"lead\">{}</p>\n{}\
         <p class=\"lead\">{}</p>\n<div class=\"fields-group\">\n{}\n</div>\n\
         <div class=\"actions\">\n{}\n</div>\n",
        view.error_messages,
        escape_once_html(t(view.locale, "author_attribution.title")),
        t(view.locale, "author_attribution.hint_html"),
        escape_once_html(t(view.locale, "verification.here_is_how")),
        escape_once_html(t(view.locale, "author_attribution.instructions")),
        copy_block(&meta, view.locale),
        escape_once_html(t(view.locale, "author_attribution.then_instructions")),
        simple_form::render(&domains),
        simple_form::button("button", t(view.locale, "generic.save_changes"), "submit"),
    );

    let form = simple_form::form_for(
        &Form {
            record: Record::Model {
                dom_class: DOM_CLASS,
                persisted_id: Some(view.account_id),
            },
            as_name: None,
            url: view.url,
            html: vec![("class".to_owned(), AttrValue::str("form-section"))],
            authenticity_token: view.authenticity_token,
        },
        &body,
    );

    format!("{}\n{section}{form}", view.profile_new_notice)
}
