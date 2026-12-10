use crate::app::views::views_i18n::{t, title};
use crate::vendor::action_view::{self, escape_once_html, AttrValue, Content};
use crate::vendor::simple_form;

pub const TITLE_KEY: &str = "admin.fasp.providers.registrations.title";

pub struct New<'a> {
    pub locale: &'a str,
    pub url: &'a str,
    pub reject_path: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub name: &'a str,
    pub fingerprint: &'a str,
}

pub fn page_title(locale: &str) -> String {
    title(locale, TITLE_KEY)
}

pub fn render(view: &New<'_>) -> String {
    let token = match view.authenticity_token {
        Some(token) => action_view::self_closing(
            "input",
            &[
                ("type".to_owned(), AttrValue::str("hidden")),
                ("name".to_owned(), AttrValue::str("authenticity_token")),
                ("value".to_owned(), AttrValue::str(token)),
            ],
        ),
        None => String::new(),
    };

    let reject = action_view::link_to(
        Some(&Content::text(t(
            view.locale,
            "admin.fasp.providers.registrations.reject",
        ))),
        view.reject_path,
        &[
            ("data-method".to_owned(), AttrValue::str("delete")),
            ("class".to_owned(), AttrValue::str("btn negative")),
        ],
    );

    format!(
        "<p>{}</p>\n<table class=\"table inline-table\">\n<tbody>\n\
         <tr>\n<th>{}</th>\n<td>{}</td>\n</tr>\n\
         <tr>\n<th>{}</th>\n<td>\n<code>{}</code>\n</td>\n</tr>\n</tbody>\n</table>\n\
         <form class=\"simple_form\" action=\"{}\" accept-charset=\"UTF-8\" \
         method=\"post\">{token}<div class=\"actions\">\n{reject}\n{}\n</div>\n</form>",
        escape_once_html(t(
            view.locale,
            "admin.fasp.providers.registrations.description"
        )),
        escape_once_html(t(view.locale, "admin.fasp.providers.name")),
        escape_once_html(view.name),
        escape_once_html(t(
            view.locale,
            "admin.fasp.providers.public_key_fingerprint"
        )),
        escape_once_html(view.fingerprint),
        escape_once_html(view.url),
        simple_form::button(
            "button",
            t(view.locale, "admin.fasp.providers.registrations.confirm"),
            "submit"
        ),
    )
}
