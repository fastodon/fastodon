use crate::app::helpers::application_helper::material_symbol;
use crate::app::views::views_i18n::{t, t_with};
use crate::config::propshaft::Assets;
use crate::vendor::action_view::escape_once_html;
use crate::vendor::ruby_string::is_blank;

pub struct Media<'a> {
    pub description: &'a str,
    pub file_name: &'a str,
}

pub struct StatusEntry<'a> {
    pub id: String,
    pub present: bool,
    pub preview: &'a str,
    pub media: &'a [Media<'a>],
    pub url: &'a str,
    pub created_at: chrono::NaiveDateTime,
    pub application: Option<&'a str>,
}

pub struct Card<'a> {
    pub locale: &'a str,
    pub domain: &'a str,
    pub action: &'a str,
    pub text: &'a str,
    pub linkified_text: &'a str,
    pub report_category: Option<&'a str>,
    pub rules: &'a [String],
    pub statuses: &'a [StatusEntry<'a>],
    pub assets: &'a Assets,
}

pub fn render(card: &Card<'_>) -> String {
    let mut out = String::from("<div class=\"strike-card\">\n");

    if card.action != "none" {
        out.push_str(&format!(
            "<p>{}</p>\n",
            escape_once_html(&t_with(
                card.locale,
                &format!("user_mailer.warning.explanation.{}", card.action),
                &[("instance", card.domain)],
            ))
        ));
    }

    if !is_blank(card.text) {
        out.push_str(&format!("{}\n", card.linkified_text));
    }

    if let Some(category) = card.report_category {
        out.push_str(&format!(
            "<p>\n<strong>{}</strong>\n{}\n</p>\n",
            escape_once_html(t(card.locale, "user_mailer.warning.reason")),
            escape_once_html(t(
                card.locale,
                &format!("user_mailer.warning.categories.{category}")
            ))
        ));

        if category == "violation" && !card.rules.is_empty() {
            let items: String = card
                .rules
                .iter()
                .map(|rule| {
                    format!(
                        "<li>\n<span class=\"strike-card__rules__text\">{}</span>\n</li>\n",
                        escape_once_html(rule)
                    )
                })
                .collect();
            out.push_str(&format!(
                "<ul class=\"strike-card__rules\">\n{items}</ul>\n"
            ));
        }
    }

    if !card.statuses.is_empty() {
        out.push_str(&format!(
            "<p>\n<strong>{}</strong>\n</p>\n",
            escape_once_html(t(card.locale, "user_mailer.warning.statuses"))
        ));
        let items: String = card
            .statuses
            .iter()
            .map(|entry| item(card, entry))
            .collect();
        out.push_str(&format!(
            "<div class=\"strike-card__statuses-list\">\n{items}</div>\n"
        ));
    }

    out.push_str("</div>\n");
    out
}

fn item(card: &Card<'_>, entry: &StatusEntry<'_>) -> String {
    if !entry.present {
        return format!(
            "<div class=\"strike-card__statuses-list__item\">\n\
             <div class=\"one-liner\">{}</div>\n\
             <div class=\"strike-card__statuses-list__item__meta\">\n{}\n</div>\n</div>\n",
            escape_once_html(&t_with(
                card.locale,
                "disputes.strikes.status",
                &[("id", &entry.id)],
            )),
            escape_once_html(t(card.locale, "disputes.strikes.status_removed"))
        );
    }

    let media: String = entry
        .media
        .iter()
        .map(|media| {
            format!(
                "<abbr title=\"{}\">\n{}\n{}\n</abbr>\n",
                escape_once_html(media.description),
                material_symbol(card.assets, "link"),
                escape_once_html(media.file_name)
            )
        })
        .collect();

    let formatted = crate::vendor::ruby_datetime::localized_datetime(entry.created_at, card.locale);
    let application = entry
        .application
        .map(|name| format!("·\n{}\n", escape_once_html(name)))
        .unwrap_or_default();

    format!(
        "<div class=\"strike-card__statuses-list__item\">\n<div class=\"one-liner\">\n\
         <div class=\"emojify\">{}</div>\n{media}</div>\n\
         <div class=\"strike-card__statuses-list__item__meta\">\n\
         <a target=\"_blank\" rel=\"noopener\" href=\"{}\">\
         <time class=\"formatted\" datetime=\"{}\" title=\"{}\">{}</time>\n</a>{application}</div>\n</div>\n",
        entry.preview,
        escape_once_html(entry.url),
        crate::vendor::ruby_datetime::naive_time_iso8601(entry.created_at),
        escape_once_html(&formatted),
        escape_once_html(&formatted)
    )
}
