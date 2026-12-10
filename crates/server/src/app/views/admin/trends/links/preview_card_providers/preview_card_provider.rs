use crate::app::views::admin::trends::links::preview_card_providers::BATCH_OBJECT_NAME;
use crate::app::views::admin::trends::{checkbox, row_classes};
use crate::app::views::views_i18n::t;
use crate::vendor::action_view::escape_once_html;

pub struct PreviewCardProvider<'a> {
    pub locale: &'a str,
    pub id: i64,
    pub domain: &'a str,
    pub trendable: bool,
    pub requires_review: bool,
}

pub fn render(view: &PreviewCardProvider<'_>) -> String {
    let status = if view.requires_review {
        t(view.locale, "admin.trends.pending_review")
    } else if view.trendable {
        t(view.locale, "admin.trends.preview_card_providers.allowed")
    } else {
        t(view.locale, "admin.trends.preview_card_providers.rejected")
    };

    format!(
        "<div class=\"batch-table__row{}\">\n\
         <label class=\"batch-table__row__select batch-table__row__select--aligned batch-checkbox\">\n\
         {}\n</label>\n\
         <div class=\"batch-table__row__content pending-account\">\n\
         <div class=\"pending-account__header\">\n<strong>{}</strong>\n<br>\n{}\n</div>\n\
         </div>\n</div>\n",
        row_classes(view.requires_review, view.trendable),
        checkbox(
            &format!("{BATCH_OBJECT_NAME}[preview_card_provider_ids][]"),
            view.id
        ),
        escape_once_html(view.domain),
        escape_once_html(status),
    )
}
