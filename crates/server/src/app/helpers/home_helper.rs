use serde_json::{json, Value};

pub fn default_props(locale: &str) -> Value {
    json!({ "locale": locale })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MinimalAccount<'a> {
    pub acct: &'a str,
    pub display_name_html: &'a str,
    pub avatar_original_url: &'a str,
    pub avatar_static_url: &'a str,
    pub suspended: bool,
    pub activitypub_url: &'a str,
    pub web_url: &'a str,
}

pub fn account_link_to(
    account: Option<&MinimalAccount<'_>>,
    button_html: &str,
    path: Option<&str>,
    autoplay: bool,
    missing_avatar_url: &str,
    contact_missing: &str,
    contact_unavailable: &str,
) -> String {
    let section = match account {
        None => format!(
            "<div class=\"account__display-name\"><div class=\"account__avatar-wrapper\">\
             <img class=\"account__avatar\" src=\"{}\"></div>\
             <span class=\"display-name\"><strong>{}</strong>\
             <span class=\"display-name__account\">{}</span></span></div>",
            escape(missing_avatar_url),
            escape(contact_missing),
            escape(contact_unavailable)
        ),
        Some(account) => {
            let target = path.unwrap_or(if account.suspended {
                account.activitypub_url
            } else {
                account.web_url
            });
            let avatar = if autoplay {
                account.avatar_original_url
            } else {
                account.avatar_static_url
            };
            format!(
                "<a class=\"account__display-name\" href=\"{}\">\
                 <div class=\"account__avatar-wrapper\"><img class=\"account__avatar\" \
                 width=\"46\" height=\"46\" src=\"{}\"></div>\
                 <span class=\"display-name\"><bdi><strong class=\"display-name__html emojify\">\
                 {}</strong></bdi><span class=\"display-name__account\">@{}</span></span></a>",
                escape(target),
                escape(avatar),
                account.display_name_html,
                escape(account.acct)
            )
        }
    };
    format!(
        "<div class=\"account account--minimal\"><div class=\"account__wrapper\">\
         {section}{button_html}</div></div>"
    )
}

fn escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
