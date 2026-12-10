use crate::app::views::admin::trends::links::BATCH_OBJECT_NAME;
use crate::app::views::admin::trends::{checkbox, row_classes};
use crate::app::views::views_i18n::{t, t_count, t_with};
use crate::vendor::action_view::{self, escape_once_html, AttrValue, Content};
use crate::vendor::ruby_string::is_blank;

pub struct PreviewCard<'a> {
    pub locale: &'a str,
    pub id: i64,
    pub title: &'a str,
    pub url: &'a str,
    pub provider_name: Option<&'a str>,
    pub language: Option<&'a str>,
    pub language_name: Option<&'a str>,
    pub accounts_over_week: i64,
    pub allowed: bool,
    pub trendable: bool,
    pub requires_review: bool,
    pub decaying: bool,
    pub peaked_on: Option<&'a str>,
    pub score: &'a str,
    pub rank: i64,
}

pub fn render(view: &PreviewCard<'_>) -> String {
    let mut attributes = Vec::new();
    if let Some(language) = view.language {
        attributes.push(("lang".to_owned(), AttrValue::str(language)));
    }
    attributes.push(("href".to_owned(), AttrValue::str(view.url)));
    let title = format!(
        "<a{}>{}</a>",
        attributes
            .iter()
            .map(|(key, value)| match value {
                AttrValue::Str(text) => format!(" {key}=\"{}\"", escape_once_html(text)),
                _ => String::new(),
            })
            .collect::<String>(),
        escape_once_html(view.title)
    );

    let mut meta = String::new();
    if let Some(provider) = view.provider_name.filter(|value| !is_blank(value)) {
        let mut span_attributes = Vec::new();
        if let Some(language) = view.language {
            span_attributes.push(("lang".to_owned(), AttrValue::str(language)));
        }
        meta.push_str(&format!(
            "{}\n\u{b7}\n",
            action_view::tag("span", Some(&Content::text(provider)), &span_attributes)
        ));
    }
    if view.language.is_some_and(|value| !is_blank(value)) {
        meta.push_str(&format!(
            "{}\n\u{b7}\n",
            escape_once_html(view.language_name.unwrap_or_default())
        ));
    }
    meta.push_str(&format!(
        "{}\n",
        escape_once_html(&t_count(
            view.locale,
            "admin.trends.links.shared_by_over_week",
            view.accounts_over_week,
        ))
    ));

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
        if view.decaying {
            meta.push_str(&format!(
                "\u{b7}\n{}\n",
                escape_once_html(&t_with(
                    view.locale,
                    "admin.trends.tags.peaked_on_and_decaying",
                    &[("date", view.peaked_on.unwrap_or_default())],
                ))
            ));
        }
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
         <div class=\"batch-table__row__content pending-account\">\n\
         <div class=\"pending-account__header\">\n{title}\n<br>\n{meta}</div>\n\
         </div>\n</div>\n",
        row_classes(view.requires_review, view.trendable),
        checkbox(&format!("{BATCH_OBJECT_NAME}[preview_card_ids][]"), view.id),
    )
}
