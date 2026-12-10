use crate::vendor::action_view::escape_once_html;
use crate::vendor::i18n::interpolate;
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Metadata {
    pub to: String,
    pub subject: String,
    pub headers: BTreeMap<String, String>,
}

pub fn autoreply_headers() -> BTreeMap<String, String> {
    BTreeMap::from([
        ("Auto-Submitted".to_owned(), "auto-generated".to_owned()),
        ("Precedence".to_owned(), "list".to_owned()),
        ("X-Auto-Response-Suppress".to_owned(), "All".to_owned()),
    ])
}

pub fn email_address_with_name(email: &str, name: &str) -> String {
    let quoted = name.chars().any(|character| {
        matches!(
            character,
            '(' | ')' | '<' | '>' | '[' | ']' | ':' | ';' | '@' | '\\' | ',' | '"'
        )
    });
    if quoted {
        format!(
            "\"{}\" <{email}>",
            name.replace('\\', "\\\\").replace('"', "\\\"")
        )
    } else {
        format!("{name} <{email}>")
    }
}

pub use crate::vendor::i18n::Translations;

pub fn text_layout(
    content: &str,
    preferences: Option<(&str, &str)>,
    unsubscribe_url: Option<&str>,
    translations: &Translations,
) -> String {
    let mut output = format!("{content}\n---\n\n");
    if let Some((label, url)) = preferences {
        output.push_str(&format!("{label}: {url}\n"));
    }
    if let Some(url) = unsubscribe_url {
        output.push_str(&format!(
            "{}: {url}\n",
            translations.text(&["application_mailer", "unsubscribe"])
        ));
    }
    output
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HtmlLayout<'a> {
    pub locale: &'a str,
    pub root_url: &'a str,
    pub logo_url: &'a str,
    pub site_hostname: &'a str,
    pub heading: &'a str,
    pub content: &'a str,
    pub footer: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HtmlAccount<'a> {
    pub name: &'a str,
    pub acct: &'a str,
    pub avatar_url: &'a str,
    pub header_url: &'a str,
    pub statuses_count: &'a str,
    pub statuses_label: &'a str,
    pub following_count: &'a str,
    pub following_label: &'a str,
    pub followers_count: &'a str,
    pub followers_label: &'a str,
}

pub fn html_layout(input: &HtmlLayout<'_>) -> String {
    let direction = locale_direction(input.locale);
    format!(
        "<!DOCTYPE html>\n<html dir=\"{direction}\" lang=\"{}\">\n<head>\n<meta charset=\"utf-8\">\n<title>Mastodon</title>\n<meta name=\"x-apple-disable-message-reformatting\">\n<meta content=\"width=device-width, initial-scale=1\" name=\"viewport\">\n<meta content=\"telephone=no, date=no, address=no, email=no, url=no\" name=\"format-detection\">\n<meta content=\"light\" name=\"supported-color-schemes\">\n<style>\ntable {{ mso-table-lspace: 0pt; mso-table-rspace: 0pt; }}\n</style>\n<style data-premailer=\"ignore\">\n.email a {{ color: inherit; text-decoration: none; }}\n.email-btn-hover:hover {{ background-color: #563acc !important; }}\n.email-banner-text-td .email-btn-hover:hover {{ background-color: #fff !important; }}\n</style>\n<!--[if mso]>\n<xml>\n<o:OfficeDocumentSettings xmlns:o=\"urn:schemas-microsoft-com:office:office\">\n<o:PixelsPerInch>96</o:PixelsPerInch>\n</o:OfficeDocumentSettings>\n</xml>\n<![endif]-->\n<link rel=\"stylesheet\" href=\"/packs/styles/entrypoints/mailer.scss\" />\n</head>\n<body>\n<div class=\"email\" dir=\"{direction}\">\n<table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"email-w-full\" role=\"presentation\"><tr><td class=\"email-desktop-p-8\">\n<div class=\"email-container\">\n<!--[if mso]><table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" align=\"center\" style=\"width:740px;\" role=\"presentation\"><tr><td><![endif]-->\n<table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"email-w-full email-card-table\" role=\"presentation\"><tr><td class=\"email-card-td email-desktop-rounded-16px\">\n<table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"email-header-table email-w-full\" role=\"presentation\"><tr><td class=\"email-header-td\">\n<table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"email-header-logo-table\" role=\"presentation\"><tr><td class=\"email-header-logo-td\">\n<!--[if mso]><v:rect xmlns:v=\"urn:schemas-microsoft-com:vml\" fill=\"false\" stroke=\"false\" style=\"position:absolute; left:40px; top:26px; width:636px;\"><v:textbox style=\"mso-fit-shape-to-text:true\" inset=\"0,0,0,0\"><![endif]-->\n<div class=\"email-header-logo-div\"><p class=\"email-header-logo-p\"><span class=\"email-header-logo-span\">/ \n{}</span></p></div>\n<!--[if mso]></v:textbox></v:rect><![endif]-->\n<a class=\"email-header-logo-a\" href=\"{}\"><img alt=\"Mastodon\" width=\"157\" height=\"40\" src=\"{}\" /></a>\n</td></tr></table>\n{}\n</td></tr></table>\n<div class=\"email-header-after-div\"><div class=\"email-header-after-inside-div\"></div></div>\n<table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"email-body-table email-w-full\" role=\"presentation\"><tr><td class=\"email-body-td\">{}</td></tr></table>\n</td></tr></table>\n<!--[if mso]></td></tr></table><![endif]-->\n</div>\n<div class=\"email-container\">\n<!--[if mso]><table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" align=\"center\" style=\"width:740px;\" role=\"presentation\"><tr><td><![endif]-->\n<table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"email-w-full\" role=\"presentation\"><tr><td class=\"email-footer-td\">{}</td></tr></table>\n<!--[if mso]></td></tr></table><![endif]-->\n</div>\n</td></tr></table>\n</div>\n</body>\n</html>\n",
        escape_once_html(input.locale),
        escape_once_html(input.site_hostname),
        escape_once_html(input.root_url),
        escape_once_html(input.logo_url),
        input.heading,
        input.content,
        input.footer,
    )
}

pub fn heading_html(title: &str, image_url: Option<&str>, subtitle: Option<&str>) -> String {
    let image = image_url.map_or_else(String::new, |url| {
        format!(
            "<td class=\"email-header-heading-img-td\"><img alt=\"\" width=\"56\" height=\"56\" src=\"{}\" /></td>",
            escape_once_html(url)
        )
    });
    let subtitle = subtitle.map_or_else(String::new, |text| {
        format!("<p>{}</p>", escape_once_html(text))
    });
    format!(
        "<table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"email-w-full email-header-heading-table\" role=\"presentation\"><tr><td class=\"email-header-heading-td\"><table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"email-w-full\" role=\"presentation\"><tr>{image}<td class=\"email-header-heading-txt-td\"><h1>{}</h1>{subtitle}</td></tr></table></td></tr></table>",
        escape_once_html(title)
    )
}

pub fn button_html(text: &str, url: &str, has_arrow: bool) -> String {
    let suffix = if has_arrow { " ➜" } else { "" };
    format!(
        "<table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"email-btn-table\" role=\"presentation\"><tr><td class=\"email-btn-td\"><a class=\"email-btn-a email-btn-hover\" href=\"{}\">{}{suffix}</a></td></tr></table>",
        escape_once_html(url),
        escape_once_html(text)
    )
}

pub fn account_html(account: &HtmlAccount<'_>) -> String {
    format!(
        "<table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"email-w-full email-account-banner-table\" role=\"presentation\"><tr><td class=\"email-account-banner-td\" height=\"140\" background=\"{}\"><table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"email-w-full\" role=\"presentation\"><tr><td class=\"email-account-banner-inner-td\"><div class=\"email-account-banner-overlap-div\"><table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"email-account-banner-icon-table\" role=\"presentation\"><tr><td><img src=\"{}\" width=\"80\" height=\"80\" alt=\"\" /></td></tr></table></div></td></tr></table></td></tr></table><table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"email-w-full email-account-body-table\" role=\"presentation\"><tr><td class=\"email-account-body-td\"><p class=\"email-account-name\">{}</p><p class=\"email-account-handle\">{}</p><table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" role=\"presentation\"><tr><td class=\"email-padding-top-16\"><table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"email-w-full email-account-stats-table\" role=\"presentation\"><tr><td><b>{}</b><span>{}</span></td><td><b>{}</b><span>{}</span></td><td><b>{}</b><span>{}</span></td></tr></table></td></tr></table></td></tr></table>",
        escape_once_html(account.header_url),
        escape_once_html(account.avatar_url),
        escape_once_html(account.name),
        escape_once_html(account.acct),
        escape_once_html(account.statuses_count),
        escape_once_html(account.statuses_label),
        escape_once_html(account.following_count),
        escape_once_html(account.following_label),
        escape_once_html(account.followers_count),
        escape_once_html(account.followers_label),
    )
}

pub fn frame_html(text: &str) -> String {
    frame_safe_html(&escape_once_html(text))
}

/// `application/mailer/_frame` around markup that is already safe.
pub fn frame_safe_html(html: &str) -> String {
    format!(
        "<table border=\"0\" cellpadding=\"0\" cellspacing=\"0\" class=\"email-w-full email-frame-table\" role=\"presentation\"><tr><td class=\"email-frame-td\"><p>{html}</p></td></tr></table>"
    )
}

pub fn default_footer_html(
    translations: &Translations,
    root_url: &str,
    footer_logo_url: &str,
    site_hostname: &str,
    preferences_url: &str,
    unsubscribe_url: Option<&str>,
) -> String {
    let hosted_on = interpolate(
        &translations.text(&["about", "hosted_on"]),
        &[("domain", site_hostname)],
    );
    let preferences = translations.text(&["application_mailer", "notification_preferences"]);
    let unsubscribe = unsubscribe_url.map_or_else(String::new, |url| {
        format!(
            " · <a href=\"{}\">{}</a>",
            escape_once_html(url),
            escape_once_html(&translations.text(&["application_mailer", "unsubscribe"]))
        )
    });
    format!(
        "<p class=\"email-footer-p\"><a class=\"email-footer-logo-a\" href=\"{}\"><img alt=\"Mastodon\" width=\"44\" height=\"44\" src=\"{}\" /></a></p><p class=\"email-footer-p\">{}</p><p class=\"email-footer-p\"><a href=\"{}\">{}</a>{unsubscribe}</p>",
        escape_once_html(root_url),
        escape_once_html(footer_logo_url),
        escape_once_html(&hosted_on),
        escape_once_html(preferences_url),
        escape_once_html(&preferences),
    )
}

pub fn locale_direction(locale: &str) -> &'static str {
    if matches!(
        locale.split(['-', '_']).next(),
        Some("ar" | "ckb" | "fa" | "he")
    ) {
        "rtl"
    } else {
        "ltr"
    }
}
