use crate::app::views::auth::shared::progress;
use crate::app::views::views_i18n::{t, t_with, title};
use crate::config::propshaft::Assets;
use crate::vendor::action_view::{escape_once_html, AttrValue};

pub const STAGE: &str = "confirm";

pub struct Captcha<'a> {
    pub locale: &'a str,
    pub url: &'a str,
    pub confirmation_token: Option<&'a str>,
    pub redirect_to_app: Option<&'a str>,
    pub captcha: &'a str,
    pub contact_email_link: &'a str,
    pub approved_registrations: bool,
    pub assets: &'a Assets,
}

pub fn page_title(locale: &str) -> String {
    title(locale, "auth.captcha_confirmation.title")
}

fn hidden(name: &str, value: Option<&str>) -> String {
    format!(
        "{}\n",
        crate::vendor::action_view::builder_hidden_field(name, value)
    )
}

pub fn render(view: &Captcha<'_>) -> String {
    let body = format!(
        "{}\n{}{}<h1 class=\"title\">{}</h1>\n<p class=\"lead\">{}</p>\n{}\n<p class=\"lead\">{}</p>\n\
         <div class=\"actions\">\n{}\n</div>\n",
        progress::render(
            view.locale,
            STAGE,
            view.approved_registrations,
            view.assets
        ),
        hidden("confirmation_token", view.confirmation_token),
        hidden("redirect_to_app", view.redirect_to_app),
        escape_once_html(t(view.locale, "auth.captcha_confirmation.title")),
        t(view.locale, "auth.captcha_confirmation.hint_html"),
        view.captcha,
        t_with(view.locale, "auth.captcha_confirmation.help_html", &[("email", view.contact_email_link)]),
        crate::vendor::action_view::tag(
            "button",
            Some(&crate::vendor::action_view::Content::text(t(
                view.locale,
                "challenge.confirm"
            ))),
            &[
                ("name".to_owned(), AttrValue::str("button")),
                ("type".to_owned(), AttrValue::str("submit")),
                ("class".to_owned(), AttrValue::str("button")),
            ],
        )
    );

    crate::vendor::action_view::tag(
        "form",
        Some(&crate::vendor::action_view::Content::safe(body)),
        &[
            ("class".to_owned(), AttrValue::str("simple_form")),
            ("action".to_owned(), AttrValue::str(view.url)),
            ("accept-charset".to_owned(), AttrValue::str("UTF-8")),
            ("method".to_owned(), AttrValue::str("post")),
        ],
    )
}
