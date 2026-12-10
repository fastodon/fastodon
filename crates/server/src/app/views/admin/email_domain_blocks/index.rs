use crate::app::views::admin::ip_blocks::index::batch_button;
use crate::app::views::views_i18n::{t, title};
use crate::config::propshaft::Assets;
use crate::vendor::action_view::{self, escape_once_html, AttrValue, Content};

pub struct Index<'a> {
    pub locale: &'a str,
    pub search_path: &'a str,
    pub batch_path: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub domain: Option<&'a str>,
    pub page: &'a str,
    pub assets: &'a Assets,
    pub items: &'a [String],
    pub nothing_here: &'a str,
    pub pagination: &'a str,
}

pub fn page_title(locale: &str) -> String {
    title(locale, "admin.email_domain_blocks.title")
}

pub fn heading_actions(locale: &str, new_path: &str) -> String {
    format!(
        "{}\n",
        action_view::link_to(
            Some(&Content::text(t(
                locale,
                "admin.email_domain_blocks.add_new"
            ))),
            new_path,
            &[("class".to_owned(), AttrValue::str("button"))],
        )
    )
}

fn search_form(view: &Index<'_>) -> String {
    let mut attributes: Vec<(String, AttrValue)> = Vec::new();
    if let Some(domain) = view.domain {
        attributes.push(("value".to_owned(), AttrValue::str(domain)));
    }
    attributes.push(("class".to_owned(), AttrValue::str("string optional")));
    attributes.push((
        "placeholder".to_owned(),
        AttrValue::str(t(view.locale, "admin.email_domain_blocks.domain")),
    ));
    attributes.push(("type".to_owned(), AttrValue::str("text")));
    attributes.push(("name".to_owned(), AttrValue::str("by_domain")));
    attributes.push(("id".to_owned(), AttrValue::str("by_domain")));
    let field = action_view::self_closing("input", &attributes);

    let reset = action_view::link_to(
        Some(&Content::text(t(
            view.locale,
            "admin.email_domain_blocks.reset",
        ))),
        view.search_path,
        &[(
            "class".to_owned(),
            AttrValue::str("button button--dangerous"),
        )],
    );

    format!(
        "<form class=\"simple_form\" action=\"{}\" accept-charset=\"UTF-8\" \
         method=\"get\"><div class=\"fields-group\">\n<div class=\"input string optional\">\n\
         {field}\n</div>\n</div>\n<div class=\"actions\">\n<button class=\"button\">{}</button>\n\
         {reset}\n</div>\n</form>",
        escape_once_html(view.search_path),
        escape_once_html(t(view.locale, "admin.email_domain_blocks.search"))
    )
}

pub fn render(view: &Index<'_>) -> String {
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

    let domain_hidden = match view.domain {
        Some(domain) => action_view::hidden_field_tag("by_domain", Some(domain)),
        None => String::new(),
    };

    let actions = format!(
        "{}\n",
        batch_button(
            view.locale,
            view.assets,
            "close",
            t(view.locale, "admin.email_domain_blocks.delete"),
            "delete"
        )
    );

    let body = if view.items.is_empty() {
        format!("{}\n", view.nothing_here)
    } else {
        format!("{}\n", view.items.concat())
    };

    format!(
        "{}<hr class=\"spacer\">\n<form action=\"{}\" accept-charset=\"UTF-8\" \
         method=\"post\">{token}{}\n{domain_hidden}\n\
         <div class=\"batch-table\">\n<div class=\"batch-table__toolbar\">\n\
         <label class=\"batch-table__toolbar__select batch-checkbox-all\">\n\
         <input type=\"checkbox\" name=\"batch_checkbox_all\" id=\"batch_checkbox_all\" />\n\
         </label>\n<div class=\"batch-table__toolbar__actions\">\n{actions}</div>\n</div>\n\
         <div class=\"batch-table__body\">\n{body}</div>\n</div>\n</form>{}\n",
        search_form(view),
        escape_once_html(view.batch_path),
        action_view::hidden_field_tag("page", Some(view.page)),
        view.pagination
    )
}
