use crate::app::views::unsubscriptions::Scope;
use crate::app::views::views_i18n::{t, t_with, title};
use crate::vendor::action_view::escape_once_html;

pub struct Create<'a> {
    pub locale: &'a str,
    pub scope: Scope,
    pub domain: &'a str,
    pub root_path: &'a str,
}

pub fn page_title(locale: &str) -> String {
    title(locale, "unsubscriptions.create.title")
}

pub fn render(view: &Create<'_>) -> String {
    let confirmation = match &view.scope {
        Scope::User { notification } => t_with(
            view.locale,
            "unsubscriptions.create.user.confirmation_html",
            &[
                ("type", &escape_once_html(notification)),
                ("domain", &escape_once_html(view.domain)),
            ],
        ),
        Scope::EmailSubscription { display_name } => t_with(
            view.locale,
            "unsubscriptions.create.email_subscription.confirmation_html",
            &[("name", &escape_once_html(display_name))],
        ),
    };
    format!(
        "<div class=\"simple_form\">\n<h1 class=\"title\">{}</h1>\n<p class=\"lead\">\n{}\n</p>\n<a class=\"btn\" href=\"{}\">{}</a>\n</div>\n",
        escape_once_html(t(view.locale, "unsubscriptions.create.title")),
        confirmation,
        escape_once_html(view.root_path),
        escape_once_html(t(view.locale, "unsubscriptions.create.action"))
    )
}
