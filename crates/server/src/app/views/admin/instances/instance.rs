use crate::app::helpers::application_helper::material_symbol;
use crate::app::views::views_i18n::{t, t_count};
use crate::config::propshaft::Assets;
use crate::vendor::action_view::{self, escape_once_html, AttrValue, Content};
use crate::vendor::ruby_string::is_blank;

pub struct Instance<'a> {
    pub locale: &'a str,
    pub domain: &'a str,
    pub path: &'a str,
    pub assets: &'a Assets,
    pub failing: bool,
    pub policy_list: Option<&'a str>,
    pub public_comment: Option<&'a str>,
    pub private_comment: Option<&'a str>,
    pub allowed: bool,
    pub accounts_count: i64,
    pub friendly_accounts_count: &'a str,
}

fn comment(locale: &str, kind: &str, value: &str) -> String {
    format!(
        "<span class=\"comment {kind}-comment\">{}: {}</span>\n",
        escape_once_html(t(locale, &format!("admin.domain_blocks.{kind}_comment"))),
        escape_once_html(value)
    )
}

pub fn render(view: &Instance<'_>) -> String {
    let mut small = String::new();
    if let Some(policies) = view.policy_list {
        small.push_str(&format!("{policies}\n"));
        if let Some(public) = view.public_comment.filter(|value| !is_blank(value)) {
            small.push_str(&comment(view.locale, "public", public));
        }
        if let Some(private) = view.private_comment.filter(|value| !is_blank(value)) {
            small.push_str(&comment(view.locale, "private", private));
        }
    } else if view.allowed {
        small.push_str(&format!(
            "{}\n",
            escape_once_html(t(view.locale, "admin.accounts.whitelisted"))
        ));
    } else {
        small.push_str(&format!(
            "{}\n",
            escape_once_html(t(view.locale, "admin.accounts.no_limits_imposed"))
        ));
    }

    let heading = format!(
        "<h4>\n{}\n{}\n<small>\n{small}</small>\n</h4>\n",
        if view.failing {
            material_symbol(view.assets, "warning")
        } else {
            String::new()
        },
        escape_once_html(view.domain),
    );

    let counter = action_view::tag(
        "div",
        Some(&Content::text(view.friendly_accounts_count)),
        &[
            ("class".to_owned(), AttrValue::str("trends__item__current")),
            (
                "title".to_owned(),
                AttrValue::Str(t_count(
                    view.locale,
                    "admin.instances.known_accounts",
                    view.accounts_count,
                )),
            ),
        ],
    );

    format!(
        "<div class=\"directory__tag\">\n{}</div>\n",
        action_view::link_to(
            Some(&Content::safe(format!("{heading}{counter}\n"))),
            view.path,
            &[],
        )
    )
}
