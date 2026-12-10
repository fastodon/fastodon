use crate::app::views::views_i18n::{t, t_count};
use crate::vendor::action_view::{self, escape_once_html, AttrValue};
use crate::vendor::simple_form::{self, Form, Input, Kind, Record};

pub struct Show<'a> {
    pub locale: &'a str,
    pub account_card: &'a str,
    pub bio: &'a str,
    pub counters: &'a str,
    pub details: &'a str,
    pub buttons: &'a str,
    pub account: &'a str,
    pub instance_actor: bool,
    pub deleted_unblock_link: Option<&'a str>,
    pub warnings: &'a str,
    pub previous_strikes_count: i64,
    pub notes: &'a str,
    pub error_messages: &'a str,
    pub content_errors: &'a [String],
    pub authenticity_token: Option<&'a str>,
    pub target_account_id: i64,
    pub content: &'a str,
    pub autofocus: bool,
    pub invite_request: Option<&'a str>,
    pub account_link: &'a str,
    /// The name of the user's `created_by_application`, when it has one.
    pub registration_app: Option<&'a str>,
    pub discoverable: bool,
    pub trendable: bool,
    /// The `admin/accounts/trends/approval` link, when the viewer may review the account.
    pub trends_link: Option<&'a str>,
    pub follow_recommendation_suppressed: bool,
    pub follow_recommendation_link: Option<&'a str>,
}

fn row(heading: &str, value: &str, link: Option<&str>) -> String {
    let link = match link {
        Some(link) => format!("<td>\n{link}\n</td>"),
        None => "<td>\n</td>".to_owned(),
    };
    format!(
        "<tr>\n<th>{}</th>\n<td>{}</td>\n{link}\n</tr>\n",
        escape_once_html(heading),
        escape_once_html(value),
    )
}

fn plain_row(heading: &str, value: &str) -> String {
    format!(
        "<tr>\n<th>{}</th>\n<td>{}</td>\n<td></td>\n</tr>\n",
        escape_once_html(heading),
        escape_once_html(value),
    )
}

/// The rows `show.html.haml` adds after the local or remote account details.
fn account_rows(view: &Show<'_>) -> String {
    let locale = view.locale;
    let mut out = String::new();
    if let Some(name) = view.registration_app {
        out.push_str(&plain_row(
            t(locale, "admin.accounts.registration_app"),
            name,
        ));
    }
    out.push_str(&plain_row(
        t(locale, "admin.accounts.discoverable.title"),
        t(
            locale,
            if view.discoverable {
                "admin.accounts.discoverable.enabled"
            } else {
                "admin.accounts.discoverable.disabled"
            },
        ),
    ));
    out.push_str(&row(
        t(locale, "admin.accounts.trends.title"),
        t(
            locale,
            if view.trendable {
                "admin.accounts.trends.allowed"
            } else {
                "admin.accounts.trends.disallowed"
            },
        ),
        view.trends_link,
    ));
    out.push_str(&row(
        t(locale, "admin.accounts.follow_recommendations.title"),
        t(
            locale,
            if view.follow_recommendation_suppressed {
                "admin.accounts.follow_recommendations.suppressed"
            } else {
                "admin.accounts.follow_recommendations.allowed"
            },
        ),
        view.follow_recommendation_link,
    ));
    out
}

pub fn page_title(account: &str) -> String {
    format!("{}\n", escape_once_html(account))
}

fn moderation_note_form(view: &Show<'_>) -> String {
    let hidden = action_view::self_closing(
        "input",
        &[
            ("type".to_owned(), AttrValue::str("hidden")),
            (
                "value".to_owned(),
                AttrValue::Str(view.target_account_id.to_string()),
            ),
            (
                "name".to_owned(),
                AttrValue::str("account_moderation_note[target_account_id]"),
            ),
            (
                "id".to_owned(),
                AttrValue::str("account_moderation_note_target_account_id"),
            ),
        ],
    );
    let mut input = Input::new("account_moderation_note", "content", Kind::Text, "default");
    input.show_label = false;
    input.required_class_only = true;
    input.value = Some(view.content.to_owned());
    input.errors = view.content_errors.to_vec();
    input.input_html = vec![
        (
            "placeholder".to_owned(),
            AttrValue::str(t(view.locale, "admin.reports.notes.placeholder")),
        ),
        ("maxlength".to_owned(), AttrValue::str("2000")),
        ("rows".to_owned(), AttrValue::str("6")),
    ];
    if view.autofocus {
        input
            .input_html
            .push(("autofocus".to_owned(), AttrValue::Boolean(true)));
    }
    let body = format!(
        "{hidden}\n{}\n<div class=\"field-group\">\n{}\n</div>\n<div class=\"actions\">\n{}\n</div>\n",
        view.error_messages,
        simple_form::render(&input),
        simple_form::button(
            "button",
            t(view.locale, "admin.account_moderation_notes.create"),
            "submit",
        ),
    );
    simple_form::form_for(
        &Form {
            record: Record::Model {
                dom_class: "account_moderation_note",
                persisted_id: None,
            },
            as_name: None,
            url: "/admin/account_moderation_notes",
            html: Vec::new(),
            authenticity_token: view.authenticity_token,
        },
        &body,
    )
}

pub fn render(view: &Show<'_>) -> String {
    let mut out = String::new();
    if view.instance_actor {
        out.push_str(&format!(
            "<div class=\"flash-message notice\">\n<strong>{}</strong>\n</div>\n",
            escape_once_html(t(view.locale, "accounts.instance_actor_flash")),
        ));
    }
    out.push_str(view.account_card);
    out.push('\n');
    if !view.bio.is_empty() {
        out.push_str(view.bio);
        out.push('\n');
    }
    out.push_str(view.counters);
    out.push('\n');
    if let Some(link) = view.deleted_unblock_link {
        if !link.is_empty() {
            out.push_str(link);
            out.push('\n');
        }
        return out;
    }
    out.push_str("<div class=\"table-wrapper\">\n<table class=\"table inline-table\">\n<tbody>\n");
    out.push_str(view.details);
    out.push('\n');
    out.push_str(&account_rows(view));
    out.push_str("</tbody>\n</table>\n</div>\n");
    out.push_str(view.buttons);
    out.push_str("\n<hr class=\"spacer\">\n");
    if !view.warnings.is_empty() {
        out.push_str(&format!(
            "<h3>{}</h3>\n<p>{}</p>\n<div class=\"account-strikes\">\n{}\n</div>\n<hr class=\"spacer\">\n",
            escape_once_html(t(view.locale, "admin.accounts.previous_strikes")),
            t_count(
                view.locale,
                "admin.accounts.previous_strikes_description_html",
                view.previous_strikes_count,
            ),
            view.warnings,
        ));
    }
    out.push_str(&format!(
        "<h3>{}</h3>\n<p>{}</p>\n<div class=\"report-notes\">\n{}\n</div>\n",
        escape_once_html(t(view.locale, "admin.reports.notes.title")),
        t(view.locale, "admin.reports.notes_description_html"),
        view.notes,
    ));
    out.push_str(&moderation_note_form(view));
    out.push_str("<hr class=\"spacer\">\n");
    if let Some(request) = view.invite_request {
        out.push_str(&format!(
            "<div class=\"speech-bubble\">\n<div class=\"speech-bubble__bubble\">\n{}\n</div>\n<div class=\"speech-bubble__owner\">\n{}\n{}\n</div>\n</div>\n",
            escape_once_html(request),
            view.account_link,
            escape_once_html(t(view.locale, "admin.accounts.invite_request_text")),
        ));
    }
    out
}
