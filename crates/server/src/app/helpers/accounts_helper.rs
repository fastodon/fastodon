use crate::vendor::action_view::escape_once_html;
use crate::vendor::number_helper::{number_to_human, HumanOptions};
use crate::vendor::ruby_string::is_blank;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HtmlOutput {
    pub text: String,
    pub html_safe: bool,
}

/// `display_name.presence || username`.
pub fn name_or_username<'a>(display_name: &'a str, username: &'a str) -> &'a str {
    if is_blank(display_name) {
        username
    } else {
        display_name
    }
}

pub fn display_name(
    account_display_name: Option<&str>,
    username: &str,
    custom_emojify: bool,
    render_custom_emojis: impl FnOnce(&str) -> String,
) -> HtmlOutput {
    let selected = name_or_username(account_display_name.unwrap_or_default(), username);

    if custom_emojify {
        HtmlOutput {
            text: render_custom_emojis(&escape_once_html(selected)),
            html_safe: true,
        }
    } else {
        HtmlOutput {
            text: selected.to_owned(),
            html_safe: false,
        }
    }
}

pub async fn account_custom_emojis(
    state: &crate::AppState,
    account: &crate::models::account::AccountRow,
) -> crate::error::AppResult<Vec<crate::app::lib::emoji_formatter::CustomEmoji>> {
    let mut redis = state.redis.clone();
    let rows = account.emojis(state.reading(), &mut redis).await?;
    crate::app::lib::emoji_formatter::CustomEmoji::from_records(&rows, &state.runtime.renderer)
}

pub fn custom_emojified_display_name(
    account: &crate::models::account::AccountRow,
    emojis: &[crate::app::lib::emoji_formatter::CustomEmoji],
    autoplay: bool,
) -> String {
    display_name(
        Some(&account.display_name),
        &account.username,
        true,
        |escaped| {
            crate::app::helpers::application_helper::prerender_custom_emojis(
                &crate::app::lib::text_formatter::SafeHtml::from(escaped.to_owned()),
                emojis,
                autoplay,
            )
            .into_string()
        },
    )
    .text
}

pub async fn account_bio_html(
    state: &crate::AppState,
    account: &crate::models::account::AccountRow,
    emojis: &[crate::app::lib::emoji_formatter::CustomEmoji],
    autoplay: bool,
) -> crate::error::AppResult<String> {
    let note = account.note.clone();
    let local = account.is_local();
    let mut redis = state.redis.clone();
    let formatted = crate::app::lib::inline_renderer::with_resolved_mentions(
        state.reading(),
        &mut redis,
        &state.runtime.renderer,
        move |context| {
            crate::app::helpers::formatting_helper::account_bio_format(&note, local, context)
                .into_string()
        },
    )
    .await?;
    Ok(
        crate::app::helpers::application_helper::prerender_custom_emojis(
            &crate::app::lib::text_formatter::SafeHtml::from(formatted),
            emojis,
            autoplay,
        )
        .into_string(),
    )
}

pub fn acct(local: bool, account_acct: &str, pretty_acct: &str, site_hostname: &str) -> String {
    if local {
        format!("@{account_acct}@{site_hostname}")
    } else {
        format!("@{pretty_acct}")
    }
}

pub fn account_formatted_stat(value: i64, options: &HumanOptions) -> String {
    number_to_human(value, options)
}

pub struct AccountLabels<'a> {
    pub posts: &'a str,
    pub following: &'a str,
    pub followers: &'a str,
}

pub fn account_description(
    statuses_count: i64,
    following_count: i64,
    followers_count: i64,
    note: &str,
    labels: AccountLabels<'_>,
    options: &HumanOptions,
) -> String {
    let prefix = [
        format!(
            "{} {}",
            account_formatted_stat(statuses_count, options),
            labels.posts
        ),
        format!(
            "{} {}",
            account_formatted_stat(following_count, options),
            labels.following
        ),
        format!(
            "{} {}",
            account_formatted_stat(followers_count, options),
            labels.followers
        ),
    ]
    .join(", ");

    format!("{prefix} · {note}")
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    fn options() -> HumanOptions {
        HumanOptions {
            precision: 3,
            significant: true,
            strip_insignificant_zeros: true,
            format: "%n%u".into(),
            separator: ".".into(),
            delimiter: ",".into(),
            units: BTreeMap::from([(0, "".into()), (3, "K".into()), (6, "M".into())]),
            plural_units: BTreeMap::new(),
            plural_rule: crate::vendor::number_helper::PluralRule::Other,
        }
    }

    #[test]
    fn custom_display_name_escapes_before_rendering() {
        assert_eq!(
            display_name(Some("<A & B>"), "fallback", true, |name| format!(
                "render({name})"
            )),
            HtmlOutput {
                text: "render(&lt;A &amp; B&gt;)".to_owned(),
                html_safe: true,
            }
        );
    }

    #[test]
    fn description_keeps_even_an_empty_note_separator() {
        assert_eq!(
            account_description(
                1_234,
                1,
                0,
                "",
                AccountLabels {
                    posts: "Posts",
                    following: "Following",
                    followers: "Followers"
                },
                &options(),
            ),
            "1.23K Posts, 1 Following, 0 Followers · "
        );
    }
}
