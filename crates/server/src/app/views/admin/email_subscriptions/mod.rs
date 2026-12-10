pub mod accounts;
pub mod additional_footer_texts;
pub mod index;
pub mod setups;
pub mod status;

use crate::app::helpers::application_helper::emptyphaunt;
use crate::app::views::views_i18n::{t, title};
use crate::config::propshaft::Assets;
use crate::vendor::action_view::escape_once_html;

pub const INDEX_TITLE_KEY: &str = "admin.email_subscriptions.index.title";

pub const INDEX_LEAD_KEY: &str = "admin.email_subscriptions.index.lead";

pub fn page_title(locale: &str) -> String {
    title(locale, INDEX_TITLE_KEY)
}

pub fn heading(locale: &str) -> String {
    format!(
        "<div class=\"heading-with-lead\">\n<h1>{}</h1>\n<p class=\"lead\">{}</p>\n</div>\n",
        escape_once_html(t(locale, INDEX_TITLE_KEY)),
        escape_once_html(t(locale, INDEX_LEAD_KEY)),
    )
}

pub fn subheading(title: &str, lead: Option<&str>, action: Option<&str>) -> String {
    let lead = match lead {
        Some(lead) => format!("<p>{}</p>\n", escape_once_html(lead)),
        None => String::new(),
    };
    let action = match action {
        Some(action) => {
            format!("<div class=\"subheading-with-action__action\">\n{action}\n</div>\n")
        }
        None => String::new(),
    };
    format!(
        "<div class=\"subheading-with-action\">\n\
         <div class=\"subheading-with-action__subheading\">\n<h3>{}</h3>\n{lead}</div>\n\
         {action}</div>\n",
        escape_once_html(title)
    )
}

pub fn empty_state(
    assets: &Assets,
    title: &str,
    description: &str,
    action: Option<&str>,
) -> String {
    let action = match action {
        Some(action) => format!("<div class=\"empty-state__action\">\n{action}\n</div>\n"),
        None => String::new(),
    };
    format!(
        "<div class=\"empty-state\">\n{}\n\
         <div class=\"empty-state__title-and-description\">\n\
         <div class=\"empty-state__title-and-description__title\">\n{}\n</div>\n\
         <div class=\"empty-state__title-and-description__description\">\n{}\n</div>\n</div>\n\
         {action}</div>\n",
        emptyphaunt(assets),
        escape_once_html(title),
        escape_once_html(description),
    )
}

pub fn actions_list_item(label: &str, hint: Option<&str>, action: &str) -> String {
    let hint = match hint {
        Some(hint) => format!(
            "<div class=\"actions-list__item__label__hint\">\n{}\n</div>\n",
            escape_once_html(hint)
        ),
        None => String::new(),
    };
    format!(
        "<div class=\"actions-list__item\">\n<div class=\"actions-list__item__label\">\n\
         <div class=\"actions-list__item__label__label\">\n{}\n</div>\n{hint}</div>\n\
         <div class=\"actions-list__item__action\">\n{action}\n</div>\n</div>\n",
        escape_once_html(label)
    )
}
