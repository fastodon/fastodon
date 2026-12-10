use crate::app::helpers::application_helper::material_symbol;
use crate::app::views::admin::trends::statuses::BATCH_OBJECT_NAME;
use crate::app::views::admin::trends::{checkbox, row_classes};
use crate::app::views::views_i18n::{t, t_count, t_with};
use crate::config::propshaft::Assets;
use crate::vendor::action_view::{self, escape_once_html, AttrValue, Content};
use crate::vendor::ruby_string::is_blank;

pub struct Media<'a> {
    pub description: Option<&'a str>,
    pub file_name: &'a str,
}

pub struct Status<'a> {
    pub locale: &'a str,
    pub assets: &'a Assets,
    pub id: i64,
    pub account_link: &'a str,
    pub public_url: &'a str,
    pub preview: &'a str,
    pub media: &'a [Media<'a>],
    pub interactions: i64,
    pub friendly_interactions: &'a str,
    pub account_domain: Option<&'a str>,
    pub language: Option<&'a str>,
    pub language_name: Option<&'a str>,
    pub trendable: bool,
    pub account_discoverable: bool,
    pub allowed: bool,
    pub requires_review: bool,
    pub score: &'a str,
    pub rank: i64,
}

pub fn render(view: &Status<'_>) -> String {
    let attachments: String = view
        .media
        .iter()
        .map(|media| {
            let mut attributes = Vec::new();
            if let Some(description) = media.description {
                attributes.push(("title".to_owned(), AttrValue::str(description)));
            }
            format!(
                "{}\n",
                action_view::tag(
                    "abbr",
                    Some(&Content::safe(format!(
                        "\n{}\n{}\n",
                        material_symbol(view.assets, "link"),
                        escape_once_html(media.file_name)
                    ))),
                    &attributes,
                )
            )
        })
        .collect();

    let link = action_view::link_to(
        Some(&Content::safe(format!("{}\n{attachments}", view.preview))),
        view.public_url,
        &[
            ("target".to_owned(), AttrValue::str("_blank")),
            ("class".to_owned(), AttrValue::str("emojify")),
            ("rel".to_owned(), AttrValue::str("noopener")),
        ],
    );

    let mut meta = format!(
        "{}\n",
        escape_once_html(
            &t_count(
                view.locale,
                "admin.trends.statuses.shared_by",
                view.interactions,
            )
            .replace("%{friendly_count}", view.friendly_interactions)
        )
    );

    if view.account_domain.is_some_and(|value| !is_blank(value)) {
        meta.push_str(&format!(
            "\u{b7}\n{}\n",
            escape_once_html(view.account_domain.unwrap_or_default())
        ));
    }
    if view.language.is_some_and(|value| !is_blank(value)) {
        meta.push_str(&format!(
            "\u{b7}\n{}\n",
            escape_once_html(view.language_name.unwrap_or_default())
        ));
    }
    if view.trendable && !view.account_discoverable {
        meta.push_str(&format!(
            "\u{b7}\n{}\n",
            escape_once_html(t(view.locale, "admin.trends.statuses.not_discoverable"))
        ));
    }
    if view.allowed {
        meta.push_str(&format!(
            "\u{b7}\n{}\n",
            action_view::tag(
                "abbr",
                Some(&Content::text(t_with(
                    view.locale,
                    "admin.trends.tags.trending_rank",
                    &[("rank", &view.rank.to_string())],
                ))),
                &[(
                    "title".to_owned(),
                    AttrValue::Str(t_with(
                        view.locale,
                        "admin.trends.tags.current_score",
                        &[("score", view.score)],
                    )),
                )],
            )
        ));
    } else if view.requires_review {
        meta.push_str(&format!(
            "\u{b7}\n{}\n",
            escape_once_html(t(view.locale, "admin.trends.pending_review"))
        ));
    }

    format!(
        "<div class=\"batch-table__row{}\">\n\
         <label class=\"batch-table__row__select batch-table__row__select--aligned batch-checkbox\">\n\
         {}\n</label>\n\
         <div class=\"batch-table__row__content pending-account__header\">\n\
         <div class=\"one-liner\">\n{}\n{link}</div>\n{meta}</div>\n</div>\n",
        row_classes(view.requires_review, view.trendable),
        checkbox(&format!("{BATCH_OBJECT_NAME}[status_ids][]"), view.id),
        view.account_link,
    )
}
