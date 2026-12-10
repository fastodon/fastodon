use crate::app::views::views_i18n::{t, t_with, title};
use crate::vendor::action_view::escape_once_html;

pub struct Show<'a> {
    pub locale: &'a str,
    pub display_name: &'a str,
    pub sender: &'a str,
    pub unsubscribe_url: &'a str,
}

pub fn page_title(locale: &str) -> String {
    title(locale, "email_subscriptions.confirmations.show.title")
}

pub fn render(view: &Show<'_>) -> String {
    let name = format!("<strong>{}</strong>", escape_once_html(view.display_name));
    let sender = format!("<strong>{}</strong>", escape_once_html(view.sender));
    let success = t_with(
        view.locale,
        "email_subscriptions.confirmations.show.success_html",
        &[("name", &name), ("sender", &sender)],
    );
    format!(
        "<div class=\"simple_form\">\n<h1 class=\"title\">\n{}\n</h1>\n<p class=\"lead\">\n{}\n</p>\n<p class=\"lead\">\n{}\n<a href=\"{}\">{}</a>\n</p>\n</div>\n",
        escape_once_html(t(
            view.locale,
            "email_subscriptions.confirmations.show.title"
        )),
        success,
        escape_once_html(t(
            view.locale,
            "email_subscriptions.confirmations.show.changed_your_mind"
        )),
        escape_once_html(view.unsubscribe_url),
        escape_once_html(t(
            view.locale,
            "email_subscriptions.confirmations.show.unsubscribe"
        ))
    )
}
