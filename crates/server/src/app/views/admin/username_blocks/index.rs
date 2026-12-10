use crate::app::views::admin::ip_blocks::index::batch_button;
use crate::app::views::views_i18n::{t, title};
use crate::config::propshaft::Assets;
use crate::vendor::action_view::{self, escape_once_html, AttrValue, Content};

pub struct Index<'a> {
    pub locale: &'a str,
    pub batch_path: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub page: &'a str,
    pub assets: &'a Assets,
    pub items: &'a [String],
    pub nothing_here: &'a str,
    pub pagination: &'a str,
}

pub fn page_title(locale: &str) -> String {
    title(locale, "admin.username_blocks.title")
}

pub fn heading_actions(locale: &str, new_username_block_path: &str) -> String {
    format!(
        "{}\n",
        action_view::link_to(
            Some(&Content::text(t(locale, "admin.username_blocks.add_new"))),
            new_username_block_path,
            &[("class".to_owned(), AttrValue::str("button"))],
        )
    )
}

pub fn render(view: &Index<'_>) -> String {
    let hidden = action_view::self_closing(
        "input",
        &[
            ("type".to_owned(), AttrValue::str("hidden")),
            ("name".to_owned(), AttrValue::str("page")),
            ("id".to_owned(), AttrValue::str("page")),
            ("value".to_owned(), AttrValue::str(view.page)),
        ],
    );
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

    let actions = format!(
        "{}\n",
        batch_button(
            view.locale,
            view.assets,
            "close",
            t(view.locale, "admin.username_blocks.delete"),
            "delete"
        )
    );

    let body = if view.items.is_empty() {
        format!("{}\n", view.nothing_here)
    } else {
        format!("{}\n", view.items.concat())
    };

    format!(
        "<form action=\"{}\" accept-charset=\"UTF-8\" method=\"post\">\
         {token}{hidden}\n<div class=\"batch-table\">\n<div class=\"batch-table__toolbar\">\n\
         <label class=\"batch-table__toolbar__select batch-checkbox-all\">\n\
         <input type=\"checkbox\" name=\"batch_checkbox_all\" id=\"batch_checkbox_all\" />\n\
         </label>\n<div class=\"batch-table__toolbar__actions\">\n{actions}</div>\n</div>\n\
         <div class=\"batch-table__body\">\n{body}</div>\n</div>\n</form>{}\n",
        escape_once_html(view.batch_path),
        view.pagination
    )
}
