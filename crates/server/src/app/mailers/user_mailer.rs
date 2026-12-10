use super::application_mailer::{self, Metadata, Translations};
use crate::vendor::ruby_string::is_blank;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Input<'a> {
    pub action: &'a str,
    pub email: &'a str,
    pub unconfirmed_email: Option<&'a str>,
    pub pending_reconfirmation: bool,
    pub local_domain: &'a str,
    pub date: Option<&'a str>,
    pub warning_action: Option<&'a str>,
    pub account_address: Option<&'a str>,
    /// The mail's own `reply_to:`, which replaces the configured default (`sign_in_token` passes
    /// `Setting.site_contact_email`; a blank one sends no `Reply-To` at all).
    pub reply_to: Option<&'a str>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub metadata: Metadata,
    pub use_bulk_delivery: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextInput<'a> {
    pub action: &'a str,
    pub local_domain: &'a str,
    pub approved: bool,
    pub remote_ip: Option<&'a str>,
    pub user_agent: Option<&'a str>,
    pub timestamp: Option<&'a str>,
    /// `sign_in_token`'s code, `@resource.sign_in_token`.
    pub sign_in_token: Option<&'a str>,
    pub new_email: Option<&'a str>,
    pub links: &'a [&'a str],
    pub preferences_url: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WarningTextInput<'a> {
    pub action: &'a str,
    pub local_domain: &'a str,
    pub moderator_text: &'a str,
    pub report_category: Option<&'a str>,
    pub rules: &'a [&'a str],
    pub statuses: &'a [super::notification_mailer::TextStatus<'a>],
    pub appeal_url: &'a str,
    pub preferences_url: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WelcomeSuggestion<'a> {
    pub name: &'a str,
    pub acct: &'a str,
    pub url: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WelcomeTag<'a> {
    pub display_name: &'a str,
    pub recent_usage: &'a str,
    pub url: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HtmlInput<'a> {
    pub action: &'a str,
    pub locale: &'a str,
    pub root_url: &'a str,
    pub logo_url: &'a str,
    pub footer_logo_url: &'a str,
    pub site_hostname: &'a str,
    pub heading_image_url: &'a str,
    pub preferences_url: &'a str,
    pub account_settings_url: &'a str,
    pub approved: bool,
    pub remote_ip: Option<&'a str>,
    pub user_agent: Option<&'a str>,
    pub timestamp: Option<&'a str>,
    pub sign_in_token: Option<&'a str>,
    pub new_email: Option<&'a str>,
    pub webauthn_credential_nickname: Option<&'a str>,
    pub links: &'a [&'a str],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoticeHtmlInput<'a> {
    pub action: &'a str,
    pub locale: &'a str,
    pub root_url: &'a str,
    pub logo_url: &'a str,
    pub footer_logo_url: &'a str,
    pub site_hostname: &'a str,
    pub heading_image_url: &'a str,
    pub preferences_url: &'a str,
    pub action_url: Option<&'a str>,
    pub content_html: Option<&'a str>,
    pub appeal_date: Option<&'a str>,
    pub strike_date: Option<&'a str>,
    pub effective_date: Option<&'a str>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WarningHtmlInput<'a> {
    pub locale: &'a str,
    pub root_url: &'a str,
    pub logo_url: &'a str,
    pub footer_logo_url: &'a str,
    pub site_hostname: &'a str,
    pub heading_image_url: &'a str,
    pub preferences_url: &'a str,
    pub action: &'a str,
    pub moderator_html: &'a str,
    pub report_category: Option<&'a str>,
    pub rules: &'a [&'a str],
    pub statuses: &'a [super::notification_mailer::HtmlStatus<'a>],
    pub appeal_url: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WelcomeHtmlSuggestion<'a> {
    pub name: &'a str,
    pub acct: &'a str,
    pub avatar_url: &'a str,
    pub url: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WelcomeHtmlTag<'a> {
    pub display_name: &'a str,
    pub recent_usage: &'a str,
    pub recent_user_avatar_urls: &'a [&'a str],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WelcomeHtmlAssets<'a> {
    pub checkbox_on: &'a str,
    pub checkbox_off: &'a str,
    pub edit_profile_step_on: &'a str,
    pub edit_profile_step_off: &'a str,
    pub follow_step_on: &'a str,
    pub follow_step_off: &'a str,
    pub post_step_on: &'a str,
    pub post_step_off: &'a str,
    pub apps_step_off: &'a str,
    pub app_store: &'a str,
    pub google_play: &'a str,
    pub feature_control: &'a str,
    pub feature_audience: &'a str,
    pub feature_moderation: &'a str,
    pub feature_creativity: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WelcomeHtmlInput<'a> {
    pub locale: &'a str,
    pub root_url: &'a str,
    pub logo_url: &'a str,
    pub footer_logo_url: &'a str,
    pub site_hostname: &'a str,
    pub preferences_url: &'a str,
    pub username: &'a str,
    pub instance_description: &'a str,
    pub instance_thumbnail_url: &'a str,
    pub sign_in_url: &'a str,
    pub has_account_fields: bool,
    pub has_active_relationships: bool,
    pub has_statuses: bool,
    pub profile_url: &'a str,
    pub follows_url: &'a str,
    pub post_url: &'a str,
    pub suggestions_url: &'a str,
    pub tags_url: &'a str,
    pub app_store_url_ios: &'a str,
    pub app_store_url_android: &'a str,
    pub assets: WelcomeHtmlAssets<'a>,
    pub suggestions: &'a [WelcomeHtmlSuggestion<'a>],
    pub tags: &'a [WelcomeHtmlTag<'a>],
}

pub fn metadata(input: &Input<'_>, translations: &Translations) -> Option<Plan> {
    let path = match input.action {
        "confirmation_instructions" if input.pending_reconfirmation => {
            vec!["devise", "mailer", "reconfirmation_instructions", "subject"]
        }
        "confirmation_instructions" => {
            vec!["devise", "mailer", "confirmation_instructions", "subject"]
        }
        "reset_password_instructions"
        | "password_change"
        | "email_changed"
        | "two_factor_enabled"
        | "two_factor_disabled"
        | "two_factor_recovery_codes_changed"
        | "webauthn_enabled"
        | "webauthn_disabled" => vec!["devise", "mailer", input.action, "subject"],
        "webauthn_credential_added" => vec![
            "devise",
            "mailer",
            "webauthn_credential",
            "added",
            "subject",
        ],
        "webauthn_credential_deleted" => vec![
            "devise",
            "mailer",
            "webauthn_credential",
            "deleted",
            "subject",
        ],
        "warning" => vec!["user_mailer", "warning", "subject", input.warning_action?],
        action => vec!["user_mailer", action, "subject"],
    };
    let mut subject = translations.text(&path);
    let mut headers = std::collections::BTreeMap::new();
    if let Some(reply_to) = input.reply_to {
        headers.insert("Reply-To".to_owned(), reply_to.to_owned());
    }
    let mut replacements = vec![("instance", input.local_domain)];
    if let Some(date) = input.date {
        replacements.push(("date", date));
    }
    if let Some(address) = input.account_address {
        replacements.push(("acct", address));
    }
    subject = crate::vendor::i18n::interpolate(&subject, &replacements);
    let to = if input.action == "confirmation_instructions" {
        input
            .unconfirmed_email
            .filter(|email| !is_blank(email))
            .unwrap_or(input.email)
    } else {
        input.email
    };
    Some(Plan {
        metadata: Metadata {
            to: to.to_owned(),
            subject,
            headers,
        },
        use_bulk_delivery: matches!(
            input.action,
            "announcement_published" | "terms_of_service_changed"
        ),
    })
}

pub fn text(input: &TextInput<'_>, translations: &Translations) -> Option<String> {
    let content = match input.action {
        "confirmation_instructions" => confirmation_text(input, translations)?,
        "reconfirmation_instructions" => reconfirmation_text(input, translations)?,
        "reset_password_instructions" => reset_password_text(input, translations)?,
        "password_change" => password_change_text(translations),
        "email_changed" => email_changed_text(input.new_email?, translations),
        "suspicious_sign_in" | "failed_2fa" => sign_in_text(input, translations)?,
        "sign_in_token" => sign_in_token_text(input, translations)?,
        action => simple_security_text(action, input.links.first().copied()?, translations)?,
    };
    let preferences = translations.text(&["application_mailer", "notification_preferences"]);
    Some(application_mailer::text_layout(
        &content,
        Some((&preferences, input.preferences_url)),
        None,
        translations,
    ))
}

pub fn html(input: &HtmlInput<'_>, translations: &Translations) -> Option<String> {
    let (title, subtitle, body) = match input.action {
        "confirmation_instructions" => confirmation_html(input, translations)?,
        "reconfirmation_instructions" => reconfirmation_html(input, translations)?,
        "reset_password_instructions" => reset_password_html(input, translations)?,
        "password_change" => password_change_html(input, translations),
        "email_changed" => email_changed_html(input, translations)?,
        "suspicious_sign_in" | "failed_2fa" | "sign_in_token" => sign_in_html(input, translations)?,
        action => security_html(action, input, translations)?,
    };
    let heading = application_mailer::heading_html(
        &title,
        Some(input.heading_image_url),
        subtitle.as_deref(),
    );
    let footer = application_mailer::default_footer_html(
        translations,
        input.root_url,
        input.footer_logo_url,
        input.site_hostname,
        input.preferences_url,
        None,
    );
    Some(application_mailer::html_layout(
        &application_mailer::HtmlLayout {
            locale: input.locale,
            root_url: input.root_url,
            logo_url: input.logo_url,
            site_hostname: input.site_hostname,
            heading: &heading,
            content: &body,
            footer: &footer,
        },
    ))
}

pub fn notice_html(input: &NoticeHtmlInput<'_>, translations: &Translations) -> Option<String> {
    let (title, subtitle, content) = match input.action {
        "announcement_published" => {
            let title = crate::vendor::i18n::interpolate(
                &translations.text(&["user_mailer", input.action, "title"]),
                &[("domain", input.site_hostname)],
            );
            let description = crate::vendor::i18n::interpolate(
                &translations.text(&["user_mailer", input.action, "description"]),
                &[("domain", input.site_hostname)],
            );
            (
                title,
                None,
                format!(
                    "<p>{}</p>{}",
                    crate::vendor::action_view::escape_once_html(&description),
                    input.content_html?
                ),
            )
        }
        "appeal_approved" | "appeal_rejected" => {
            let title = translations.text(&["user_mailer", input.action, "title"]);
            let subtitle = translations.text(&["user_mailer", input.action, "subtitle"]);
            let explanation = crate::vendor::i18n::interpolate(
                &translations.text(&["user_mailer", input.action, "explanation"]),
                &[
                    ("appeal_date", input.appeal_date?),
                    ("strike_date", input.strike_date?),
                ],
            );
            let action = translations.text(&["user_mailer", "appeal_approved", "action"]);
            (
                title,
                Some(subtitle),
                format!(
                    "<p>{}</p>{}",
                    crate::vendor::action_view::escape_once_html(&explanation),
                    application_mailer::button_html(&action, input.action_url?, true),
                ),
            )
        }
        "backup_ready" => {
            let title = translations.text(&["user_mailer", input.action, "title"]);
            let subtitle = translations.text(&["user_mailer", input.action, "explanation"]);
            let extra = translations.text(&["user_mailer", input.action, "extra"]);
            let action = translations.text(&["exports", "archive_takeout", "download"]);
            (
                title,
                Some(subtitle),
                format!(
                    "<p>{}</p>{}",
                    crate::vendor::action_view::escape_once_html(&extra),
                    application_mailer::button_html(&action, input.action_url?, true),
                ),
            )
        }
        "terms_of_service_changed" => {
            let title = translations.text(&["user_mailer", input.action, "title"]);
            let subtitle = crate::vendor::i18n::interpolate(
                &translations.text(&["user_mailer", input.action, "subtitle"]),
                &[("domain", input.site_hostname)],
            );
            let path = crate::vendor::action_view::escape_once_html(input.action_url?);
            let domain = crate::vendor::action_view::escape_once_html(input.site_hostname);
            let date = crate::vendor::action_view::escape_once_html(input.effective_date?);
            let description = crate::vendor::i18n::interpolate(
                &translations.text(&["user_mailer", input.action, "description_html"]),
                &[("path", &path), ("domain", &domain), ("date", &date)],
            );
            let changelog = translations.text(&["user_mailer", input.action, "changelog"]);
            let agreement = crate::vendor::i18n::interpolate(
                &translations.text(&["user_mailer", input.action, "agreement"]),
                &[("domain", input.site_hostname)],
            );
            let sign_off = crate::vendor::i18n::interpolate(
                &translations.text(&["user_mailer", input.action, "sign_off"]),
                &[("domain", input.site_hostname)],
            );
            (
                title,
                Some(subtitle),
                format!(
                    "<p>{description}</p><p><strong>{}</strong></p>{}<p>{}</p><p>{}</p>",
                    crate::vendor::action_view::escape_once_html(&changelog),
                    input.content_html?,
                    crate::vendor::action_view::escape_once_html(&agreement),
                    crate::vendor::action_view::escape_once_html(&sign_off),
                ),
            )
        }
        _ => return None,
    };
    let heading = application_mailer::heading_html(
        &title,
        Some(input.heading_image_url),
        subtitle.as_deref(),
    );
    let body = inner_card_html(&content);
    let footer = application_mailer::default_footer_html(
        translations,
        input.root_url,
        input.footer_logo_url,
        input.site_hostname,
        input.preferences_url,
        None,
    );
    Some(application_mailer::html_layout(
        &application_mailer::HtmlLayout {
            locale: input.locale,
            root_url: input.root_url,
            logo_url: input.logo_url,
            site_hostname: input.site_hostname,
            heading: &heading,
            content: &body,
            footer: &footer,
        },
    ))
}

pub fn warning_html(input: &WarningHtmlInput<'_>, translations: &Translations) -> String {
    let title = translations.text(&["user_mailer", "warning", "title", input.action]);
    let heading = application_mailer::heading_html(&title, Some(input.heading_image_url), None);
    let mut top = String::new();
    if input.action != "none" {
        let explanation = crate::vendor::i18n::interpolate(
            &translations.text(&["user_mailer", "warning", "explanation", input.action]),
            &[("instance", input.site_hostname)],
        );
        top.push_str(&format!(
            "<p>{}</p>",
            crate::vendor::action_view::escape_once_html(&explanation)
        ));
    }
    if !input.moderator_html.is_empty() {
        top.push_str(input.moderator_html);
    }
    if let Some(category) = input.report_category {
        top.push_str(&format!(
            "<p><strong>{}</strong> {}</p>",
            crate::vendor::action_view::escape_once_html(&translations.text(&[
                "user_mailer",
                "warning",
                "reason",
            ])),
            crate::vendor::action_view::escape_once_html(&translations.text(&[
                "user_mailer",
                "warning",
                "categories",
                category,
            ])),
        ));
        if category == "violation" && !input.rules.is_empty() {
            top.push_str("<ul class=\"rules-list\">");
            for rule in input.rules {
                top.push_str(&format!(
                    "<li>{}</li>",
                    crate::vendor::action_view::escape_once_html(rule)
                ));
            }
            top.push_str("</ul>");
        }
    }
    if !input.statuses.is_empty() {
        top.push_str(&format!(
            "<p><strong>{}</strong></p>",
            crate::vendor::action_view::escape_once_html(&translations.text(&[
                "user_mailer",
                "warning",
                "statuses",
            ]))
        ));
    }
    let mut statuses = String::new();
    if !input.statuses.is_empty() {
        let rows = input
            .statuses
            .iter()
            .map(|status| {
                format!(
                    "<table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"email-w-full\" role=\"presentation\"><tr><td class=\"email-border-bottom email-padding-24\">{}</td></tr></table>",
                    super::notification_mailer::status_html(status)
                )
            })
            .collect::<String>();
        statuses = format!(
            "<table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"email-w-full\" role=\"presentation\"><tr><td class=\"email-border-top\">{rows}</td></tr></table>"
        );
    }
    let appeal_description = crate::vendor::i18n::interpolate(
        &translations.text(&["user_mailer", "warning", "appeal_description"]),
        &[("instance", input.site_hostname)],
    );
    let appeal = translations.text(&["user_mailer", "warning", "appeal"]);
    let content = format!(
        "<table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"email-w-full\" role=\"presentation\"><tr><td class=\"email-body-padding-td\"><table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"email-inner-card-table\" role=\"presentation\"><tr><td class=\"email-inner-card-td-without-padding\"><table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"email-w-full\" role=\"presentation\"><tr><td class=\"email-prose email-padding-24\">{top}</td></tr></table>{statuses}<table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"email-w-full\" role=\"presentation\"><tr><td class=\"email-prose email-padding-24\"><p>{}</p>{}</td></tr></table></td></tr></table></td></tr></table>",
        crate::vendor::action_view::escape_once_html(&appeal_description),
        application_mailer::button_html(&appeal, input.appeal_url, true),
    );
    let footer = application_mailer::default_footer_html(
        translations,
        input.root_url,
        input.footer_logo_url,
        input.site_hostname,
        input.preferences_url,
        None,
    );
    application_mailer::html_layout(&application_mailer::HtmlLayout {
        locale: input.locale,
        root_url: input.root_url,
        logo_url: input.logo_url,
        site_hostname: input.site_hostname,
        heading: &heading,
        content: &content,
        footer: &footer,
    })
}

pub fn welcome_html(input: &WelcomeHtmlInput<'_>, translations: &Translations) -> String {
    let title = crate::vendor::i18n::interpolate(
        &translations.text(&["user_mailer", "welcome", "title"]),
        &[("name", input.username)],
    );
    let explanation = translations.text(&["user_mailer", "welcome", "explanation"]);
    let heading_left = application_mailer::heading_html(&title, None, Some(&explanation));
    let description = if input.instance_description.is_empty() {
        String::new()
    } else {
        format!(
            "<p class=\"email-header-card-description\">{}</p>",
            crate::vendor::action_view::escape_once_html(input.instance_description)
        )
    };
    let sign_in = translations.text(&["user_mailer", "welcome", "sign_in_action"]);
    let heading = format!(
        "<div class=\"email-desktop-flex\"><div class=\"email-header-left\">{heading_left}</div><div class=\"email-header-right\"><div class=\"email-header-card\"><table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"email-header-card-table\" role=\"presentation\"><tr><td><table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"email-w-full\" role=\"presentation\"><tr><td class=\"email-header-card-banner-td\" background=\"{}\"></td></tr></table><table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"email-w-full\" role=\"presentation\"><tr><td class=\"email-header-card-body-td\"><p class=\"email-header-card-instance\">{}</p>{description}{}</td></tr></table></td></tr></table></div></div></div>",
        crate::vendor::action_view::escape_once_html(input.instance_thumbnail_url),
        crate::vendor::action_view::escape_once_html(input.site_hostname),
        application_mailer::button_html(&sign_in, input.sign_in_url, false),
    );
    let mut content = format!(
        "<table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"email-w-full\" role=\"presentation\"><tr><td class=\"email-body-huge-padding-td\"><h2 class=\"email-h2\">{}</h2><p class=\"email-h-sub\">{}</p>",
        crate::vendor::action_view::escape_once_html(&translations.text(&[
            "user_mailer",
            "welcome",
            "checklist_title",
        ])),
        crate::vendor::action_view::escape_once_html(&translations.text(&[
            "user_mailer",
            "welcome",
            "checklist_subtitle",
        ])),
    );
    content.push_str(&welcome_checklist_html(
        "edit_profile",
        input.has_account_fields,
        Some(input.profile_url),
        input,
        translations,
    ));
    content.push_str(&welcome_checklist_html(
        "follow",
        input.has_active_relationships,
        Some(input.follows_url),
        input,
        translations,
    ));
    content.push_str(&welcome_checklist_html(
        "post",
        input.has_statuses,
        Some(input.post_url),
        input,
        translations,
    ));
    content.push_str(&welcome_checklist_html(
        "apps",
        false,
        None,
        input,
        translations,
    ));
    content.push_str("</td></tr></table>");
    content.push_str(&welcome_columns_html(input, translations));
    content.push_str("<div class=\"email-extra-wave\"></div><table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"email-w-full\" role=\"presentation\"><tr><td class=\"email-extra-td\">");
    for (index, feature) in ["control", "audience", "moderation", "creativity"]
        .iter()
        .enumerate()
    {
        content.push_str(&welcome_feature_html(feature, index, input, translations));
    }
    content.push_str("</td></tr></table>");
    let footer = application_mailer::default_footer_html(
        translations,
        input.root_url,
        input.footer_logo_url,
        input.site_hostname,
        input.preferences_url,
        None,
    );
    application_mailer::html_layout(&application_mailer::HtmlLayout {
        locale: input.locale,
        root_url: input.root_url,
        logo_url: input.logo_url,
        site_hostname: input.site_hostname,
        heading: &heading,
        content: &content,
        footer: &footer,
    })
}

fn welcome_checklist_html(
    key: &str,
    checked: bool,
    button_url: Option<&str>,
    input: &WelcomeHtmlInput<'_>,
    translations: &Translations,
) -> String {
    let class = if checked {
        "email-w-full email-checklist-table email-checklist-checked"
    } else {
        "email-w-full email-checklist-table"
    };
    let checkbox = if checked {
        input.assets.checkbox_on
    } else {
        input.assets.checkbox_off
    };
    let step = match (key, checked) {
        ("edit_profile", true) => input.assets.edit_profile_step_on,
        ("edit_profile", false) => input.assets.edit_profile_step_off,
        ("follow", true) => input.assets.follow_step_on,
        ("follow", false) => input.assets.follow_step_off,
        ("post", true) => input.assets.post_step_on,
        ("post", false) => input.assets.post_step_off,
        ("apps", _) => input.assets.apps_step_off,
        _ => "",
    };
    let title = translations.text(&["user_mailer", "welcome", &format!("{key}_title")]);
    let description = translations.text(&["user_mailer", "welcome", &format!("{key}_step")]);
    let action = if key == "apps" {
        format!(
            "<div class=\"email-welcome-apps-btns\"><a href=\"{}\"><img alt=\"{}\" width=\"120\" height=\"40\" src=\"{}\" /></a><a href=\"{}\"><img alt=\"{}\" width=\"120\" height=\"40\" src=\"{}\" /></a></div>",
            crate::vendor::action_view::escape_once_html(input.app_store_url_ios),
            crate::vendor::action_view::escape_once_html(&translations.text(&[
                "user_mailer",
                "welcome",
                "apps_ios_action",
            ])),
            crate::vendor::action_view::escape_once_html(input.assets.app_store),
            crate::vendor::action_view::escape_once_html(input.app_store_url_android),
            crate::vendor::action_view::escape_once_html(&translations.text(&[
                "user_mailer",
                "welcome",
                "apps_android_action",
            ])),
            crate::vendor::action_view::escape_once_html(input.assets.google_play),
        )
    } else if !checked {
        let action = translations.text(&["user_mailer", "welcome", &format!("{key}_action")]);
        application_mailer::button_html(&action, button_url.unwrap_or_default(), false)
    } else {
        String::new()
    };
    format!(
        "<table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"email-w-full email-checklist-wrapper-table\" role=\"presentation\"><tr><td class=\"email-checklist-wrapper-td\"><table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"{class}\" role=\"presentation\"><tr><td class=\"email-checklist-td\"><table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"email-w-full\" role=\"presentation\"><tr><td class=\"email-checklist-icons-td\"><table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"email-w-full\" role=\"presentation\"><tr><td class=\"email-checklist-icons-checkbox-td\"><img alt=\"\" width=\"20\" height=\"20\" src=\"{}\" /></td><td class=\"email-checklist-icons-step-td\"><img alt=\"\" width=\"40\" height=\"40\" src=\"{}\" /></td></tr></table></td><td class=\"email-checklist-text-td\"><div class=\"email-desktop-flex\"><div><h3>{}</h3><p>{}</p></div><div>{action}</div></div></td></tr></table></td></tr></table></td></tr></table>",
        crate::vendor::action_view::escape_once_html(checkbox),
        crate::vendor::action_view::escape_once_html(step),
        crate::vendor::action_view::escape_once_html(&title),
        crate::vendor::action_view::escape_once_html(&description),
    )
}

fn welcome_columns_html(input: &WelcomeHtmlInput<'_>, translations: &Translations) -> String {
    let follows = input
        .suggestions
        .iter()
        .map(|suggestion| {
            format!(
                "<table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"email-w-full\" role=\"presentation\"><tr><td class=\"email-mini-wrapper-td\"><table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"email-w-full\" role=\"presentation\"><tr><td class=\"email-mini-td\"><table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"email-w-full\" role=\"presentation\"><tr><td class=\"email-mini-follow-img-td\"><img alt=\"\" width=\"40\" height=\"40\" src=\"{}\" /></td><td class=\"email-mini-follow-text-td\"><h3>{}</h3><p>@{}</p></td><td class=\"email-mini-follow-btn-td\">{}</td></tr></table></td></tr></table></td></tr></table>",
                crate::vendor::action_view::escape_once_html(suggestion.avatar_url),
                crate::vendor::action_view::escape_once_html(suggestion.name),
                crate::vendor::action_view::escape_once_html(suggestion.acct),
                application_mailer::button_html(
                    &translations.text(&["user_mailer", "welcome", "follow_action"]),
                    suggestion.url,
                    false,
                ),
            )
        })
        .collect::<String>();
    let tags = input
        .tags
        .iter()
        .map(|tag| {
            let avatars = tag
                .recent_user_avatar_urls
                .iter()
                .map(|url| format!("<span class=\"email-mini-hashtag-img-span\"><img alt=\"\" width=\"16\" height=\"16\" src=\"{}\" /></span>", crate::vendor::action_view::escape_once_html(url)))
                .collect::<String>();
            format!(
                "<table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"email-w-full\" role=\"presentation\"><tr><td class=\"email-mini-wrapper-td\"><table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"email-w-full\" role=\"presentation\"><tr><td class=\"email-mini-td\"><table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"email-w-full\" role=\"presentation\"><tr><td class=\"email-mini-hashtag-td\" height=\"40\"><h3>#{}</h3><table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"email-w-full\" role=\"presentation\"><tr><td class=\"email-mini-hashtag-img-td\">{avatars}</td><td><p>{}</p></td></tr></table></td></tr></table></td></tr></table></td></tr></table>",
                crate::vendor::action_view::escape_once_html(tag.display_name),
                crate::vendor::action_view::escape_once_html(tag.recent_usage),
            )
        })
        .collect::<String>();
    let link = |label: String, url: &str| {
        format!(
            "<table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"email-w-full\" role=\"presentation\"><tr><td class=\"email-column-action-td\"><a class=\"email-link-with-arrow\" href=\"{}\">{}<span>❯</span></a></td></tr></table>",
            crate::vendor::action_view::escape_once_html(url),
            crate::vendor::action_view::escape_once_html(&label),
        )
    };
    format!(
        "<table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"email-w-full\" role=\"presentation\"><tr><td class=\"email-body-columns-td\"><div class=\"email-desktop-flex\"><div class=\"email-desktop-column\"><table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"email-w-full\" role=\"presentation\"><tr><td class=\"email-column-td\"><h2 class=\"email-h2\">{}</h2><p class=\"email-h-sub\">{}</p>{follows}{}</td></tr></table></div><div class=\"email-desktop-column\"><table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"email-w-full\" role=\"presentation\"><tr><td class=\"email-column-td\"><h2 class=\"email-h2\">{}</h2><p class=\"email-h-sub\">{}</p>{tags}{}</td></tr></table></div></div></td></tr></table>",
        crate::vendor::action_view::escape_once_html(&translations.text(&[
            "user_mailer",
            "welcome",
            "follows_title",
        ])),
        crate::vendor::action_view::escape_once_html(&translations.text(&[
            "user_mailer",
            "welcome",
            "follows_subtitle",
        ])),
        link(
            translations.text(&["user_mailer", "welcome", "follows_view_more"]),
            input.suggestions_url,
        ),
        crate::vendor::action_view::escape_once_html(&translations.text(&[
            "user_mailer",
            "welcome",
            "hashtags_title",
        ])),
        crate::vendor::action_view::escape_once_html(&translations.text(&[
            "user_mailer",
            "welcome",
            "hashtags_subtitle",
        ])),
        link(
            translations.text(&["user_mailer", "welcome", "hashtags_view_more"]),
            input.tags_url,
        ),
    )
}

fn welcome_feature_html(
    feature: &str,
    index: usize,
    input: &WelcomeHtmlInput<'_>,
    translations: &Translations,
) -> String {
    let flex_class = if index % 2 == 1 {
        "email-desktop-flex email-dir-rtl"
    } else {
        "email-desktop-flex"
    };
    let image_class = if index.is_multiple_of(2) {
        " class=\"email-desktop-text-right\""
    } else {
        " class=\"\""
    };
    let image = match feature {
        "control" => input.assets.feature_control,
        "audience" => input.assets.feature_audience,
        "moderation" => input.assets.feature_moderation,
        "creativity" => input.assets.feature_creativity,
        _ => "",
    };
    format!(
        "<table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"email-w-full\" role=\"presentation\"><tr><td class=\"email-feature-wrapper-td\"><table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"email-w-full\" role=\"presentation\"><tr><td class=\"email-feature-td\"><div class=\"{flex_class}\"><div class=\"email-desktop-column\"><table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"email-w-full\" role=\"presentation\"><tr><td class=\"email-column-td\"><h2 class=\"email-h2\">{}</h2><p class=\"email-p\">{}</p></td></tr></table></div><div class=\"email-desktop-column\"><table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"email-w-full\" role=\"presentation\"><tr><td class=\"email-column-td\"><p{image_class}><img alt=\"\" width=\"240\" height=\"230\" src=\"{}\" /></p></td></tr></table></div></div></td></tr></table></td></tr></table>",
        crate::vendor::action_view::escape_once_html(&translations.text(&[
            "user_mailer",
            "welcome",
            &format!("feature_{feature}_title"),
        ])),
        crate::vendor::action_view::escape_once_html(&translations.text(&[
            "user_mailer",
            "welcome",
            &format!("feature_{feature}"),
        ])),
        crate::vendor::action_view::escape_once_html(image),
    )
}

fn confirmation_html(
    input: &HtmlInput<'_>,
    translations: &Translations,
) -> Option<(String, Option<String>, String)> {
    let [confirmation_url, terms_url, privacy_url] = input.links else {
        return None;
    };
    let title = translations.text(&["devise", "mailer", "confirmation_instructions", "title"]);
    let explanation_key = if input.approved {
        "explanation"
    } else {
        "explanation_when_pending"
    };
    let explanation = crate::vendor::i18n::interpolate(
        &translations.text(&[
            "devise",
            "mailer",
            "confirmation_instructions",
            explanation_key,
        ]),
        &[("host", input.site_hostname)],
    );
    let action = translations.text(&["devise", "mailer", "confirmation_instructions", "action"]);
    let extra = crate::vendor::i18n::interpolate(
        &translations.text(&[
            "devise",
            "mailer",
            "confirmation_instructions",
            "extra_html",
        ]),
        &[
            (
                "terms_path",
                &crate::vendor::action_view::escape_once_html(terms_url),
            ),
            (
                "policy_path",
                &crate::vendor::action_view::escape_once_html(privacy_url),
            ),
        ],
    );
    let content = format!(
        "<p>{}</p>{}<p>{extra}</p>",
        crate::vendor::action_view::escape_once_html(&explanation),
        application_mailer::button_html(&action, confirmation_url, true),
    );
    Some((title, None, inner_card_html(&content)))
}

fn reconfirmation_html(
    input: &HtmlInput<'_>,
    translations: &Translations,
) -> Option<(String, Option<String>, String)> {
    let [confirmation_url] = input.links else {
        return None;
    };
    let title = translations.text(&["devise", "mailer", "reconfirmation_instructions", "title"]);
    let explanation = translations.text(&[
        "devise",
        "mailer",
        "reconfirmation_instructions",
        "explanation",
    ]);
    let extra = translations.text(&["devise", "mailer", "reconfirmation_instructions", "extra"]);
    let action = translations.text(&["devise", "mailer", "confirmation_instructions", "action"]);
    let content = format!(
        "<p>{}</p>{}<p>{}</p>",
        crate::vendor::action_view::escape_once_html(&explanation),
        application_mailer::button_html(&action, confirmation_url, true),
        crate::vendor::action_view::escape_once_html(&extra),
    );
    Some((title, None, inner_card_html(&content)))
}

fn reset_password_html(
    input: &HtmlInput<'_>,
    translations: &Translations,
) -> Option<(String, Option<String>, String)> {
    let [reset_url] = input.links else {
        return None;
    };
    let title = translations.text(&["devise", "mailer", "reset_password_instructions", "title"]);
    let explanation = translations.text(&[
        "devise",
        "mailer",
        "reset_password_instructions",
        "explanation",
    ]);
    let extra = translations.text(&["devise", "mailer", "reset_password_instructions", "extra"]);
    let action = translations.text(&["devise", "mailer", "reset_password_instructions", "action"]);
    let content = format!(
        "<p>{}</p>{}",
        crate::vendor::action_view::escape_once_html(&extra),
        application_mailer::button_html(&action, reset_url, true),
    );
    Some((title, Some(explanation), inner_card_html(&content)))
}

fn password_change_html(
    input: &HtmlInput<'_>,
    translations: &Translations,
) -> (String, Option<String>, String) {
    let title = translations.text(&["devise", "mailer", "password_change", "title"]);
    let explanation = translations.text(&["devise", "mailer", "password_change", "explanation"]);
    let extra = translations.text(&["devise", "mailer", "password_change", "extra"]);
    let content = format!(
        "<p>{}</p>{}",
        crate::vendor::action_view::escape_once_html(&extra),
        account_settings_button(input, translations),
    );
    (title, Some(explanation), inner_card_html(&content))
}

fn email_changed_html(
    input: &HtmlInput<'_>,
    translations: &Translations,
) -> Option<(String, Option<String>, String)> {
    let email = input.new_email?;
    let title = translations.text(&["devise", "mailer", "email_changed", "title"]);
    let explanation = translations.text(&["devise", "mailer", "email_changed", "explanation"]);
    let extra = translations.text(&["devise", "mailer", "email_changed", "extra"]);
    let content = format!(
        "{}<p>{}</p>{}",
        application_mailer::frame_html(email),
        crate::vendor::action_view::escape_once_html(&extra),
        account_settings_button(input, translations),
    );
    Some((title, Some(explanation), inner_card_html(&content)))
}

fn security_html(
    action: &str,
    input: &HtmlInput<'_>,
    translations: &Translations,
) -> Option<(String, Option<String>, String)> {
    let (path, body_key, frame) = match action {
        "two_factor_enabled" | "two_factor_disabled" | "two_factor_recovery_codes_changed" => {
            (vec!["devise", "mailer", action], "explanation", false)
        }
        "webauthn_enabled" | "webauthn_disabled" => {
            (vec!["devise", "mailer", action], "extra", false)
        }
        "webauthn_credential_added" => (
            vec!["devise", "mailer", "webauthn_credential", "added"],
            "",
            true,
        ),
        "webauthn_credential_deleted" => (
            vec!["devise", "mailer", "webauthn_credential", "deleted"],
            "",
            true,
        ),
        _ => return None,
    };
    let mut title_path = path.clone();
    title_path.push("title");
    let title = translations.text(&title_path);
    let mut subtitle_path = path.clone();
    subtitle_path.push(if action.starts_with("two_factor") {
        "subtitle"
    } else {
        "explanation"
    });
    let subtitle = translations.text(&subtitle_path);
    let body = if frame {
        let nickname = input.webauthn_credential_nickname?;
        format!(
            "<table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"email-w-full\" role=\"presentation\"><tr><td class=\"email-frame-wrapper-td\">{}</td></tr></table>{}",
            application_mailer::frame_html(nickname),
            account_settings_button(input, translations),
        )
    } else {
        let mut body_path = path;
        body_path.push(body_key);
        format!(
            "<p>{}</p>{}",
            crate::vendor::action_view::escape_once_html(&translations.text(&body_path)),
            account_settings_button(input, translations),
        )
    };
    Some((title, Some(subtitle), inner_card_html(&body)))
}

fn sign_in_html(
    input: &HtmlInput<'_>,
    translations: &Translations,
) -> Option<(String, Option<String>, String)> {
    let remote_ip = input.remote_ip?;
    let user_agent = input.user_agent?;
    let timestamp = input.timestamp?;
    let description = sign_in_description(user_agent, translations)?;
    let title = translations.text(&["user_mailer", input.action, "title"]);
    let explanation = translations.text(&["user_mailer", input.action, "explanation"]);
    let details = translations.text(&["user_mailer", input.action, "details"]);
    // `sign_in_token` puts the code in a frame above the details.
    let frame = if input.action == "sign_in_token" {
        format!(
            "<table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"email-w-full\" role=\"presentation\"><tr><td class=\"email-frame-wrapper-td\">{}</td></tr></table>",
            application_mailer::frame_safe_html(&format!(
                "<strong>{}</strong>",
                crate::vendor::action_view::escape_once_html(input.sign_in_token?)
            )),
        )
    } else {
        String::new()
    };
    let content = format!(
        "{frame}<p>{}</p><p><strong>{}:</strong> {}<br /><strong>{}:</strong> <span title=\"{}\">{}</span><br /><strong>{}:</strong> {}</p>{}",
        crate::vendor::action_view::escape_once_html(&details),
        crate::vendor::action_view::escape_once_html(&translations.text(&["sessions", "ip"])),
        crate::vendor::action_view::escape_once_html(remote_ip),
        crate::vendor::action_view::escape_once_html(&translations.text(&["sessions", "browser"])),
        crate::vendor::action_view::escape_once_html(user_agent),
        crate::vendor::action_view::escape_once_html(&description),
        crate::vendor::action_view::escape_once_html(&translations.text(&["sessions", "date"])),
        crate::vendor::action_view::escape_once_html(timestamp),
        account_settings_button(input, translations),
    );
    // `failed_2fa` borrows `suspicious_sign_in`'s link text.
    let change_password_scope = if input.action == "sign_in_token" {
        "sign_in_token"
    } else {
        "suspicious_sign_in"
    };
    let change_password =
        translations.text(&["user_mailer", change_password_scope, "change_password"]);
    let change_password = format!(
        "<a href=\"{}\">{}</a>",
        crate::vendor::action_view::escape_once_html(input.account_settings_url),
        crate::vendor::action_view::escape_once_html(&change_password),
    );
    let further = crate::vendor::i18n::interpolate(
        &translations.text(&["user_mailer", input.action, "further_actions_html"]),
        &[("action", &change_password)],
    );
    let body = format!(
        "<table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"email-w-full\" role=\"presentation\"><tr><td class=\"email-body-padding-td\"><table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"email-inner-card-table\" role=\"presentation\"><tr><td class=\"email-inner-card-td email-prose\">{content}</td></tr></table><p>{further}</p></td></tr></table>"
    );
    Some((title, Some(explanation), body))
}

fn inner_card_html(content: &str) -> String {
    format!(
        "<table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"email-w-full\" role=\"presentation\"><tr><td class=\"email-body-padding-td\"><table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"email-inner-card-table\" role=\"presentation\"><tr><td class=\"email-inner-card-td email-prose\">{content}</td></tr></table></td></tr></table>"
    )
}

fn account_settings_button(input: &HtmlInput<'_>, translations: &Translations) -> String {
    application_mailer::button_html(
        &translations.text(&["settings", "account_settings"]),
        input.account_settings_url,
        true,
    )
}

fn reconfirmation_text(input: &TextInput<'_>, translations: &Translations) -> Option<String> {
    let [confirmation_url] = input.links else {
        return None;
    };
    Some(format!(
        "{}\n\n===\n\n{}\n\n=> {confirmation_url}\n\n{}\n",
        translations.text(&["devise", "mailer", "reconfirmation_instructions", "title",]),
        translations.text(&[
            "devise",
            "mailer",
            "reconfirmation_instructions",
            "explanation",
        ]),
        translations.text(&["devise", "mailer", "reconfirmation_instructions", "extra",])
    ))
}

fn email_changed_text(new_email: &str, translations: &Translations) -> String {
    format!(
        "{}\n\n===\n\n{}\n\n{new_email}\n\n{}\n",
        translations.text(&["devise", "mailer", "email_changed", "title"]),
        translations.text(&["devise", "mailer", "email_changed", "explanation"]),
        translations.text(&["devise", "mailer", "email_changed", "extra"])
    )
}

fn password_change_text(translations: &Translations) -> String {
    format!(
        "{}\n\n===\n\n{}\n\n{}\n",
        translations.text(&["devise", "mailer", "password_change", "title"]),
        translations.text(&["devise", "mailer", "password_change", "explanation"]),
        translations.text(&["devise", "mailer", "password_change", "extra"])
    )
}

fn confirmation_text(input: &TextInput<'_>, translations: &Translations) -> Option<String> {
    let [confirmation_url, terms_url, privacy_url] = input.links else {
        return None;
    };
    let explanation_key = if input.approved {
        "explanation"
    } else {
        "explanation_when_pending"
    };
    let title = translations.text(&["devise", "mailer", "confirmation_instructions", "title"]);
    let explanation = crate::vendor::i18n::interpolate(
        &translations.text(&[
            "devise",
            "mailer",
            "confirmation_instructions",
            explanation_key,
        ]),
        &[("host", input.local_domain)],
    );
    let extra = crate::vendor::i18n::interpolate(
        &translations.text(&[
            "devise",
            "mailer",
            "confirmation_instructions",
            "extra_html",
        ]),
        &[("terms_path", terms_url), ("policy_path", privacy_url)],
    );
    Some(format!(
        "{title}\n\n===\n\n{explanation}\n\n=> {confirmation_url}\n\n{}\n\n=> {terms_url}\n=> {privacy_url}\n",
        strip_tags(&extra)
    ))
}

fn reset_password_text(input: &TextInput<'_>, translations: &Translations) -> Option<String> {
    let [reset_url] = input.links else {
        return None;
    };
    let title = translations.text(&["devise", "mailer", "reset_password_instructions", "title"]);
    let explanation = translations.text(&[
        "devise",
        "mailer",
        "reset_password_instructions",
        "explanation",
    ]);
    let extra = translations.text(&["devise", "mailer", "reset_password_instructions", "extra"]);
    Some(format!(
        "{title}\n\n===\n\n{explanation}\n\n=> {reset_url}\n\n{extra}\n"
    ))
}

fn simple_security_text(
    action: &str,
    edit_url: &str,
    translations: &Translations,
) -> Option<String> {
    let path = match action {
        "two_factor_enabled"
        | "two_factor_disabled"
        | "two_factor_recovery_codes_changed"
        | "webauthn_enabled"
        | "webauthn_disabled" => {
            vec!["devise", "mailer", action]
        }
        "webauthn_credential_added" => {
            vec!["devise", "mailer", "webauthn_credential", "added"]
        }
        "webauthn_credential_deleted" => {
            vec!["devise", "mailer", "webauthn_credential", "deleted"]
        }
        _ => return None,
    };
    let mut title_path = path.clone();
    title_path.push("title");
    let mut explanation_path = path;
    explanation_path.push("explanation");
    Some(format!(
        "{}\n\n===\n\n{}\n\n=> {edit_url}\n",
        translations.text(&title_path),
        translations.text(&explanation_path)
    ))
}

fn sign_in_text(input: &TextInput<'_>, translations: &Translations) -> Option<String> {
    let [edit_url] = input.links else {
        return None;
    };
    let remote_ip = input.remote_ip?;
    let user_agent = input.user_agent?;
    let timestamp = input.timestamp?;
    let description = sign_in_description(user_agent, translations)?;
    let title = translations.text(&["user_mailer", input.action, "title"]);
    let explanation = translations.text(&["user_mailer", input.action, "explanation"]);
    let details = translations.text(&["user_mailer", input.action, "details"]);
    let action = translations.text(&["user_mailer", "suspicious_sign_in", "change_password"]);
    let further = crate::vendor::i18n::interpolate(
        &translations.text(&["user_mailer", input.action, "further_actions_html"]),
        &[("action", &action)],
    );
    Some(format!(
        "{title}\n\n===\n\n{explanation}\n\n{details}\n\n{}: {remote_ip}\n{}: {description}\n{timestamp}\n\n{further}\n\n=> {edit_url}\n",
        translations.text(&["sessions", "ip"]),
        translations.text(&["sessions", "browser"])
    ))
}

/// `sign_in_token.text.erb`: the code, then the attempt with its time as `l(@timestamp)` (the
/// default format, in UTC), and the plain `further_actions`.
fn sign_in_token_text(input: &TextInput<'_>, translations: &Translations) -> Option<String> {
    let [edit_url] = input.links else {
        return None;
    };
    let token = input.sign_in_token?;
    let remote_ip = input.remote_ip?;
    let user_agent = input.user_agent?;
    let timestamp = input.timestamp?;
    let description = sign_in_description(user_agent, translations)?;
    Some(format!(
        "{}\n\n===\n\n{}\n\n=> {token}\n\n{}\n\n{}: {remote_ip}\n{}: {description}\n{timestamp}\n\n{}\n\n=> {edit_url}\n",
        translations.text(&["user_mailer", "sign_in_token", "title"]),
        translations.text(&["user_mailer", "sign_in_token", "explanation"]),
        translations.text(&["user_mailer", "sign_in_token", "details"]),
        translations.text(&["sessions", "ip"]),
        translations.text(&["sessions", "browser"]),
        translations.text(&["user_mailer", "sign_in_token", "further_actions"]),
    ))
}

fn sign_in_description(user_agent: &str, translations: &Translations) -> Option<String> {
    let detection =
        crate::models::concerns::browser_detection::Detection::new(Some(user_agent)).ok()?;
    let browser = translations.text_or(
        &["sessions", "browsers", detection.browser()],
        detection.browser(),
    );
    let platform = translations.text_or(
        &["sessions", "platforms", detection.platform()],
        detection.platform(),
    );
    Some(crate::vendor::i18n::interpolate(
        &translations.text(&["sessions", "description"]),
        &[("browser", &browser), ("platform", &platform)],
    ))
}

fn strip_tags(html: &str) -> String {
    let document = crate::vendor::html_parse::parse_fragment(html);
    document
        .tree
        .nodes()
        .filter_map(|node| node.value().as_text().map(|text| text.to_string()))
        .collect()
}

pub fn announcement_text(
    translations: &Translations,
    local_domain: &str,
    announcement: &str,
    preferences_url: &str,
) -> String {
    let title = crate::vendor::i18n::interpolate(
        &translations.text(&["user_mailer", "announcement_published", "title"]),
        &[("domain", local_domain)],
    );
    let description = crate::vendor::i18n::interpolate(
        &translations.text(&["user_mailer", "announcement_published", "description"]),
        &[("domain", local_domain)],
    );
    preferences_layout(
        &format!("{title}\n\n===\n\n{description}\n\n{announcement}\n"),
        translations,
        preferences_url,
    )
}

pub fn appeal_text(
    approved: bool,
    translations: &Translations,
    appeal_date: &str,
    strike_date: &str,
    root_url: &str,
    preferences_url: &str,
) -> String {
    let action = if approved {
        "appeal_approved"
    } else {
        "appeal_rejected"
    };
    let explanation = crate::vendor::i18n::interpolate(
        &translations.text(&["user_mailer", action, "explanation"]),
        &[("appeal_date", appeal_date), ("strike_date", strike_date)],
    );
    preferences_layout(
        &format!(
            "{}\n\n===\n\n{explanation}\n\n=> {root_url}\n",
            translations.text(&["user_mailer", action, "title"])
        ),
        translations,
        preferences_url,
    )
}

pub fn backup_text(
    translations: &Translations,
    download_url: &str,
    preferences_url: &str,
) -> String {
    preferences_layout(
        &format!(
            "{}\n\n===\n\n{}\n\n=> {download_url}\n",
            translations.text(&["user_mailer", "backup_ready", "title"]),
            translations.text(&["user_mailer", "backup_ready", "explanation"])
        ),
        translations,
        preferences_url,
    )
}

pub fn terms_of_service_text(
    translations: &Translations,
    local_domain: &str,
    effective_date: &str,
    terms_url: &str,
    changelog: &str,
    preferences_url: &str,
) -> String {
    let description = crate::vendor::i18n::interpolate(
        &translations.text(&["user_mailer", "terms_of_service_changed", "description"]),
        &[("domain", local_domain), ("date", effective_date)],
    );
    let agreement = crate::vendor::i18n::interpolate(
        &translations.text(&["user_mailer", "terms_of_service_changed", "agreement"]),
        &[("domain", local_domain)],
    );
    let sign_off = crate::vendor::i18n::interpolate(
        &translations.text(&["user_mailer", "terms_of_service_changed", "sign_off"]),
        &[("domain", local_domain)],
    );
    preferences_layout(
        &format!(
            "{}\n\n===\n\n{description}\n\n=> {terms_url}\n\n{}\n\n{changelog}\n{agreement}\n\n{sign_off}\n",
            translations.text(&["user_mailer", "terms_of_service_changed", "title"]),
            translations.text(&["user_mailer", "terms_of_service_changed", "changelog",])
        ),
        translations,
        preferences_url,
    )
}

fn preferences_layout(content: &str, translations: &Translations, preferences_url: &str) -> String {
    let label = translations.text(&["application_mailer", "notification_preferences"]);
    application_mailer::text_layout(content, Some((&label, preferences_url)), None, translations)
}

pub fn warning_text(input: &WarningTextInput<'_>, translations: &Translations) -> String {
    let mut content = format!(
        "{}\n\n===\n\n",
        translations.text(&["user_mailer", "warning", "title", input.action])
    );
    if input.action != "none" {
        let explanation = crate::vendor::i18n::interpolate(
            &translations.text(&["user_mailer", "warning", "explanation", input.action]),
            &[("instance", input.local_domain)],
        );
        content.push_str(&format!("{explanation}\n\n"));
    }
    if !input.moderator_text.is_empty() {
        content.push_str(&format!("{}\n\n", input.moderator_text));
    }
    if let Some(category) = input.report_category {
        content.push_str(&format!(
            "**{}** {}\n\n",
            translations.text(&["user_mailer", "warning", "reason"]),
            translations.text(&["user_mailer", "warning", "categories", category])
        ));
        if category == "violation" && !input.rules.is_empty() {
            for rule in input.rules {
                content.push_str(&format!("- {rule}\n"));
            }
            content.push('\n');
        }
    }
    if input.statuses.is_empty() {
        content.push_str("---\n\n");
    } else {
        content.push_str(&format!(
            "{}\n\n",
            translations.text(&["user_mailer", "warning", "statuses"])
        ));
        let view = translations.text(&["application_mailer", "view"]);
        for status in input.statuses {
            content.push('\n');
            content.push_str(&super::notification_mailer::status_text(status, &view));
            content.push_str("\n---\n");
        }
        content.push('\n');
    }
    let appeal = crate::vendor::i18n::interpolate(
        &translations.text(&["user_mailer", "warning", "appeal_description"]),
        &[("instance", input.local_domain)],
    );
    content.push_str(&format!("{appeal}\n{}\n", input.appeal_url));
    preferences_layout(&content, translations, input.preferences_url)
}

pub fn welcome_text(
    translations: &Translations,
    username: &str,
    suggestions: &[WelcomeSuggestion<'_>],
    tags: &[WelcomeTag<'_>],
    routes: &crate::config::Routes,
    preferences_url: &str,
) -> String {
    let web = format!("{}/web", routes.base());
    let title = crate::vendor::i18n::interpolate(
        &translations.text(&["user_mailer", "welcome", "title"]),
        &[("name", username)],
    );
    let mut content = format!(
        "{title} {}\n\n---\n\n{}\n===\n{}/auth/sign_in\n\n---\n\n{}\n===\n{}\n\n",
        translations.text(&["user_mailer", "welcome", "explanation"]),
        translations.text(&["user_mailer", "welcome", "sign_in_action"]),
        routes.base(),
        translations.text(&["user_mailer", "welcome", "checklist_title"]),
        translations.text(&["user_mailer", "welcome", "checklist_subtitle"])
    );
    for (number, title_key, step_key, url) in [
        (
            1,
            "edit_profile_title",
            "edit_profile_step",
            "start/profile",
        ),
        (2, "follow_title", "follow_step", "start/follows"),
        (3, "post_title", "post_step", ""),
    ] {
        let destination = if url.is_empty() {
            web.clone()
        } else {
            format!("{web}/{url}")
        };
        content.push_str(&format!(
            "{number}. {}\n   {}\n   * {destination}\n\n",
            translations.text(&["user_mailer", "welcome", title_key]),
            translations.text(&["user_mailer", "welcome", step_key])
        ));
    }
    content.push_str(&format!(
        "4. {}\n   {}\n   * iOS: {}\n   * Android: {}\n\n---\n\n{}\n===\n{}\n\n",
        translations.text(&["user_mailer", "welcome", "apps_title"]),
        translations.text(&["user_mailer", "welcome", "apps_step"]),
        crate::app::helpers::application_helper::APP_STORE_URL_IOS,
        crate::app::helpers::application_helper::APP_STORE_URL_ANDROID,
        translations.text(&["user_mailer", "welcome", "follows_title"]),
        translations.text(&["user_mailer", "welcome", "follows_subtitle"])
    ));
    for suggestion in suggestions {
        content.push_str(&format!(
            "* {} · @{}\n  {}\n",
            suggestion.name, suggestion.acct, suggestion.url
        ));
    }
    content.push_str(&format!(
        "\n{web}/explore/suggestions\n\n---\n\n{}\n===\n{}\n\n",
        translations.text(&["user_mailer", "welcome", "hashtags_title"]),
        translations.text(&["user_mailer", "welcome", "hashtags_subtitle"])
    ));
    for tag in tags {
        content.push_str(&format!(
            "* #{} · {}\n  {}\n",
            tag.display_name, tag.recent_usage, tag.url
        ));
    }
    content.push_str(&format!("\n{web}/explore/tags\n\n---\n\n"));
    for (index, key) in ["control", "audience", "moderation", "creativity"]
        .into_iter()
        .enumerate()
    {
        if index > 0 {
            content.push('\n');
        }
        let body = translations.text(&["user_mailer", "welcome", &format!("feature_{key}")]);
        content.push_str(&format!(
            "{}\n===\n{}\n",
            translations.text(&["user_mailer", "welcome", &format!("feature_{key}_title"),]),
            crate::app::helpers::application_helper::word_wrap(&body, 80, "\n")
        ));
    }
    preferences_layout(&content, translations, preferences_url)
}
