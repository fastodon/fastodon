use crate::app::views::admin::instances::FILTER_KEYS;
use crate::app::views::views_i18n::{t, title};
use crate::vendor::action_view::{self, escape_once_html, AttrValue, Content};

pub const TITLE_KEY: &str = "admin.instances.title";

pub struct Index<'a> {
    pub locale: &'a str,
    pub limited_federation: bool,
    pub search_url: &'a str,
    pub reset_path: &'a str,
    pub carried: &'a [(String, String)],
    pub by_domain: Option<&'a str>,
    pub moderation_links: &'a [String],
    pub availability_links: &'a [String],
    pub items: &'a [String],
    pub pagination: &'a str,
}

pub struct HeadingAction<'a> {
    pub label: &'a str,
    pub path: &'a str,
    pub id: Option<&'a str>,
}

pub fn page_title(locale: &str) -> String {
    title(locale, TITLE_KEY)
}

pub fn heading_actions(actions: &[HeadingAction<'_>]) -> String {
    actions
        .iter()
        .map(|action| {
            let mut attributes = vec![("class".to_owned(), AttrValue::str("button"))];
            if let Some(id) = action.id {
                attributes.push(("id".to_owned(), AttrValue::str(id)));
            }
            format!(
                "{}\n",
                action_view::link_to(Some(&Content::text(action.label)), action.path, &attributes,)
            )
        })
        .collect()
}

fn subset(locale: &str, key: &str, links: &[String]) -> String {
    let items: String = links
        .iter()
        .map(|link| format!("<li>{link}</li>\n"))
        .collect();
    format!(
        "<div class=\"filter-subset\">\n<strong>{}</strong>\n<ul>\n{items}</ul>\n</div>\n",
        escape_once_html(t(locale, key))
    )
}

pub fn render(view: &Index<'_>) -> String {
    let filters = format!(
        "<div class=\"filters\">\n{}{}</div>\n",
        subset(
            view.locale,
            "admin.instances.moderation.title",
            view.moderation_links
        ),
        subset(
            view.locale,
            "admin.instances.availability.title",
            view.availability_links
        ),
    );

    let search = if view.limited_federation {
        String::new()
    } else {
        let mut attributes: Vec<(String, AttrValue)> = Vec::new();
        if let Some(value) = view.by_domain {
            attributes.push(("value".to_owned(), AttrValue::str(value)));
        }
        attributes.push(("class".to_owned(), AttrValue::str("string optional")));
        attributes.push((
            "placeholder".to_owned(),
            AttrValue::str(t(view.locale, "admin.instances.by_domain")),
        ));
        attributes.push(("type".to_owned(), AttrValue::str("text")));
        attributes.push(("name".to_owned(), AttrValue::str("by_domain")));
        attributes.push(("id".to_owned(), AttrValue::str("by_domain")));

        let reset = action_view::link_to(
            Some(&Content::text(t(view.locale, "admin.accounts.reset"))),
            view.reset_path,
            &[(
                "class".to_owned(),
                AttrValue::str("button button--dangerous"),
            )],
        );

        format!(
            "<form class=\"simple_form\" action=\"{}\" accept-charset=\"UTF-8\" \
             method=\"get\"><div class=\"fields-group\">\n{}\
             <div class=\"input string optional\">\n{}\n</div>\n\
             <div class=\"actions\">\n<button class=\"button\">{}</button>\n{reset}\n</div>\n\
             </div>\n</form>",
            escape_once_html(view.search_url),
            crate::app::views::admin::shared::hidden_filters::render(&FILTER_KEYS, view.carried),
            action_view::self_closing("input", &attributes),
            escape_once_html(t(view.locale, "admin.accounts.search")),
        )
    };

    let body = if view.items.is_empty() {
        format!(
            "<div class=\"muted-hint center-text\">\n{}\n</div>\n",
            escape_once_html(t(view.locale, "admin.instances.empty"))
        )
    } else {
        format!("{}\n", view.items.concat())
    };

    format!(
        "{filters}{search}<hr class=\"spacer\">\n{body}{}\n",
        view.pagination
    )
}
