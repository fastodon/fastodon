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

/// `account_link_to(account, '', path:)` for a loaded account, as the admin and relationship
/// pages render it.
pub async fn minimal_account_link(
    state: &crate::AppState,
    account: &crate::models::account::AccountRow,
    autoplay: crate::app::helpers::statuses_helper::Autoplay,
    path: Option<&str>,
) -> crate::error::AppResult<String> {
    let emojis =
        crate::app::helpers::accounts_helper::account_custom_emojis(state, account).await?;
    let display_name = crate::app::helpers::accounts_helper::custom_emojified_display_name(
        account,
        &emojis,
        autoplay.preferred,
    );
    let ctx = &state.runtime.renderer.ctx;
    let activitypub_url = ctx
        .uris
        .url_for(&crate::app::lib::activitypub_tag_manager::Target::Account(
            crate::app::lib::inline_renderer::account_ref(account),
        ))
        .unwrap_or_default();
    let web_url = ctx.routes.web_url(&format!("@{}", account.pretty_acct()));
    let paperclip = &state.runtime.renderer.paperclip;
    Ok(account_link_to(
        Some(&MinimalAccount {
            acct: &account.acct(),
            display_name_html: &display_name,
            avatar_original_url: &account.avatar_original_url(paperclip),
            avatar_static_url: &account.avatar_static_url(paperclip),
            suspended: account.suspended_at.is_some() && !account.is_instance_actor(),
            activitypub_url: &activitypub_url,
            web_url: &web_url,
        }),
        "",
        path,
        autoplay.setting,
        "",
        "",
        "",
    ))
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
