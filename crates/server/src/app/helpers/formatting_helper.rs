use crate::app::lib::emoji_formatter::{self, CustomEmoji};
use crate::app::lib::html_aware_formatter;
use crate::app::lib::plain_text_formatter;
use crate::app::lib::text_formatter::{self, Account, Context, Options, SafeHtml};
use crate::vendor::action_view::escape_once_html;
use crate::vendor::ruby_string::is_blank;

pub const SYNDICATED_EMOJI_STYLES: &str = "height: 1.1em; margin: -.2ex .15em .2ex; \
     object-fit: contain; vertical-align: middle; width: 1.1em;";

pub fn html_aware_format(
    text: &str,
    local: bool,
    options: Options,
    context: &dyn Context,
) -> SafeHtml {
    html_aware_formatter::to_safe_html(text, local, options, context)
}

pub fn linkify(text: &str, options: Options, context: &dyn Context) -> SafeHtml {
    text_formatter::TextFormatter::new(text, options, context).to_safe_html()
}

pub fn url_for_preview_card(preview_card_url: &str) -> &str {
    preview_card_url
}

pub fn extract_status_plain_text(text: &str, local: bool) -> String {
    plain_text_formatter::to_plain_text(text, local)
}

#[derive(Debug, Clone, Default)]
pub struct StatusContent {
    pub text: String,
    pub local: bool,

    pub quoted_status_url: Option<String>,

    pub preloaded_accounts: Vec<Account>,

    pub spoiler_text: String,

    pub poll: Option<Poll>,
}

#[derive(Debug, Clone, Default)]
pub struct Poll {
    pub multiple: bool,
    pub options: Vec<String>,
}

pub fn status_content_format(status: &StatusContent, context: &dyn Context) -> SafeHtml {
    let mut options = Options::new();
    options.preloaded_accounts = Some(status.preloaded_accounts.clone());
    options.quoted_status_url = status
        .local
        .then(|| status.quoted_status_url.clone())
        .flatten();
    html_aware_format(&status.text, status.local, options, context)
}

pub fn account_bio_format(note: &str, local: bool, context: &dyn Context) -> SafeHtml {
    html_aware_format(note, local, Options::new(), context)
}

#[derive(Debug, Clone, Default)]
pub struct Field {
    pub value: String,

    pub verified: bool,

    pub account_local: bool,

    pub value_for_verification: String,
}

pub fn account_field_value_format(
    field: &Field,
    with_rel_me: bool,
    context: &dyn Context,
) -> SafeHtml {
    if field.verified && !field.account_local {
        SafeHtml::from(text_formatter::shortened_link(
            &field.value_for_verification,
            false,
        ))
    } else {
        let mut options = Options::new();
        options.with_rel_me = with_rel_me;
        options.with_domains = true;
        options.multiline = false;
        html_aware_format(&field.value, field.account_local, options, context)
    }
}

pub fn rss_status_content_format(
    status: &StatusContent,
    custom_emojis: &[CustomEmoji],
    content_warning: &str,
    context: &dyn Context,
) -> String {
    let wrapped = wrapped_status_content_format(status, content_warning, context);
    let options = emoji_formatter::Options {
        style: Some(SYNDICATED_EMOJI_STYLES.to_owned()),
        ..Default::default()
    };
    emoji_formatter::format(&wrapped, custom_emojis, &options).into_string()
}

fn wrapped_status_content_format(
    status: &StatusContent,
    content_warning: &str,
    context: &dyn Context,
) -> SafeHtml {
    let mut out = String::new();
    if let Some(preroll) = rss_content_preroll(status, content_warning) {
        out.push_str(&preroll);
    }
    out.push_str(status_content_format(status, context).as_str());
    if let Some(postroll) = rss_content_postroll(status) {
        out.push_str(&postroll);
    }
    SafeHtml::from(out)
}

fn rss_content_preroll(status: &StatusContent, content_warning: &str) -> Option<String> {
    if is_blank(&status.spoiler_text) {
        return None;
    }
    Some(format!(
        "<p><strong>{}</strong>{}</p><hr>",
        content_warning,
        escape_once_html(&status.spoiler_text)
    ))
}

fn rss_content_postroll(status: &StatusContent) -> Option<String> {
    let poll = status.poll.as_ref()?;
    Some(format!("<p>{}</p>", poll_option_tags(poll)))
}

fn poll_option_tags(poll: &Poll) -> String {
    let element = if poll.multiple { "checkbox" } else { "radio" };
    poll.options
        .iter()
        .map(|option| {
            format!(
                "<{element} disabled=\"disabled\">{}</{element}>",
                escape_once_html(option)
            )
        })
        .collect::<Vec<_>>()
        .join("<br>")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_syndicated_styles_are_squished() {
        assert!(!SYNDICATED_EMOJI_STYLES.contains('\n'));
        assert!(!SYNDICATED_EMOJI_STYLES.contains("  "));
        assert!(SYNDICATED_EMOJI_STYLES.starts_with("height: 1.1em;"));
        assert!(SYNDICATED_EMOJI_STYLES.ends_with("width: 1.1em;"));
    }

    #[test]
    fn a_blank_spoiler_produces_no_preroll() {
        let mut status = StatusContent::default();
        assert_eq!(rss_content_preroll(&status, "Content warning:"), None);
        status.spoiler_text = "   ".into();
        assert_eq!(rss_content_preroll(&status, "Content warning:"), None);
        status.spoiler_text = "spoilers".into();
        assert_eq!(
            rss_content_preroll(&status, "Content warning:").as_deref(),
            Some("<p><strong>Content warning:</strong>spoilers</p><hr>")
        );
    }

    #[test]
    fn the_spoiler_text_is_escaped() {
        let status = StatusContent {
            spoiler_text: "<b>&</b>".into(),
            ..Default::default()
        };
        assert_eq!(
            rss_content_preroll(&status, "cw").as_deref(),
            Some("<p><strong>cw</strong>&lt;b&gt;&amp;&lt;/b&gt;</p><hr>")
        );
    }

    #[test]
    fn poll_options_are_separated_not_terminated() {
        let poll = Poll {
            multiple: false,
            options: vec!["yes".into()],
        };
        assert_eq!(
            poll_option_tags(&poll),
            "<radio disabled=\"disabled\">yes</radio>"
        );

        let poll = Poll {
            multiple: true,
            options: vec!["yes".into(), "no".into()],
        };
        assert_eq!(
            poll_option_tags(&poll),
            "<checkbox disabled=\"disabled\">yes</checkbox><br>\
             <checkbox disabled=\"disabled\">no</checkbox>"
        );
    }

    #[test]
    fn an_empty_poll_produces_an_empty_paragraph() {
        let status = StatusContent {
            poll: Some(Poll::default()),
            ..Default::default()
        };
        assert_eq!(rss_content_postroll(&status).as_deref(), Some("<p></p>"));
    }

    #[test]
    fn no_poll_means_no_postroll() {
        assert_eq!(rss_content_postroll(&StatusContent::default()), None);
    }
}
