use crate::app::views::auth::shared::progress;
use crate::app::views::views_i18n::{t, t_with, title};
use crate::config::propshaft::Assets;
use crate::vendor::action_view::{escape_once_html, AttrValue};

pub const STAGE: &str = "rules";

pub struct Rules<'a> {
    pub locale: &'a str,
    pub url: &'a str,
    pub domain: &'a str,
    pub invited_by_card: Option<&'a str>,
    pub invite_code: Option<&'a str>,
    pub accept_token: &'a str,
    pub root_path: &'a str,
    /// Within an OAuth authorization flow with a valid pre-authorization: its
    /// `access_denied` error redirect, offered as "Cancel" in place of "Back".
    pub cancel_url: Option<&'a str>,
    pub approved_registrations: bool,
    pub assets: &'a Assets,
    pub rules: &'a [String],
}

pub fn page_title(locale: &str) -> String {
    title(locale, "auth.register")
}

pub fn render(view: &Rules<'_>) -> String {
    let heading = match view.invited_by_card {
        Some(card) => format!(
            "<h1 class=\"title\">{}</h1>\n<p class=\"lead invited-by\">{}</p>\n{card}\n<p class=\"lead\">{}</p>\n",
            escape_once_html(t(view.locale, "auth.rules.title_invited")),
            escape_once_html(
                &t_with(view.locale, "auth.rules.invited_by", &[("domain", view.domain)])
            ),
            escape_once_html(
                &t_with(view.locale, "auth.rules.preamble_invited", &[("domain", view.domain)])
            )
        ),
        None => format!(
            "<h1 class=\"title\">{}</h1>\n<p class=\"lead\">{}</p>\n",
            escape_once_html(t(view.locale, "auth.rules.title")),
            escape_once_html(
                &t_with(view.locale, "auth.rules.preamble", &[("domain", view.domain)])
            )
        ),
    };

    let invite_code = view
        .invite_code
        .filter(|code| !code.is_empty())
        .map(|code| {
            format!(
                "{}\n",
                crate::vendor::action_view::self_closing(
                    "input",
                    &[
                        ("value".to_owned(), AttrValue::str(code)),
                        ("type".to_owned(), AttrValue::str("hidden")),
                        ("name".to_owned(), AttrValue::str("invite_code")),
                        ("id".to_owned(), AttrValue::str("invite_code")),
                    ],
                )
            )
        })
        .unwrap_or_else(|| "\n".to_owned());

    let accept = crate::vendor::action_view::tag(
        "button",
        Some(&crate::vendor::action_view::Content::text(t(
            view.locale,
            "auth.rules.accept",
        ))),
        &[
            ("name".to_owned(), AttrValue::str("accept")),
            ("type".to_owned(), AttrValue::str("submit")),
            ("class".to_owned(), AttrValue::str("button")),
            ("value".to_owned(), AttrValue::str(view.accept_token)),
        ],
    );

    let form = crate::vendor::action_view::tag(
        "form",
        Some(&crate::vendor::action_view::Content::safe(format!(
            "{invite_code}{accept}\n"
        ))),
        &[
            ("class".to_owned(), AttrValue::str("full_width_form")),
            ("action".to_owned(), AttrValue::str(view.url)),
            ("accept-charset".to_owned(), AttrValue::str("UTF-8")),
            ("method".to_owned(), AttrValue::str("post")),
        ],
    );

    let (label, href) = match view.cancel_url {
        Some(url) => ("generic.cancel", url),
        None => ("auth.rules.back", view.root_path),
    };
    let leave = crate::vendor::action_view::link_to(
        Some(&crate::vendor::action_view::Content::text(t(
            view.locale,
            label,
        ))),
        href,
        &[(
            "class".to_owned(),
            AttrValue::str("button button-secondary"),
        )],
    );

    let body = format!(
        "\n{}\n{heading}<ol class=\"rules-list\" role=\"list\">\n{}\n</ol>\n\
         <div class=\"stacked-actions\">\n{form}{leave}\n</div>\n",
        progress::render(view.locale, STAGE, view.approved_registrations, view.assets),
        view.rules.concat()
    );

    format!(
        "{}\n",
        crate::vendor::action_view::tag(
            "div",
            Some(&crate::vendor::action_view::Content::safe(body)),
            &[("class".to_owned(), AttrValue::str("simple_form"))],
        )
    )
}
