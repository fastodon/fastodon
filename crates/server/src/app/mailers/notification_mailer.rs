use chrono::NaiveDateTime;

use super::application_mailer::{self, Metadata, Translations};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextStatus<'a> {
    pub spoiler_text: &'a str,
    pub text: &'a str,
    pub quoted_text: Option<&'a str>,
    pub url: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HtmlMedia<'a> {
    Image { url: &'a str, description: &'a str },
    Link { url: &'a str },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NestedHtmlStatus<'a> {
    pub account_name: &'a str,
    pub account_acct: &'a str,
    pub account_avatar_url: &'a str,
    pub spoiler_text: &'a str,
    pub content_html: &'a str,
    pub media: &'a [HtmlMedia<'a>],
    pub created_at: &'a str,
    pub url: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HtmlStatus<'a> {
    pub account_name: &'a str,
    pub account_acct: &'a str,
    pub account_avatar_url: &'a str,
    pub spoiler_text: &'a str,
    pub content_html: &'a str,
    pub media: &'a [HtmlMedia<'a>],
    pub created_at: &'a str,
    pub url: &'a str,
    pub quote: Option<NestedHtmlStatus<'a>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HtmlContext<'a> {
    pub locale: &'a str,
    pub root_url: &'a str,
    pub logo_url: &'a str,
    pub footer_logo_url: &'a str,
    pub site_hostname: &'a str,
    pub heading_image_url: &'a str,
    pub preferences_url: &'a str,
    pub unsubscribe_url: &'a str,
    pub sender_pretty_acct: &'a str,
}

pub const ACTIONS: [&str; 6] = [
    "mention",
    "quote",
    "follow",
    "favourite",
    "reblog",
    "follow_request",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Input<'a> {
    pub action: &'a str,
    pub locale: &'a str,
    pub recipient_email: &'a str,
    pub recipient_username: &'a str,
    pub sender_acct: &'a str,
    pub local_domain: &'a str,
    pub unsubscribe_url: &'a str,
    pub functional_user: bool,
    pub target_status_present: bool,
    pub conversation: Option<(i64, NaiveDateTime)>,
}

pub fn metadata(input: &Input<'_>) -> Option<Metadata> {
    if !ACTIONS.contains(&input.action) || !input.functional_user {
        return None;
    }
    if matches!(input.action, "mention" | "quote" | "favourite" | "reblog")
        && !input.target_status_present
    {
        return None;
    }
    let mut headers = application_mailer::autoreply_headers();
    headers.insert(
        "List-ID".to_owned(),
        format!(
            "<{}.{}.{}>",
            input.action, input.recipient_username, input.local_domain
        ),
    );
    headers.insert(
        "List-Unsubscribe-Post".to_owned(),
        "List-Unsubscribe=One-Click".to_owned(),
    );
    headers.insert(
        "List-Unsubscribe".to_owned(),
        format!("<{}>", input.unsubscribe_url),
    );
    if matches!(input.action, "mention" | "quote" | "favourite" | "reblog") {
        if let Some((id, created_at)) = input.conversation {
            let message_id = format!(
                "<conversation-{id}.{}@{}>",
                created_at.format("%Y-%m-%d"),
                input.local_domain
            );
            headers.insert("In-Reply-To".to_owned(), message_id.clone());
            headers.insert("References".to_owned(), message_id);
        }
    }
    Some(Metadata {
        to: application_mailer::email_address_with_name(
            input.recipient_email,
            input.recipient_username,
        ),
        subject: crate::app::serializers::web_notification_i18n::subject(
            input.locale,
            input.action,
            input.sender_acct,
        ),
        headers,
    })
}

pub fn status_text(status: &TextStatus<'_>, view_label: &str) -> String {
    let mut output = String::new();
    if !status.spoiler_text.is_empty() {
        output.push_str("> ");
        output.push_str(&crate::app::helpers::application_helper::word_wrap(
            status.spoiler_text,
            80,
            "\n> ",
        ));
        output.push_str("\n> ----\n>\n");
    }
    output.push_str("> ");
    output.push_str(&crate::app::helpers::application_helper::word_wrap(
        status.text,
        80,
        "\n> ",
    ));
    output.push('\n');
    if let Some(quoted_text) = status.quoted_text {
        output.push_str(">\n>> ");
        output.push_str(&crate::app::helpers::application_helper::word_wrap(
            quoted_text,
            80,
            "\n>> ",
        ));
        output.push('\n');
    }
    output.push_str(&format!("\n{view_label} {}\n", status.url));
    output
}

pub fn status_html(status: &HtmlStatus<'_>) -> String {
    let quote = status.quote.as_ref().map_or_else(String::new, |quote| {
        format!(
            "<table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"email-inner-card-table\" role=\"presentation\"><tr><td class=\"email-inner-nested-card-td\">{}</td></tr></table>",
            nested_status_html(quote)
        )
    });
    format!(
        "<table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"email-w-full\" role=\"presentation\"><tr><td class=\"email-status-header-img\"><img alt=\"\" width=\"48\" height=\"48\" src=\"{}\" /></td><td class=\"email-status-header-text\"><h2 class=\"email-status-header-name\">{}</h2><p class=\"email-status-header-handle\">@{}</p></td></tr></table><table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"email-w-full\" role=\"presentation\"><tr><td class=\"email-status-content\">{}{quote}<p class=\"email-status-footer\"><a href=\"{}\">{}</a></p></td></tr></table>",
        crate::vendor::action_view::escape_once_html(status.account_avatar_url),
        crate::vendor::action_view::escape_once_html(status.account_name),
        crate::vendor::action_view::escape_once_html(status.account_acct),
        status_content_html(status.spoiler_text, status.content_html, status.media),
        crate::vendor::action_view::escape_once_html(status.url),
        crate::vendor::action_view::escape_once_html(status.created_at),
    )
}

pub fn html(
    action: &str,
    translations: &Translations,
    context: &HtmlContext<'_>,
    status: Option<&HtmlStatus<'_>>,
    account: Option<&application_mailer::HtmlAccount<'_>>,
    action_url: &str,
) -> Option<String> {
    if !ACTIONS.contains(&action) {
        return None;
    }
    let requires_status = matches!(action, "mention" | "quote" | "favourite" | "reblog");
    if requires_status != status.is_some() || requires_status == account.is_some() {
        return None;
    }
    let title = translations.text(&["notification_mailer", action, "title"]);
    let subtitle = crate::vendor::i18n::interpolate(
        &translations.text(&["notification_mailer", action, "body"]),
        &[("name", context.sender_pretty_acct)],
    );
    let heading =
        application_mailer::heading_html(&title, Some(context.heading_image_url), Some(&subtitle));
    let button_label = match action {
        "mention" | "quote" => translations.text(&["notification_mailer", "mention", "action"]),
        "favourite" | "reblog" => translations.text(&["application_mailer", "view_status"]),
        "follow" => translations.text(&["application_mailer", "view_profile"]),
        "follow_request" => translations.text(&["notification_mailer", "follow_request", "action"]),
        _ => return None,
    };
    let content = if let Some(status) = status {
        format!(
            "<table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"email-w-full\" role=\"presentation\"><tr><td class=\"email-body-padding-td\"><table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"email-inner-card-table\" role=\"presentation\"><tr><td class=\"email-inner-card-td\">{}<table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"email-w-full\" role=\"presentation\"><tr><td class=\"email-padding-top-24\">{}</td></tr></table></td></tr></table></td></tr></table>",
            status_html(status),
            application_mailer::button_html(&button_label, action_url, true),
        )
    } else {
        let account = account?;
        format!(
            "<table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"email-w-full\" role=\"presentation\"><tr><td class=\"email-body-padding-td\"><table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"email-inner-card-table\" role=\"presentation\"><tr><td class=\"email-inner-card-td-without-padding\">{}<table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"email-w-full\" role=\"presentation\"><tr><td class=\"email-padding-24 email-padding-top-0\">{}</td></tr></table></td></tr></table></td></tr></table>",
            application_mailer::account_html(account),
            application_mailer::button_html(&button_label, action_url, true),
        )
    };
    let footer = application_mailer::default_footer_html(
        translations,
        context.root_url,
        context.footer_logo_url,
        context.site_hostname,
        context.preferences_url,
        Some(context.unsubscribe_url),
    );
    Some(application_mailer::html_layout(
        &application_mailer::HtmlLayout {
            locale: context.locale,
            root_url: context.root_url,
            logo_url: context.logo_url,
            site_hostname: context.site_hostname,
            heading: &heading,
            content: &content,
            footer: &footer,
        },
    ))
}

fn nested_status_html(status: &NestedHtmlStatus<'_>) -> String {
    format!(
        "<table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"email-w-full\" role=\"presentation\"><tr><td class=\"email-quote-header-img\"><img alt=\"\" width=\"34\" height=\"34\" src=\"{}\" /></td><td class=\"email-quote-header-text\"><h2 class=\"email-quote-header-name\">{}</h2><p class=\"email-quote-header-handle\">@{}</p></td></tr></table><table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"email-w-full\" role=\"presentation\"><tr><td class=\"email-status-content\">{}<p class=\"email-status-footer\"><a href=\"{}\">{}</a></p></td></tr></table>",
        crate::vendor::action_view::escape_once_html(status.account_avatar_url),
        crate::vendor::action_view::escape_once_html(status.account_name),
        crate::vendor::action_view::escape_once_html(status.account_acct),
        status_content_html(status.spoiler_text, status.content_html, status.media),
        crate::vendor::action_view::escape_once_html(status.url),
        crate::vendor::action_view::escape_once_html(status.created_at),
    )
}

fn status_content_html(spoiler_text: &str, content_html: &str, media: &[HtmlMedia<'_>]) -> String {
    let spoiler = if spoiler_text.is_empty() {
        String::new()
    } else {
        format!(
            "<p class=\"email-status-spoiler\">{}</p>",
            crate::vendor::action_view::escape_once_html(spoiler_text)
        )
    };
    let media = if media.is_empty() {
        String::new()
    } else {
        let items = media
            .iter()
            .map(|item| match item {
                HtmlMedia::Image { url, description } => format!(
                    "<img src=\"{}\" alt=\"{}\" />",
                    crate::vendor::action_view::escape_once_html(url),
                    crate::vendor::action_view::escape_once_html(description)
                ),
                HtmlMedia::Link { url } => format!(
                    "<a href=\"{}\">{}</a>",
                    crate::vendor::action_view::escape_once_html(url),
                    crate::vendor::action_view::escape_once_html(url)
                ),
            })
            .collect::<String>();
        format!("<p class=\"email-status-media\">{items}</p>")
    };
    format!(
        "<div class=\"auto-dir\">{spoiler}<div class=\"email-status-prose\">{content_html}</div>{media}</div>"
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextInput<'a> {
    pub action: &'a str,
    pub recipient_name: &'a str,
    pub sender_pretty_acct: &'a str,
    pub status: Option<&'a TextStatus<'a>>,
    pub action_url: Option<&'a str>,
    pub preferences_url: &'a str,
    pub unsubscribe_url: &'a str,
}

pub fn text(translations: &Translations, input: &TextInput<'_>) -> Option<String> {
    let TextInput {
        action,
        recipient_name,
        sender_pretty_acct,
        status,
        action_url,
        preferences_url,
        unsubscribe_url,
    } = *input;
    if !ACTIONS.contains(&action) {
        return None;
    }
    let requires_status = matches!(action, "mention" | "quote" | "favourite" | "reblog");
    if requires_status != status.is_some() || (!requires_status && action_url.is_none()) {
        return None;
    }
    let salutation = crate::vendor::i18n::interpolate(
        &translations.text(&["application_mailer", "salutation"]),
        &[("name", recipient_name)],
    );
    let body = crate::vendor::i18n::interpolate(
        &translations.text(&["notification_mailer", action, "body"]),
        &[("name", sender_pretty_acct)],
    );
    let view = translations.text(&["application_mailer", "view"]);
    let content = if let Some(status) = status {
        format!("{salutation}\n\n{body}\n\n{}\n", status_text(status, &view))
    } else {
        format!("{salutation}\n\n{body}\n\n{view} {}\n", action_url.unwrap())
    };
    let preferences_label = translations.text(&["application_mailer", "notification_preferences"]);
    Some(application_mailer::text_layout(
        &content,
        Some((&preferences_label, preferences_url)),
        Some(unsubscribe_url),
        translations,
    ))
}
