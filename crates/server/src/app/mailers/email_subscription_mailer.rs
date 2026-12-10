use super::application_mailer::{self, Metadata, Translations};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action<'a> {
    Confirmation,
    Notification {
        status_count: usize,
        first_status_text: &'a str,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub metadata: Metadata,
    pub use_bulk_delivery: bool,
    pub skip_preferences_link: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HtmlContext<'a> {
    pub locale: &'a str,
    pub root_url: &'a str,
    pub logo_url: &'a str,
    pub site_hostname: &'a str,
    pub account_username: &'a str,
    pub account_display_name: &'a str,
    pub account_avatar_url: &'a str,
    pub unsubscribe_url: &'a str,
    pub privacy_policy_url: &'a str,
    pub available_sign_up_url: &'a str,
    pub email_footer_text: Option<&'a str>,
}

pub fn metadata(
    action: Action<'_>,
    translations: &Translations,
    email: &str,
    account_username: &str,
    account_display_name: &str,
    local_domain: &str,
    unsubscribe_url: &str,
) -> Plan {
    let subject = match action {
        Action::Confirmation => {
            translations.text(&["email_subscription_mailer", "confirmation", "subject"])
        }
        Action::Notification {
            status_count,
            first_status_text,
        } => {
            let kind = if status_count == 1 {
                "singular"
            } else {
                "plural"
            };
            let template =
                translations.text(&["email_subscription_mailer", "notification", "subject", kind]);
            let excerpt = truncate(first_status_text, 17);
            crate::vendor::i18n::interpolate(
                &template,
                &[("name", account_display_name), ("excerpt", &excerpt)],
            )
        }
    };
    let use_bulk_delivery = !matches!(action, Action::Confirmation);
    let mut headers = application_mailer::autoreply_headers();
    headers.insert(
        "List-ID".to_owned(),
        format!("<{account_username}.{local_domain}>"),
    );
    headers.insert(
        "List-Unsubscribe-Post".to_owned(),
        "List-Unsubscribe=One-Click".to_owned(),
    );
    headers.insert(
        "List-Unsubscribe".to_owned(),
        format!("<{unsubscribe_url}>"),
    );
    Plan {
        metadata: Metadata {
            to: email.to_owned(),
            subject,
            headers,
        },
        use_bulk_delivery,
        skip_preferences_link: true,
    }
}

pub fn truncate(value: &str, length: usize) -> String {
    let count = value.chars().count();
    if count <= length {
        return value.to_owned();
    }
    if length < 3 {
        return ".".repeat(length);
    }
    value.chars().take(length - 3).collect::<String>() + "..."
}

pub fn confirmation_text(
    translations: &Translations,
    account_username: &str,
    account_display_name: &str,
    local_domain: &str,
    confirmation_url: &str,
    unsubscribe_url: &str,
) -> String {
    let name = if account_display_name.is_empty() {
        account_username
    } else {
        account_display_name
    };
    let acct = format!("{account_username}@{local_domain}");
    let title = crate::vendor::i18n::interpolate(
        &translations.text(&["email_subscription_mailer", "confirmation", "title"]),
        &[("name", name)],
    );
    let instructions = crate::vendor::i18n::interpolate(
        &translations.text(&[
            "email_subscription_mailer",
            "confirmation",
            "instructions_to_confirm",
        ]),
        &[("name", name), ("acct", &acct)],
    );
    let ignore = translations.text(&[
        "email_subscription_mailer",
        "confirmation",
        "instructions_to_ignore",
    ]);
    let content =
        format!("{title}\n\n===\n\n{instructions}\n\n=> {confirmation_url}\n\n{ignore}\n");
    application_mailer::text_layout(&content, None, Some(unsubscribe_url), translations)
}

pub fn notification_text(
    translations: &Translations,
    account_username: &str,
    account_display_name: &str,
    statuses: &[super::notification_mailer::TextStatus<'_>],
    unsubscribe_url: &str,
) -> String {
    let name = if account_display_name.is_empty() {
        account_username
    } else {
        account_display_name
    };
    let kind = if statuses.len() == 1 {
        "singular"
    } else {
        "plural"
    };
    let excerpt = truncate(statuses.first().map_or("", |status| status.text), 17);
    let title = crate::vendor::i18n::interpolate(
        &translations.text(&["email_subscription_mailer", "notification", "title", kind]),
        &[("name", name), ("excerpt", &excerpt)],
    );
    let view = translations.text(&["application_mailer", "view"]);
    let mut content = format!("{title}\n\n===\n\n");
    for status in statuses {
        content.push_str(&super::notification_mailer::status_text(status, &view));
        content.push('\n');
    }
    application_mailer::text_layout(&content, None, Some(unsubscribe_url), translations)
}

pub fn confirmation_html(
    translations: &Translations,
    context: &HtmlContext<'_>,
    confirmation_url: &str,
) -> String {
    let name = account_name(context);
    let acct = format!("{}@{}", context.account_username, context.site_hostname);
    let title = crate::vendor::i18n::interpolate(
        &translations.text(&["email_subscription_mailer", "confirmation", "title"]),
        &[("name", name)],
    );
    let instructions = crate::vendor::i18n::interpolate(
        &translations.text(&[
            "email_subscription_mailer",
            "confirmation",
            "instructions_to_confirm",
        ]),
        &[("name", name), ("acct", &acct)],
    );
    let action = translations.text(&["email_subscription_mailer", "confirmation", "action"]);
    let ignore = translations.text(&[
        "email_subscription_mailer",
        "confirmation",
        "instructions_to_ignore",
    ]);
    let heading = application_mailer::heading_html(&title, Some(context.account_avatar_url), None);
    let content = format!(
        "<table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"email-w-full\" role=\"presentation\"><tr><td class=\"email-body-padding-td\"><table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"email-inner-card-table\" role=\"presentation\"><tr><td class=\"email-inner-card-td email-prose\"><p>{}</p>{}<p>{}</p></td></tr></table></td></tr></table>",
        crate::vendor::action_view::escape_once_html(&instructions),
        application_mailer::button_html(&action, confirmation_url, true),
        crate::vendor::action_view::escape_once_html(&ignore),
    );
    let footer = footer_html(translations, context);
    application_mailer::html_layout(&application_mailer::HtmlLayout {
        locale: context.locale,
        root_url: context.root_url,
        logo_url: context.logo_url,
        site_hostname: context.site_hostname,
        heading: &heading,
        content: &content,
        footer: &footer,
    })
}

pub fn notification_html(
    translations: &Translations,
    context: &HtmlContext<'_>,
    statuses: &[super::notification_mailer::HtmlStatus<'_>],
) -> String {
    let mut content = String::new();
    for status in statuses {
        content.push_str("<table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"email-w-full\" role=\"presentation\"><tr><td class=\"email-body-padding-td\"><table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"email-inner-card-table\" role=\"presentation\"><tr><td class=\"email-inner-card-td\">");
        content.push_str(&super::notification_mailer::status_html(status));
        content.push_str("</td></tr></table></td></tr></table>");
    }
    let kind = if statuses.len() == 1 { "one" } else { "other" };
    let interact = translations.text(&[
        "email_subscription_mailer",
        "notification",
        "interact_with_this_post",
        kind,
    ]);
    let create_account = translations.text(&[
        "email_subscription_mailer",
        "notification",
        "create_account",
    ]);
    content.push_str(&format!(
        "<table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"email-w-full\" role=\"presentation\"><tr><td class=\"email-body-padding-td\"><table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"email-w-full email-checklist-wrapper-table\" role=\"presentation\"><tr><td class=\"email-checklist-wrapper-td\"><table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"email-w-full email-banner-table\" role=\"presentation\"><tr><td class=\"email-banner-td\"><table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"email-w-full\" role=\"presentation\"><tr><td class=\"email-banner-text-td\"><p>{}</p>{}</td></tr></table></td></tr></table></td></tr></table></td></tr></table>",
        crate::vendor::action_view::escape_once_html(&interact),
        application_mailer::button_html(&create_account, context.available_sign_up_url, false),
    ));
    let footer = footer_html(translations, context);
    application_mailer::html_layout(&application_mailer::HtmlLayout {
        locale: context.locale,
        root_url: context.root_url,
        logo_url: context.logo_url,
        site_hostname: context.site_hostname,
        heading: "",
        content: &content,
        footer: &footer,
    })
}

fn account_name<'a>(context: &'a HtmlContext<'_>) -> &'a str {
    if context.account_display_name.is_empty() {
        context.account_username
    } else {
        context.account_display_name
    }
}

fn footer_html(translations: &Translations, context: &HtmlContext<'_>) -> String {
    let name = crate::vendor::action_view::escape_once_html(account_name(context));
    let unsubscribe_url = crate::vendor::action_view::escape_once_html(context.unsubscribe_url);
    let privacy_policy_path =
        crate::vendor::action_view::escape_once_html(context.privacy_policy_url);
    let domain = crate::vendor::action_view::escape_once_html(context.site_hostname);
    let reason = crate::vendor::i18n::interpolate(
        &translations.text(&[
            "email_subscription_mailer",
            "notification",
            "footer",
            "reason_for_email_html",
        ]),
        &[("name", &name), ("unsubscribe_path", &unsubscribe_url)],
    );
    let privacy = crate::vendor::i18n::interpolate(
        &translations.text(&[
            "email_subscription_mailer",
            "notification",
            "footer",
            "privacy_html",
        ]),
        &[
            ("domain", &domain),
            ("privacy_policy_path", &privacy_policy_path),
        ],
    );
    let extra = context.email_footer_text.map_or_else(String::new, |text| {
        format!(
            "<p class=\"email-footer-p\">{}</p>",
            crate::vendor::action_view::escape_once_html(text)
        )
    });
    format!(
        "<p class=\"email-footer-p\">{reason}</p><p class=\"email-footer-p\">{privacy}</p>{extra}"
    )
}
