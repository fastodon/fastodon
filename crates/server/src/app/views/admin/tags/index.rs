use crate::app::views::admin::tags::MODERATION_STATUSES;
use crate::app::views::views_i18n::{t, title};
use crate::vendor::action_view::{self, escape_once_html, AttrValue, Content};

pub struct Index<'a> {
    pub locale: &'a str,
    pub search_url: &'a str,
    pub reset_path: &'a str,
    pub status: Option<&'a str>,
    pub order: Option<&'a str>,
    pub name: Option<&'a str>,
    pub items: &'a [String],
    pub nothing_here: &'a str,
    pub pagination: &'a str,
}

pub fn page_title(locale: &str) -> String {
    title(locale, "admin.tags.title")
}

fn option(label: &str, value: &str, selected: bool) -> String {
    let mut attributes = Vec::new();
    if selected {
        attributes.push(("selected".to_owned(), AttrValue::str("selected")));
    }
    attributes.push(("value".to_owned(), AttrValue::str(value)));
    action_view::tag("option", Some(&Content::text(label)), &attributes)
}

fn select(name: &str, options: Vec<String>) -> String {
    action_view::tag(
        "select",
        Some(&Content::safe(options.join("\n"))),
        &[
            ("name".to_owned(), AttrValue::str(name)),
            ("id".to_owned(), AttrValue::str(name)),
        ],
    )
}

fn subset(label: &str, control: &str, extra_class: &str) -> String {
    format!(
        "<div class=\"filter-subset filter-subset--with-select\">\n<strong>{}</strong>\n\
         <div class=\"input select{extra_class}\">\n{control}\n</div>\n</div>\n",
        escape_once_html(label)
    )
}

pub fn render(view: &Index<'_>) -> String {
    let mut status_options = vec![option(t(view.locale, "generic.all"), "", false)];
    for status in MODERATION_STATUSES {
        status_options.push(option(
            t(view.locale, &format!("admin.tags.moderation.{status}")),
            status,
            view.status == Some(status),
        ));
    }

    let order_options = vec![
        option(
            t(view.locale, "admin.tags.newest"),
            "newest",
            view.order == Some("newest"),
        ),
        option(
            t(view.locale, "admin.tags.oldest"),
            "oldest",
            view.order == Some("oldest"),
        ),
    ];

    let mut name_attributes: Vec<(String, AttrValue)> = Vec::new();
    if let Some(name) = view.name {
        name_attributes.push(("value".to_owned(), AttrValue::str(name)));
    }
    name_attributes.push(("class".to_owned(), AttrValue::str("string optional")));
    name_attributes.push((
        "placeholder".to_owned(),
        AttrValue::str(t(view.locale, "admin.tags.name")),
    ));
    name_attributes.push(("type".to_owned(), AttrValue::str("text")));
    name_attributes.push(("name".to_owned(), AttrValue::str("name")));
    name_attributes.push(("id".to_owned(), AttrValue::str("name")));
    let name_field = action_view::self_closing("input", &name_attributes);

    let reset = action_view::link_to(
        Some(&Content::text(t(view.locale, "admin.tags.reset"))),
        view.reset_path,
        &[(
            "class".to_owned(),
            AttrValue::str("button button--dangerous"),
        )],
    );

    let body = if view.items.is_empty() {
        format!("{}\n", view.nothing_here)
    } else {
        format!("{}\n", view.items.concat())
    };

    format!(
        "<form class=\"simple_form\" action=\"{}\" accept-charset=\"UTF-8\" \
         method=\"get\"><div class=\"filters\">\n{}{}</div>\n\
         <div class=\"fields-group\">\n<div class=\"input string optional\">\n{name_field}\n</div>\n</div>\n\
         <div class=\"actions\">\n<button class=\"button\">{}</button>\n{reset}\n</div>\n</form>\
         <hr class=\"spacer\">\n<div class=\"batch-table batch-table--no-toolbar\">\n\
         <div class=\"batch-table__toolbar\"></div>\n<div class=\"batch-table__body\">\n{body}\
         </div>\n</div>\n{}\n",
        escape_once_html(view.search_url),
        subset(
            t(view.locale, "admin.tags.moderation.title"),
            &select("status", status_options),
            " optional"
        ),
        subset(
            t(view.locale, "generic.order_by"),
            &select("order", order_options),
            ""
        ),
        escape_once_html(t(view.locale, "admin.tags.search")),
        view.pagination
    )
}
