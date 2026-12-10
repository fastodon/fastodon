use crate::app::helpers::application_helper::material_symbol;
use crate::app::views::views_i18n::{t, t_count};
use crate::config::propshaft::Assets;
use crate::vendor::action_view::escape_once_html;

pub struct HeaderCard<'a> {
    pub locale: &'a str,
    pub suspended: bool,
    pub suspension_origin_local: bool,
    pub header_url: &'a str,
    pub avatar_url: &'a str,
    pub display_name_html: &'a str,
    pub acct: &'a str,
    pub locked: bool,
    pub bio_html: Option<&'a str>,
    pub statuses_count: i64,
    pub followers_count: i64,
    pub following_count: i64,
    pub friendly_statuses_count: &'a str,
    pub friendly_followers_count: &'a str,
    pub friendly_following_count: &'a str,
    pub account_path: &'a str,
    pub joined_iso8601: &'a str,
    pub joined_label: &'a str,
    pub last_active: Option<(&'a str, &'a str, &'a str)>,
    pub previous_strikes_count: i64,
    pub assets: &'a Assets,
}

fn counter(value: &str, label: &str) -> String {
    format!(
        "<div class=\"account-card__counters__item\">\n{}\n<small>{}</small>\n</div>\n",
        escape_once_html(value),
        escape_once_html(label)
    )
}

fn detail(label: &str, content: &str) -> String {
    format!(
        "<div class=\"report-header__details__item\">\n\
         <div class=\"report-header__details__item__header\">\n<strong>{}</strong>\n</div>\n\
         <div class=\"report-header__details__item__content\">\n{content}</div>\n</div>\n",
        escape_once_html(label)
    )
}

pub fn render(view: &HeaderCard<'_>) -> String {
    let badge = if view.suspended {
        let key = if view.suspension_origin_local {
            "admin.reports.already_suspended_badges.local"
        } else {
            "admin.reports.already_suspended_badges.remote"
        };
        format!(
            "<div class=\"account-card__warning-badge\">\n{}\n</div>\n",
            escape_once_html(t(view.locale, key))
        )
    } else {
        String::new()
    };

    let lock = if view.locked {
        format!("{}\n", material_symbol(view.assets, "lock"))
    } else {
        "\n".to_owned()
    };
    let bio = view
        .bio_html
        .map(|html| format!("<div class=\"account-card__bio emojify\">\n{html}\n</div>\n"))
        .unwrap_or_default();

    let last_active = match view.last_active {
        Some((iso8601, title, label)) => format!(
            "<time class=\"time-ago\" datetime=\"{}\" title=\"{}\">{}</time>\n",
            escape_once_html(iso8601),
            escape_once_html(title),
            escape_once_html(label)
        ),
        None => String::new(),
    };

    format!(
        "<div class=\"report-header__card\">\n<div class=\"account-card\">\n{badge}\
         <div class=\"account-card__header\">\n<img alt=\"\" src=\"{}\" />\n</div>\n\
         <div class=\"account-card__title\">\n<div class=\"account-card__title__avatar\">\n\
         <img alt=\"\" src=\"{}\" />\n</div>\n<div class=\"display-name\">\n<bdi>\n\
         <strong class=\"emojify p-name\">{}</strong>\n</bdi>\n<span>\n{}\n{lock}</span>\n</div>\n</div>\n\
         {bio}<div class=\"account-card__actions\">\n<div class=\"account-card__counters\">\n{}{}{}</div>\n\
         <div class=\"account-card__actions__button\">\n<a class=\"button\" href=\"{}\">{}</a>\n</div>\n\
         </div>\n</div>\n<div class=\"report-header__details report-header__details--horizontal\">\n{}{}{}</div>\n</div>\n",
        escape_once_html(view.header_url),
        escape_once_html(view.avatar_url),
        view.display_name_html,
        escape_once_html(view.acct),
        counter(
            view.friendly_statuses_count,
            &t_count(view.locale, "accounts.posts", view.statuses_count)
        ),
        counter(
            view.friendly_followers_count,
            &t_count(view.locale, "accounts.followers", view.followers_count)
        ),
        counter(
            view.friendly_following_count,
            &t_count(view.locale, "accounts.following", view.following_count)
        ),
        escape_once_html(view.account_path),
        escape_once_html(t(view.locale, "admin.reports.view_profile")),
        detail(
            t(view.locale, "admin.accounts.joined"),
            &format!(
                "<time class=\"time-ago\" datetime=\"{}\" title=\"{}\">{}</time>\n",
                escape_once_html(view.joined_iso8601),
                escape_once_html(view.joined_label),
                escape_once_html(view.joined_label)
            )
        ),
        detail(t(view.locale, "accounts.last_active"), &last_active),
        detail(
            t(view.locale, "admin.accounts.strikes"),
            &format!("{}\n", view.previous_strikes_count)
        ),
    )
}
