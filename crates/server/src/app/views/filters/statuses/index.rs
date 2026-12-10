use crate::app::helpers::application_helper::material_symbol;
use crate::app::views::views_i18n::t;
use crate::config::propshaft::Assets;
use crate::vendor::action_view::escape_once_html;

pub struct Index<'a> {
    pub locale: &'a str,
    pub edit_path: &'a str,
    pub batch_path: &'a str,
    pub page: &'a str,
    pub extra_params: &'a [(String, String)],
    pub rows: &'a [String],
    pub nothing_here: &'a str,
    pub paginator: &'a str,
    pub assets: &'a Assets,
}

pub fn page_title(locale: &str, filter_title: &str) -> String {
    format!(
        "{}\n-\n{}\n",
        escape_once_html(t(locale, "filters.statuses.index.title")),
        escape_once_html(filter_title)
    )
}

fn hidden(name: &str, value: &str) -> String {
    format!(
        "{}\n",
        crate::vendor::action_view::hidden_field_tag(name, Some(value))
    )
}

pub fn render(view: &Index<'_>) -> String {
    let mut fields = hidden("page", view.page);
    for (name, value) in view.extra_params {
        fields.push_str(&hidden(name, value));
    }
    fields.push('\n');

    let actions = if view.rows.is_empty() {
        String::new()
    } else {
        format!(
            "<button name=\"remove\" type=\"submit\" class=\"table-action-link\">{}{}</button>\n",
            material_symbol(view.assets, "close"),
            escape_once_html(t(view.locale, "filters.statuses.batch.remove"))
        )
    };

    let body = if view.rows.is_empty() {
        format!("{}\n", view.nothing_here)
    } else {
        format!("{}\n", view.rows.concat())
    };

    format!(
        "<div class=\"filters\">\n<div class=\"back-link\">\n<a href=\"{}\">{}\n{}\n</a></div>\n</div>\n\
         <p class=\"hint\">{}</p>\n<hr class=\"spacer\">\n\
         <form action=\"{}\" accept-charset=\"UTF-8\" method=\"post\">{fields}\n\
         <div class=\"batch-table\">\n<div class=\"batch-table__toolbar\">\n\
         <label class=\"batch-table__toolbar__select batch-checkbox-all\">\n\
         <input type=\"checkbox\" name=\"batch_checkbox_all\" id=\"batch_checkbox_all\" />\n</label>\n\
         <div class=\"batch-table__toolbar__actions\">\n{actions}</div>\n</div>\n\
         <div class=\"batch-table__body\">\n{body}</div>\n</div>\n</form>{}\n",
        escape_once_html(view.edit_path),
        material_symbol(view.assets, "chevron_left"),
        escape_once_html(t(view.locale, "filters.statuses.back_to_filter")),
        escape_once_html(t(view.locale, "filters.statuses.index.hint")),
        escape_once_html(view.batch_path),
        view.paginator
    )
}
