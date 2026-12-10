use crate::app::views::unsubscriptions::Scope;
use crate::app::views::views_i18n::{t, t_with};
use crate::vendor::action_view::{content_tag, escape_once_html, Content};

pub struct Show<'a> {
    pub locale: &'a str,
    pub scope: Scope,
    pub domain: &'a str,
    pub unsubscribe_path: &'a str,
    pub signed_token: Option<&'a str>,
    pub notification_type: Option<&'a str>,
    pub authenticity_token: Option<&'a str>,
}

pub fn page_title(locale: &str, scope: &Scope) -> String {
    let title = match scope {
        Scope::User { notification } => t_with(
            locale,
            "unsubscriptions.show.user.title",
            &[("type", notification)],
        ),
        Scope::EmailSubscription { display_name } => t_with(
            locale,
            "unsubscriptions.show.email_subscription.title",
            &[("name", display_name)],
        ),
    };
    format!("{}\n", escape_once_html(&title))
}

/// `content_tag(:strong, ...)` around the interpolated type and domain.
fn strong(text: &str) -> String {
    content_tag("strong", Some(&Content::text(text)), &[])
}

pub fn render(view: &Show<'_>) -> String {
    let title = page_title(view.locale, &view.scope);
    let confirmation = match &view.scope {
        Scope::User { notification } => t_with(
            view.locale,
            "unsubscriptions.show.user.confirmation_html",
            &[
                ("type", &strong(notification)),
                ("domain", &strong(view.domain)),
            ],
        ),
        Scope::EmailSubscription { .. } => t(
            view.locale,
            "unsubscriptions.show.email_subscription.confirmation_html",
        )
        .to_owned(),
    };
    let authenticity = view.authenticity_token.map_or_else(String::new, |token| {
        format!(
            "<input type=\"hidden\" name=\"authenticity_token\" value=\"{}\" />",
            escape_once_html(token)
        )
    });
    let hidden = |name: &str, value: Option<&str>| match value {
        Some(value) => format!(
            "<input value=\"{}\" type=\"hidden\" name=\"{name}\" id=\"{name}\" />\n",
            escape_once_html(value)
        ),
        None => format!("<input type=\"hidden\" name=\"{name}\" id=\"{name}\" />\n"),
    };
    format!(
        "<div class=\"simple_form\">\n<h1 class=\"title\">\n{}</h1>\n<p class=\"lead\">\n{}\n</p>\n<form action=\"{}\" accept-charset=\"UTF-8\" method=\"post\">{}{}{}<button name=\"button\" type=\"submit\" class=\"btn\">{}</button>\n</form></div>\n",
        title,
        confirmation,
        escape_once_html(view.unsubscribe_path),
        authenticity,
        hidden("token", view.signed_token),
        hidden("type", view.notification_type),
        escape_once_html(t(view.locale, "unsubscriptions.show.action"))
    )
}
