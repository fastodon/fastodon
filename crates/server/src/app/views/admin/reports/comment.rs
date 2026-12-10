use crate::app::views::views_i18n::{t, t_with};
use crate::vendor::action_view::escape_once_html;

pub enum Author<'a> {
    InstanceActor { hostname: &'a str },
    Local { username: &'a str, path: &'a str },
    Remote { domain: &'a str, path: &'a str },
}

pub struct Comment<'a> {
    pub locale: &'a str,
    pub author: Author<'a>,
    pub avatar_url: &'a str,
    pub created_at_iso8601: &'a str,
    pub created_at_title: &'a str,
    pub created_at_label: &'a str,
    pub content_html: &'a str,
}

pub fn render(view: &Comment<'_>) -> String {
    let name = match &view.author {
        Author::InstanceActor { hostname } => format!(
            "<strong class=\"username\">{}</strong>",
            escape_once_html(hostname)
        ),
        Author::Local { username, .. } => format!(
            "<strong class=\"username\">{}</strong>",
            escape_once_html(username)
        ),
        Author::Remote { domain, .. } => escape_once_html(&t_with(
            view.locale,
            "admin.reports.remote_user_placeholder",
            &[("instance", domain)],
        )),
    };

    let username = match &view.author {
        Author::InstanceActor { hostname } => format!("{}\n", escape_once_html(hostname)),
        Author::Local { username, path } => format!(
            "<a href=\"{}\">{}</a>\n",
            escape_once_html(path),
            escape_once_html(username)
        ),
        Author::Remote { domain, path } => format!(
            "<a href=\"{}\">{}</a>\n",
            escape_once_html(path),
            escape_once_html(domain)
        ),
    };

    format!(
        "<p>{}</p>\n<div class=\"report-notes\">\n<div class=\"report-notes__item\">\n\
         <img class=\"report-notes__item__avatar\" src=\"{}\" />\n\
         <div class=\"report-notes__item__header\">\n<span class=\"username\">\n{username}</span>\n\
         <time class=\"relative-formatted\" datetime=\"{}\" title=\"{}\">\n{}\n</time>\n</div>\n\
         <div class=\"report-notes__item__content\">\n{}\n</div>\n</div>\n</div>\n",
        t_with(
            view.locale,
            "admin.reports.comment_description_html",
            &[("name", &name)],
        ),
        escape_once_html(view.avatar_url),
        escape_once_html(view.created_at_iso8601),
        escape_once_html(view.created_at_title),
        escape_once_html(view.created_at_label),
        view.content_html,
    )
}

pub fn description(locale: &str) -> &'static str {
    t(locale, "admin.reports.comment_description_html")
}
