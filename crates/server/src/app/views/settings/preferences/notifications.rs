use crate::app::views::settings::preferences::{boolean, form, SETTINGS_OBJECT_NAME};
use crate::app::views::views_i18n::{t, title};
use crate::vendor::action_view::escape_once_html;
use crate::vendor::simple_form::{self, Input, Kind};

pub const FORM_ID: &str = "edit_notification";

pub const EMAIL_EVENTS: [&str; 6] = [
    "follow",
    "follow_request",
    "reblog",
    "favourite",
    "mention",
    "quote",
];

pub const SOFTWARE_UPDATE_LEVELS: [&str; 4] = ["none", "critical", "patch", "all"];

pub struct Notifications<'a> {
    pub locale: &'a str,
    pub url: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub error_messages: &'a str,
    pub email_events: &'a [bool],
    pub always_send_emails: bool,
    /// Each moderation email setting, `Some` only when the user may receive it:
    /// `notification_emails.report` (manage_reports), `.appeal` (manage_appeals),
    /// `.pending_account` (manage_users), `.trends` (manage_taxonomies) and
    /// `.moderation_suggestions` (moderation subscriptions enabled, manage_federation).
    pub report: Option<bool>,
    pub appeal: Option<bool>,
    pub pending_account: Option<bool>,
    pub trends: Option<bool>,
    pub moderation_suggestions: Option<bool>,
    pub end_of_support: Option<bool>,
    pub software_updates: Option<&'a str>,
}

pub fn page_title(locale: &str) -> String {
    title(locale, "settings.notifications")
}

pub fn heading_actions(locale: &str) -> String {
    super::heading_actions(locale, FORM_ID)
}

fn email_toggle(locale: &str, key: &str, checked: bool, recommended: bool) -> String {
    let mut input = boolean(
        &format!("notification_emails.{key}"),
        simple_form::translate(locale, &format!("labels.notification_emails.{key}"))
            .unwrap_or_default(),
        None,
        checked,
    );
    if recommended {
        input.recommended = Some(super::recommendation(locale));
    }
    simple_form::render(&input)
}

pub fn render(view: &Notifications<'_>) -> String {
    let events: String = EMAIL_EVENTS
        .iter()
        .zip(view.email_events.iter())
        .map(|(key, checked)| format!("{}\n", email_toggle(view.locale, key, *checked, false)))
        .collect();

    let mut always = boolean(
        "always_send_emails",
        simple_form::translate(view.locale, "labels.defaults.setting_always_send_emails")
            .unwrap_or_default(),
        super::hint(view.locale, "hints.defaults.setting_always_send_emails"),
        view.always_send_emails,
    );
    always.show_label = true;

    let mut privileged = String::new();
    let shows_moderation = [
        view.report,
        view.appeal,
        view.pending_account,
        view.trends,
        view.moderation_suggestions,
    ]
    .iter()
    .any(Option::is_some);
    if shows_moderation {
        // Each `= ... if current_user.can?(...)` line leaves its newline when it renders nothing;
        // the moderation suggestions toggle sits in a `- if` block and leaves none.
        let line = |rendered: Option<String>| match rendered {
            Some(rendered) => format!("{rendered}\n"),
            None => "\n".to_owned(),
        };
        let mut toggles = String::new();
        toggles
            .push_str(&line(view.report.map(|checked| {
                email_toggle(view.locale, "report", checked, false)
            })));
        toggles
            .push_str(&line(view.appeal.map(|checked| {
                email_toggle(view.locale, "appeal", checked, false)
            })));
        toggles.push_str(&line(view.pending_account.map(|checked| {
            email_toggle(view.locale, "pending_account", checked, false)
        })));
        toggles.push_str(&line(view.trends.map(|checked| {
            simple_form::render(&boolean(
                "notification_emails.trends",
                simple_form::translate(view.locale, "labels.notification_emails.trending_tag")
                    .unwrap_or_default(),
                None,
                checked,
            ))
        })));
        if let Some(checked) = view.moderation_suggestions {
            toggles.push_str(&line(Some(email_toggle(
                view.locale,
                "moderation_suggestions",
                checked,
                false,
            ))));
        }
        privileged.push_str(&format!(
            "<h2>{}</h2>\n<div class=\"fields-group\">\n{toggles}</div>\n",
            escape_once_html(t(view.locale, "notifications.moderation_emails"))
        ));
    }

    if let Some(level) = view.software_updates {
        privileged.push_str(&format!(
            "<h2>{}</h2>\n",
            escape_once_html(t(view.locale, "notifications.administration_emails"))
        ));
        if let Some(checked) = view.end_of_support {
            privileged.push_str(&format!(
                "<div class=\"fields-group\">\n{}\n</div>\n",
                email_toggle(view.locale, "end_of_support", checked, true)
            ));
        }
        let mut input = Input::new(
            SETTINGS_OBJECT_NAME,
            "notification_emails.software_updates",
            Kind::Select,
            "with_label",
        );
        input.label = simple_form::translate(
            view.locale,
            "labels.notification_emails.software_updates.label",
        )
        .map(str::to_owned);
        input.collection = SOFTWARE_UPDATE_LEVELS
            .iter()
            .map(|value| {
                (
                    simple_form::translate(
                        view.locale,
                        &format!("labels.notification_emails.software_updates.{value}"),
                    )
                    .unwrap_or_default()
                    .to_owned(),
                    (*value).to_owned(),
                )
            })
            .collect();
        input.value = Some(level.to_owned());
        privileged.push_str(&format!(
            "<div class=\"fields-group\">\n{}\n</div>\n",
            simple_form::render(&input)
        ));
    }

    let body = format!(
        "{}\n<h2>{}</h2>\n<p class=\"hint\">{}</p>\n<div class=\"fields-group\">\n{events}</div>\n\
         <div class=\"fields-group\">\n{}\n</div>\n{privileged}",
        view.error_messages,
        escape_once_html(t(view.locale, "notifications.email_events")),
        escape_once_html(t(view.locale, "notifications.email_events_hint")),
        simple_form::render(&always),
    );

    form(view.url, FORM_ID, view.authenticity_token, &body)
}
