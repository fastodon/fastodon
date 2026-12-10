use chrono::NaiveDate;

use crate::app::helpers::application_helper::material_symbol;
use crate::app::views::views_i18n::{t, t_with};
use crate::config::propshaft::Assets;
use crate::vendor::action_view::{self, AttrValue, Content};

pub struct Scope<'a> {
    pub title: &'a str,
    pub access: &'a str,
}

pub struct Application<'a> {
    pub id: i64,
    pub name: &'a str,
    pub website: Option<&'a str>,
    pub superapp: bool,
    pub last_used_at: Option<NaiveDate>,
    pub authorized_at: Option<NaiveDate>,
    pub revoke_link: Option<&'a str>,
    pub scopes: &'a [Scope<'a>],
}

pub struct Index<'a> {
    pub locale: &'a str,
    pub applications: &'a [Application<'a>],
    pub assets: &'a Assets,
}

pub fn page_title(locale: &str) -> String {
    format!(
        "{}\n",
        t(locale, "doorkeeper.authorized_applications.index.title")
    )
}

pub fn render(view: &Index<'_>) -> String {
    let description = t(
        view.locale,
        "doorkeeper.authorized_applications.index.description_html",
    );
    let mut output =
        format!("<p>{description}</p>\n<hr class=\"spacer\">\n<div class=\"applications-list\">");
    for application in view.applications {
        if !output.ends_with('\n') {
            output.push('\n');
        }
        output.push_str(&format!(
            "<div class=\"applications-list__item\" id=\"application_{}\">\n",
            application.id
        ));
        if let Some(website) = application.website.filter(|v| !v.trim().is_empty()) {
            output.push_str(&action_view::link_to(
                Some(&Content::text(application.name)),
                website,
                &[
                    ("target".to_owned(), AttrValue::str("_blank")),
                    ("rel".to_owned(), AttrValue::str("noopener")),
                    (
                        "class".to_owned(),
                        AttrValue::str("announcements-list__item__title"),
                    ),
                ],
            ));
            output.push('\n');
        } else {
            output.push_str("<strong class=\"announcements-list__item__title\">\n");
            output.push_str(&action_view::escape_once_html(application.name));
            if application.superapp {
                output.push_str(&format!(
                    "\n<span class=\"information-badge superapp\">{}</span>",
                    action_view::escape_once_html(t(
                        view.locale,
                        "doorkeeper.authorized_applications.index.superapp"
                    ))
                ));
            }
            output.push_str("\n</strong>\n");
        }
        output.push_str("<div class=\"announcements-list__item__action-bar\">\n<div class=\"announcements-list__item__meta\">\n");
        let last_used = application
            .last_used_at
            .map(|date| crate::vendor::ruby_datetime::localized_date(date, view.locale))
            .unwrap_or_else(|| {
                t(
                    view.locale,
                    "doorkeeper.authorized_applications.index.never_used",
                )
                .to_owned()
            });
        let last_used = if application.last_used_at.is_some() {
            t_with(
                view.locale,
                "doorkeeper.authorized_applications.index.last_used_at",
                &[("date", &last_used)],
            )
        } else {
            last_used
        };
        let authorized = application
            .authorized_at
            .map(|date| crate::vendor::ruby_datetime::localized_date(date, view.locale))
            .unwrap_or_default();
        output.push_str(&last_used);
        output.push_str("\n·\n");
        output.push_str(&t_with(
            view.locale,
            "doorkeeper.authorized_applications.index.authorized_at",
            &[("date", &authorized)],
        ));
        output.push_str("\n</div>\n");
        if let Some(link) = application.revoke_link {
            output.push_str(&format!(
                "<div class=\"announcements-list__item__actions\">\n{link}\n</div>\n"
            ));
        }
        output.push_str("</div>\n<div class=\"announcements-list__item__permissions\">\n<ul class=\"permissions-list\">\n");
        for scope in application.scopes {
            output.push_str(&format!("<li class=\"permissions-list__item\">\n<div class=\"permissions-list__item__icon\">\n{}\n</div>\n<div class=\"permissions-list__item__text\">\n<div class=\"permissions-list__item__text__title\">\n{}\n</div>\n<div class=\"permissions-list__item__text__type\">\n{}\n</div>\n</div>\n</li>\n", material_symbol(view.assets, "check"), action_view::escape_once_html(scope.title), action_view::escape_once_html(scope.access)));
        }
        output.push_str("</ul>\n</div>\n</div>\n");
    }
    output.push_str("</div>\n");
    output
}
