use super::application_mailer::{self, Metadata, Translations};
use crate::vendor::ruby_string::is_blank;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SoftwareUpdate<'a> {
    pub version: &'a str,
    pub release_notes: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrendingLink<'a> {
    pub title: &'a str,
    pub url: &'a str,
    pub language: &'a str,
    pub today: u64,
    pub yesterday: u64,
    pub score: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrendingTag<'a> {
    pub display_name: &'a str,
    pub today: u64,
    pub yesterday: u64,
    pub score: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrendingStatus<'a> {
    pub url: &'a str,
    pub language: &'a str,
    pub score: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Appeal<'a> {
    pub target: &'a str,
    pub action_taken_by: &'a str,
    pub date: &'a str,
    pub action: &'a str,
    pub text: &'a str,
    pub strike_url: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action<'a> {
    NewReport { id: i64 },
    NewAppeal { username: &'a str },
    NewPendingAccount { username: &'a str },
    NewPendingAccounts,
    NewTrends { any_present: bool },
    NewSoftwareUpdates,
    NewCriticalSoftwareUpdates,
    EndOfSupportThreeMonthsWarning,
    EndOfSupportTwoWeeksWarning,
    EndOfSupportOutOfSupportWarning,
    AutoCloseRegistrations,
    NewModerationSuggestions,
}

impl Action<'_> {
    fn name(&self) -> &'static str {
        match self {
            Self::NewReport { .. } => "new_report",
            Self::NewAppeal { .. } => "new_appeal",
            Self::NewPendingAccount { .. } => "new_pending_account",
            Self::NewPendingAccounts => "new_pending_accounts",
            Self::NewTrends { .. } => "new_trends",
            Self::NewSoftwareUpdates => "new_software_updates",
            Self::NewCriticalSoftwareUpdates => "new_critical_software_updates",
            Self::EndOfSupportThreeMonthsWarning => "end_of_support_three_months_warning",
            Self::EndOfSupportTwoWeeksWarning => "end_of_support_two_weeks_warning",
            Self::EndOfSupportOutOfSupportWarning => "end_of_support_out_of_support_warning",
            Self::AutoCloseRegistrations => "auto_close_registrations",
            Self::NewModerationSuggestions => "new_moderation_suggestions",
        }
    }
}

pub fn metadata(
    action: Action<'_>,
    translations: &Translations,
    recipient_email: &str,
    local_domain: &str,
) -> Option<Metadata> {
    if matches!(action, Action::NewTrends { any_present: false }) {
        return None;
    }
    let template = translations.text(&["admin_mailer", action.name(), "subject"]);
    let id;
    let branch;
    let replacements = match &action {
        Action::NewReport { id: value } => {
            id = value.to_string();
            vec![("instance", local_domain), ("id", id.as_str())]
        }
        Action::NewAppeal { username } | Action::NewPendingAccount { username } => {
            vec![("instance", local_domain), ("username", *username)]
        }
        Action::EndOfSupportThreeMonthsWarning
        | Action::EndOfSupportTwoWeeksWarning
        | Action::EndOfSupportOutOfSupportWarning => {
            branch = crate::models::software_deprecation::SoftwareDeprecation::current_branch(
                &crate::support::version::to_s("", ""),
            );
            vec![("instance", local_domain), ("branch", branch.as_str())]
        }
        _ => vec![("instance", local_domain)],
    };
    let mut headers = application_mailer::autoreply_headers();
    if matches!(
        action,
        Action::NewCriticalSoftwareUpdates | Action::EndOfSupportOutOfSupportWarning
    ) {
        headers.insert("Importance".to_owned(), "high".to_owned());
        headers.insert("Priority".to_owned(), "urgent".to_owned());
        headers.insert("X-Priority".to_owned(), "1".to_owned());
    }
    Some(Metadata {
        to: recipient_email.to_owned(),
        subject: crate::vendor::i18n::interpolate(&template, &replacements),
        headers,
    })
}

pub fn auto_close_registrations_text(
    translations: &Translations,
    recipient_name: &str,
    local_domain: &str,
    routes: &crate::config::Routes,
) -> String {
    let body = crate::vendor::i18n::interpolate(
        &translations.text(&["admin_mailer", "auto_close_registrations", "body"]),
        &[("instance", local_domain)],
    );
    admin_layout(
        translations,
        recipient_name,
        &format!(
            "{body}\n\n{} {}\n",
            translations.text(&["application_mailer", "view"]),
            routes.admin_settings_registrations_url()
        ),
    )
}

/// `new_moderation_suggestions.text.erb`.
pub fn moderation_suggestions_text(
    translations: &Translations,
    recipient_name: &str,
    suggestions_url: &str,
) -> String {
    admin_layout(
        translations,
        recipient_name,
        &format!(
            "{}\n\n{} {suggestions_url}\n",
            translations.text(&["admin_mailer", "new_moderation_suggestions", "body"]),
            translations.text(&["application_mailer", "view"]),
        ),
    )
}

pub fn software_updates_text(
    critical: bool,
    translations: &Translations,
    recipient_name: &str,
    updates: &[SoftwareUpdate<'_>],
    routes: &crate::config::Routes,
) -> String {
    let action = if critical {
        "new_critical_software_updates"
    } else {
        "new_software_updates"
    };
    let mut content = translations.text(&["admin_mailer", action, "body"]);
    content.push_str("\n\n");
    for update in updates {
        content.push_str(&format!(
            "- Mastodon {}: {}\n",
            update.version, update.release_notes
        ));
    }
    content.push_str(&format!(
        "\n{} {}\n",
        translations.text(&["application_mailer", "view"]),
        routes.admin_software_updates_url()
    ));
    admin_layout(translations, recipient_name, &content)
}

pub fn end_of_support_text(
    action: &str,
    translations: &Translations,
    recipient_name: &str,
    updates: &[SoftwareUpdate<'_>],
    routes: &crate::config::Routes,
) -> String {
    let mut content = translations.text(&["admin_mailer", action, "body"]);
    content.push_str("\n\n");
    for update in updates {
        content.push_str(&format!(
            "- Mastodon {}: {}\n",
            update.version, update.release_notes
        ));
    }
    content.push_str(&format!(
        "\n{} {}\n",
        translations.text(&["application_mailer", "view"]),
        routes.admin_software_updates_url()
    ));
    admin_layout(translations, recipient_name, &content)
}

pub fn report_text(
    local: bool,
    translations: &Translations,
    recipient_name: &str,
    target: &str,
    reporter: &str,
    report_url: &str,
) -> String {
    let key = if local { "body" } else { "body_remote" };
    let replacements = if local {
        [("target", target), ("reporter", reporter)]
    } else {
        [("target", target), ("domain", reporter)]
    };
    let body = crate::vendor::i18n::interpolate(
        &translations.text(&["admin_mailer", "new_report", key]),
        &replacements,
    );
    admin_layout(
        translations,
        recipient_name,
        &format!(
            "{body}\n\n{} {report_url}\n",
            translations.text(&["application_mailer", "view"])
        ),
    )
}

pub fn appeal_text(
    translations: &Translations,
    recipient_name: &str,
    appeal: &Appeal<'_>,
) -> String {
    let body = crate::vendor::i18n::interpolate(
        &translations.text(&["admin_mailer", "new_appeal", "body"]),
        &[
            ("target", appeal.target),
            ("action_taken_by", appeal.action_taken_by),
            ("date", appeal.date),
            ("type", appeal.action),
        ],
    );
    let wrapped = crate::app::helpers::application_helper::word_wrap(appeal.text, 80, "\n> ");
    admin_layout(
        translations,
        recipient_name,
        &format!(
            "{body}\n\n> {wrapped}\n\n{}\n\n{} {}\n",
            translations.text(&["admin_mailer", "new_appeal", "next_steps"]),
            translations.text(&["application_mailer", "view"]),
            appeal.strike_url
        ),
    )
}

pub fn pending_account_text(
    translations: &Translations,
    recipient_name: &str,
    email: &str,
    username: &str,
    sign_up_ip: &str,
    invite_text: Option<&str>,
    account_url: &str,
) -> String {
    let mut content = format!(
        "{}\n\n{email} (@{username})\n{sign_up_ip}\n",
        translations.text(&["admin_mailer", "new_pending_account", "body"])
    );
    if let Some(invite_text) = invite_text.filter(|text| !is_blank(text)) {
        content.push_str(&format!(
            "\n{}\n",
            crate::app::helpers::application_helper::quote_wrap(invite_text, 80, "\n")
        ));
    }
    content.push_str(&format!(
        "\n{} {account_url}\n",
        translations.text(&["application_mailer", "view"])
    ));
    admin_layout(translations, recipient_name, &content)
}

/// An account of `new_pending_accounts`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingAccount<'a> {
    pub email: &'a str,
    pub username: &'a str,
    pub sign_up_ip: &'a str,
    pub invite_text: Option<&'a str>,
    pub account_url: &'a str,
}

/// `new_pending_accounts.text.erb`: the ERB trims the lines holding only `<% %>` tags, and the
/// indentation applies to the first line of each output only.
pub fn pending_accounts_text(
    translations: &Translations,
    recipient_name: &str,
    local_domain: &str,
    accounts: &[PendingAccount<'_>],
) -> String {
    let mut content = format!(
        "{}\n\n",
        crate::vendor::i18n::interpolate(
            &translations.text(&["admin_mailer", "new_pending_accounts", "body"]),
            &[("instance", local_domain)],
        )
    );
    for account in accounts {
        content.push_str(&format!(
            "- {} (@{})\n  {}\n",
            account.email, account.username, account.sign_up_ip
        ));
        if let Some(invite_text) = account.invite_text.filter(|text| !is_blank(text)) {
            content.push_str(&format!(
                "\n  {}\n",
                crate::app::helpers::application_helper::quote_wrap(invite_text, 80, "\n")
            ));
        }
        content.push_str(&format!(
            "  {} {}\n\n",
            translations.text(&["application_mailer", "view"]),
            account.account_url
        ));
    }
    admin_layout(translations, recipient_name, &content)
}

pub fn trends_text(
    translations: &Translations,
    recipient_name: &str,
    links: &[TrendingLink<'_>],
    tags: &[TrendingTag<'_>],
    statuses: &[TrendingStatus<'_>],
    routes: &crate::config::Routes,
) -> Option<String> {
    if links.is_empty() && tags.is_empty() && statuses.is_empty() {
        return None;
    }
    let mut content = format!(
        "{}\n\n",
        translations.text(&["admin_mailer", "new_trends", "body"])
    );
    if !links.is_empty() {
        content.push_str(&format!(
            "{}\n\n",
            translations.text(&["admin_mailer", "new_trends", "new_trending_links", "title",])
        ));
        for link in links {
            let count = link.today.to_string();
            let yesterday = link.yesterday.to_string();
            let usage = crate::vendor::i18n::interpolate(
                &translations.plural_text(
                    &["admin", "trends", "links", "usage_comparison"],
                    i64::try_from(link.today).unwrap_or(i64::MAX),
                ),
                &[("count", &count), ("yesterday", &yesterday)],
            );
            let score = crate::vendor::i18n::interpolate(
                &translations.text(&["admin", "trends", "tags", "current_score"]),
                &[("score", link.score)],
            );
            content.push_str(&format!(
                "- {} · {}\n  {} · {usage} · {score}\n",
                link.title, link.url, link.language
            ));
        }
        content.push_str(&format!(
            "\n{} {}\n\n",
            translations.text(&["application_mailer", "view"]),
            routes.admin_trends_links_url()
        ));
    }
    if !tags.is_empty() {
        content.push_str(&format!(
            "{}\n\n",
            translations.text(&["admin_mailer", "new_trends", "new_trending_tags", "title",])
        ));
        for tag in tags {
            let count = tag.today.to_string();
            let yesterday = tag.yesterday.to_string();
            let usage = crate::vendor::i18n::interpolate(
                &translations.plural_text(
                    &["admin", "trends", "tags", "usage_comparison"],
                    i64::try_from(tag.today).unwrap_or(i64::MAX),
                ),
                &[("count", &count), ("yesterday", &yesterday)],
            );
            let score = crate::vendor::i18n::interpolate(
                &translations.text(&["admin", "trends", "tags", "current_score"]),
                &[("score", tag.score)],
            );
            content.push_str(&format!("- #{}\n  {usage} · {score}\n", tag.display_name));
        }
        content.push_str(&format!(
            "\n{} {}\n\n",
            translations.text(&["application_mailer", "view"]),
            routes.admin_trends_tags_pending_review_url()
        ));
    }
    if !statuses.is_empty() {
        content.push_str(&format!(
            "{}\n\n",
            translations.text(&[
                "admin_mailer",
                "new_trends",
                "new_trending_statuses",
                "title",
            ])
        ));
        for status in statuses {
            let score = crate::vendor::i18n::interpolate(
                &translations.text(&["admin", "trends", "tags", "current_score"]),
                &[("score", status.score)],
            );
            content.push_str(&format!(
                "- {}\n  {} · {score}\n",
                status.url, status.language
            ));
        }
        content.push_str(&format!(
            "\n{} {}\n\n",
            translations.text(&["application_mailer", "view"]),
            routes.admin_trends_statuses_url()
        ));
    }
    Some(admin_layout(translations, recipient_name, &content))
}

fn admin_layout(translations: &Translations, recipient_name: &str, content: &str) -> String {
    let salutation = crate::vendor::i18n::interpolate(
        &translations.text(&["application_mailer", "salutation"]),
        &[("name", recipient_name)],
    );
    format!("{salutation}\n\n{content}\n")
}
