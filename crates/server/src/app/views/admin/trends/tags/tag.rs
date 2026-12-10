use crate::app::views::admin::trends::tags::BATCH_OBJECT_NAME;
use crate::app::views::admin::trends::{checkbox, row_classes};
use crate::app::views::views_i18n::{t, t_count, t_with};
use crate::vendor::action_view::{self, escape_once_html, AttrValue, Content};

pub struct Tag<'a> {
    pub locale: &'a str,
    pub id: i64,
    pub formatted_name: &'a str,
    pub admin_path: &'a str,
    pub public_path: &'a str,
    pub accounts_over_week: i64,
    pub trendable: bool,
    pub requires_review: bool,
    pub decaying: bool,
    pub peaked_on: Option<&'a str>,
    pub score: &'a str,
    pub rank: i64,
}

pub fn render(view: &Tag<'_>) -> String {
    let admin_link = action_view::link_to(
        Some(&Content::text(view.formatted_name)),
        view.admin_path,
        &[],
    );

    let usage = action_view::link_to(
        Some(&Content::safe(format!(
            "{}\n",
            escape_once_html(&t_count(
                view.locale,
                "admin.trends.tags.used_by_over_week",
                view.accounts_over_week,
            ))
        ))),
        view.public_path,
        &[
            ("target".to_owned(), AttrValue::str("_blank")),
            ("rel".to_owned(), AttrValue::str("noopener")),
        ],
    );

    let mut extra = String::new();
    if view.trendable {
        extra.push_str(&format!(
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
            extra.push_str(&format!(
                "\u{b7}\n{}\n",
                escape_once_html(&t_with(
                    view.locale,
                    "admin.trends.tags.peaked_on_and_decaying",
                    &[("date", view.peaked_on.unwrap_or_default())],
                ))
            ));
        }
    } else if view.requires_review {
        extra.push_str(&format!(
            "\u{b7}\n{}\n",
            escape_once_html(t(view.locale, "admin.trends.pending_review"))
        ));
    }

    format!(
        "<div class=\"batch-table__row{}\">\n\
         <label class=\"batch-table__row__select batch-table__row__select--aligned batch-checkbox\">\n\
         {}\n</label>\n\
         <div class=\"batch-table__row__content pending-account\">\n\
         <div class=\"pending-account__header\">\n{admin_link}\n<br>\n{usage}{extra}</div>\n\
         </div>\n</div>\n",
        row_classes(view.requires_review, view.trendable),
        checkbox(&format!("{BATCH_OBJECT_NAME}[tag_ids][]"), view.id),
    )
}
