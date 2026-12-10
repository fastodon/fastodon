use crate::app::views::admin::ip_blocks::index::batch_button;
use crate::app::views::views_i18n::{t, t_with, title};
use crate::config::propshaft::Assets;
use crate::vendor::action_view::{self, escape_once_html, AttrValue};
use crate::vendor::ruby_string::is_blank;

pub struct Import<'a> {
    pub locale: &'a str,
    pub batch_path: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub global_private_comment: Option<&'a str>,
    pub assets: &'a Assets,
    pub items: &'a [String],
    pub nothing_here: &'a str,
}

pub fn page_title(locale: &str) -> String {
    title(locale, "admin.export_domain_blocks.import.title")
}

pub fn render(view: &Import<'_>) -> String {
    let token = match view.authenticity_token {
        Some(token) => action_view::self_closing(
            "input",
            &[
                ("type".to_owned(), AttrValue::str("hidden")),
                ("name".to_owned(), AttrValue::str("authenticity_token")),
                ("value".to_owned(), AttrValue::str(token)),
            ],
        ),
        None => String::new(),
    };

    let private_comment = match view.global_private_comment.filter(|value| !is_blank(value)) {
        Some(comment) => format!(
            "<p>{}</p>\n",
            t_with(
                view.locale,
                "admin.export_domain_blocks.import.private_comment_description_html",
                &[("comment", &escape_once_html(comment))],
            )
        ),
        None => String::new(),
    };

    let body = if view.items.is_empty() {
        format!("{}\n", view.nothing_here)
    } else {
        view.items
            .iter()
            .map(|item| format!("{item}\n"))
            .collect::<String>()
    };

    format!(
        "<p>{}</p>\n{private_comment}<form action=\"{}\" accept-charset=\"UTF-8\" \
         method=\"post\">{token}<div class=\"batch-table\">\n\
         <div class=\"batch-table__toolbar\">\n\
         <label class=\"batch-table__toolbar__select batch-checkbox-all\">\n\
         <input type=\"checkbox\" name=\"batch_checkbox_all\" id=\"batch_checkbox_all\" />\n\
         </label>\n<div class=\"batch-table__toolbar__actions\">\n{}\n</div>\n</div>\n\
         <div class=\"batch-table__body\">\n{body}</div>\n</div>\n</form>",
        t(
            view.locale,
            "admin.export_domain_blocks.import.description_html"
        ),
        escape_once_html(view.batch_path),
        batch_button(
            view.locale,
            view.assets,
            "content_copy",
            t(view.locale, "admin.domain_blocks.import"),
            "save"
        )
    )
}
