use crate::app::helpers::application_helper::{
    conditional_link_to_branch, material_symbol, material_symbol_with, ConditionalLink,
};
use crate::app::helpers::statuses_helper::visibility_icon;
use crate::app::views::views_i18n::{t, t_with};
use crate::config::propshaft::Assets;
use crate::models::status::Visibility;
use crate::vendor::action_view::escape_once_html;

pub enum Prepend<'a> {
    Boost { acct_link: &'a str },
    Reply { acct_link: &'a str },
}

pub struct Info<'a> {
    pub can_show: bool,
    pub current_page: bool,
    pub status_path: &'a str,
    pub visibility: Visibility,
    pub created_at_iso8601: &'a str,
    pub created_at_label: &'a str,
    pub account_path: &'a str,
    pub avatar_url: &'a str,
    pub display_name_html: &'a str,
    pub acct: &'a str,
}

pub struct Edited<'a> {
    pub iso8601: &'a str,
    pub label: &'a str,
    pub history_path: &'a str,
    pub current_page: bool,
}

pub struct Meta<'a> {
    pub can_show: bool,
    pub current_page: bool,
    pub status_path: &'a str,
    pub created_at_iso8601: &'a str,
    pub created_at_label: &'a str,
    pub edited: Option<Edited<'a>>,
    pub discarded: bool,
    pub application_name: Option<&'a str>,
    pub visibility: Option<Visibility>,
    pub sensitive: bool,
    pub public_url: Option<&'a str>,
}

pub struct Status<'a> {
    pub locale: &'a str,
    pub classnames: Option<&'a str>,
    pub prepend: Option<Prepend<'a>>,
    pub info: Option<Info<'a>>,
    pub content: &'a str,
    pub meta: Option<Meta<'a>>,
    pub assets: &'a Assets,
}

fn timestamp(class: &str, iso8601: &str, label: &str) -> String {
    format!(
        "<time class=\"{class}\" datetime=\"{}\" title=\"{}\">{}</time>",
        escape_once_html(iso8601),
        escape_once_html(label),
        escape_once_html(label)
    )
}

fn wrapped(can_show: bool, current_page: bool, path: &str, class: &str, body: &str) -> String {
    match conditional_link_to_branch(can_show, current_page, true) {
        ConditionalLink::Link => format!(
            "<a class=\"{class}\" href=\"{}\">{body}</a>",
            escape_once_html(path)
        ),
        _ => format!("<span class=\"{class}\">{body}</span>"),
    }
}

fn visibility_name(locale: &str, visibility: Visibility) -> &str {
    t(
        locale,
        &format!("statuses.visibilities.{}", visibility.name()),
    )
}

fn prepend_html(locale: &str, assets: &Assets, prepend: &Prepend<'_>) -> String {
    let (icon, key, acct_link) = match prepend {
        Prepend::Boost { acct_link } => ("repeat", "statuses.boosted_from_html", *acct_link),
        Prepend::Reply { acct_link } => ("reply", "admin.statuses.replied_to_html", *acct_link),
    };

    format!(
        "<div class=\"status__prepend\">\n{}\n{}\n</div>\n",
        material_symbol(assets, icon),
        t_with(locale, key, &[("acct_link", acct_link)])
    )
}

fn info_html(locale: &str, assets: &Assets, info: &Info<'_>) -> String {
    let time = wrapped(
        info.can_show,
        info.current_page,
        info.status_path,
        "status__relative-time",
        &format!(
            "<span class=\"status__visibility-icon\" title=\"{}\">{}</span>{}",
            escape_once_html(visibility_name(locale, info.visibility)),
            visibility_icon(info.visibility)
                .map(|icon| material_symbol_with(assets, icon, None, &[], false))
                .unwrap_or_default(),
            timestamp(
                "relative-formatted",
                info.created_at_iso8601,
                info.created_at_label
            )
        ),
    );

    format!(
        "<div class=\"status__info\">\n{time}\
         <a class=\"status__display-name\" href=\"{}\">\
         <div class=\"status__avatar\">\n<div class=\"account__avatar\">\n\
         <img alt=\"\" width=\"46\" height=\"46\" class=\"avatar\" src=\"{}\" />\n</div>\n</div>\n\
         <div class=\"display-name\">\n<bdi>\n\
         <strong class=\"display-name__html emojify p-name\">{}</strong>\n</bdi>\n\
         <span class=\"display-name__account\">\n{}\n</span>\n</div>\n</a></div>\n",
        escape_once_html(info.account_path),
        escape_once_html(info.avatar_url),
        info.display_name_html,
        escape_once_html(info.acct),
    )
}

fn meta_html(locale: &str, assets: &Assets, meta: &Meta<'_>) -> String {
    let mut body = wrapped(
        meta.can_show,
        meta.current_page,
        meta.status_path,
        "detailed-status__datetime",
        &timestamp("formatted", meta.created_at_iso8601, meta.created_at_label),
    );

    if let Some(edited) = &meta.edited {
        let stamp = format!(
            "<time datetime=\"{}\" title=\"{}\" class=\"relative-formatted\">{}</time>",
            escape_once_html(edited.iso8601),
            escape_once_html(edited.label),
            escape_once_html(edited.label)
        );
        body.push_str("&nbsp;\u{b7}\n");
        body.push_str(&wrapped(
            meta.can_show,
            edited.current_page,
            edited.history_path,
            "detailed-status__datetime",
            &format!(
                "<span>{}</span>",
                t_with(locale, "statuses.edited_at_html", &[("date", &stamp)])
            ),
        ));
    }

    if meta.discarded {
        body.push_str(&format!(
            "&nbsp;\u{b7}\n<span class=\"negative-hint\">{}</span>\n",
            escape_once_html(t(locale, "admin.statuses.deleted"))
        ));
    }

    if let Some(name) = meta.application_name {
        body.push_str(&format!("&nbsp;\u{b7}\n{}\n", escape_once_html(name)));
    }

    if let Some(visibility) = meta.visibility {
        body.push_str(&format!(
            "&nbsp;\u{b7}\n<span>{}{}</span>\n",
            visibility_icon(visibility)
                .map(|icon| material_symbol(assets, icon))
                .unwrap_or_default(),
            escape_once_html(visibility_name(locale, visibility))
        ));
    }

    if meta.sensitive {
        body.push_str(&format!(
            "&nbsp;\u{b7}\n{}\n{}\n",
            material_symbol(assets, "visibility_off"),
            escape_once_html(t(locale, "stream_entries.sensitive_content"))
        ));
    }

    if let Some(url) = meta.public_url {
        body.push_str(&format!(
            "&nbsp;\u{b7}\n<a class=\"detailed-status__link\" target=\"blank\" rel=\"noopener\" href=\"{}\">{}\n</a>",
            escape_once_html(url),
            escape_once_html(t(locale, "admin.statuses.view_publicly"))
        ));
    }

    format!("<div class=\"detailed-status__meta\">\n{body}</div>\n")
}

pub fn render(view: &Status<'_>) -> String {
    let classnames = view
        .classnames
        .map(|value| format!(" {value}"))
        .unwrap_or_default();

    let prepend = view
        .prepend
        .as_ref()
        .map(|prepend| prepend_html(view.locale, view.assets, prepend))
        .unwrap_or_default();

    let info = view
        .info
        .as_ref()
        .map(|info| info_html(view.locale, view.assets, info))
        .unwrap_or_default();

    let meta = view
        .meta
        .as_ref()
        .map(|meta| meta_html(view.locale, view.assets, meta))
        .unwrap_or_default();

    format!(
        "<div class=\"status__card{classnames}\">\n{prepend}{info}{}\n{meta}</div>\n",
        view.content
    )
}
