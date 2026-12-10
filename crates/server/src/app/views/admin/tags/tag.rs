use crate::app::views::views_i18n::t;
use crate::vendor::action_view::escape_once_html;

pub struct Tag<'a> {
    pub locale: &'a str,
    pub id: i64,
    pub formatted_name: &'a str,
    pub usable: bool,
    pub trendable: bool,
    pub requires_review: bool,
    pub requested_review: bool,
    pub tag_path: &'a str,
}

pub fn render(view: &Tag<'_>) -> String {
    let class = if !view.requires_review && !view.usable {
        "batch-table__row batch-table__row--muted"
    } else {
        "batch-table__row"
    };

    let usable = if view.usable {
        t(view.locale, "admin.tags.moderation.usable")
    } else {
        t(view.locale, "admin.tags.moderation.not_usable")
    };
    let trendable = if view.trendable {
        t(view.locale, "admin.tags.moderation.trendable")
    } else {
        t(view.locale, "admin.tags.moderation.not_trendable")
    };

    let review = if view.requested_review {
        format!(
            "<span class=\"information-badge reject\">\n{}\n</span>\n",
            escape_once_html(t(view.locale, "admin.tags.moderation.review_requested"))
        )
    } else if view.requires_review {
        format!(
            "<span class=\"information-badge limit\">\n{}\n</span>\n",
            escape_once_html(t(view.locale, "admin.tags.moderation.pending_review"))
        )
    } else {
        String::new()
    };

    format!(
        "<div class=\"{class}\">\n\
         <div class=\"batch-table__row__content batch-table__row__content--padded pending-account admin-row-with-status\">\n\
         <div class=\"pending-account__header admin-row-with-status__content\">\n<strong>\n<a href=\"{}\">{}</a>\n</strong>\n<br>\n\
         {}\n·\n{}\n</div>\n{review}</div>\n</div>\n",
        escape_once_html(view.tag_path),
        escape_once_html(view.formatted_name),
        escape_once_html(usable),
        escape_once_html(trendable)
    )
}
