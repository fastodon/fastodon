//! `admin/accounts/moderation_actions/new.html.haml`: the moderation action form of an account,
//! optionally from a report.

use crate::app::helpers::application_helper::material_symbol;
use crate::app::views::admin::accounts::moderation_actions::actions_text_box::{
    self, ActionsTextBox,
};
use crate::app::views::admin::accounts::moderation_actions::{COMBINED_TYPES, OBJECT_NAME};
use crate::app::views::views_i18n::{self, t, t_with};
use crate::config::propshaft::Assets;
use crate::error::AppResult;
use crate::vendor::action_view::{escape_once_html, AttrValue};
use crate::vendor::simple_form::{self, Form, Input, Kind, Record};

pub const TITLE_KEY: &str = "admin.account_actions.title";

pub struct Preset<'a> {
    pub id: i64,
    /// `[title.presence, truncate(text)].compact.join(' - ')`.
    pub label: &'a str,
    pub action_category: &'a str,
}

/// The report of `params[:report_id]`.
pub struct Report<'a> {
    pub id: i64,
    pub status_count: i64,
    pub spam: bool,
    /// The rule texts, when it is a violation report naming rules (`@report.violation? &&
    /// @report.rule_ids.present?`).
    pub violated_rules: Option<&'a [String]>,
}

pub struct New<'a> {
    pub locale: &'a str,
    pub assets: &'a Assets,
    pub local_domain: &'a str,
    pub authenticity_token: Option<&'a str>,
    /// `params[:account_id]`.
    pub account_id: &'a str,
    pub pretty_acct: &'a str,
    pub local: bool,
    pub suspended_locally: bool,
    pub silenced: bool,
    /// `params[:report_id]` and `params[:type]`, when present.
    pub report_id: Option<&'a str>,
    pub type_param: Option<&'a str>,
    pub report: Option<Report<'a>>,
    pub presets: &'a [Preset<'a>],
    /// The attributes of `@account_action`.
    pub action_type: Option<&'a str>,
    pub hidden_report_id: Option<&'a str>,
    pub send_email_notification: bool,
    pub include_statuses: bool,
    pub include_rule_violations: bool,
    pub warning_preset_id: Option<&'a str>,
    pub text: Option<&'a str>,
}

pub struct Rendered {
    pub body: String,
    pub page_title: String,
    pub heading: String,
}

fn title(view: &New<'_>) -> String {
    escape_once_html(&t_with(
        view.locale,
        TITLE_KEY,
        &[("acct", view.pretty_acct)],
    ))
}

/// `user_mailer.warning.explanation.<key>` for the type select's `data-strike-card`. A type
/// without a key reads the whole explanation Hash, which the data attribute renders as JSON.
fn strike_card(view: &New<'_>, kind: &str) -> String {
    let key = match kind {
        "delete" => Some("delete_statuses"),
        "mark_as_sensitive" => Some("mark_statuses_as_sensitive"),
        "sensitive" | "silence" | "suspend" | "disable" => Some(kind),
        _ => None,
    };
    match key {
        Some(key) => t_with(
            view.locale,
            &format!("user_mailer.warning.explanation.{key}"),
            &[("instance", view.local_domain)],
        ),
        None => views_i18n::subtree(view.locale, "user_mailer.warning.explanation")
            .map(|tree| views_i18n::subtree_json(&tree))
            .unwrap_or_default(),
    }
}

/// `account_actions_button_collection`, rendered by `f.input :type, as: :select`.
fn type_select(view: &New<'_>) -> String {
    let types: &[&str] = if view.report_id.is_some() {
        &COMBINED_TYPES
    } else {
        &crate::models::admin_account_action::TYPES
    };
    let mut input = Input::new(OBJECT_NAME, "type", Kind::Select, "default");
    input.include_blank = false;
    input.input_html = vec![("form".to_owned(), AttrValue::str("action_type"))];
    input.collection = types
        .iter()
        .map(|kind| {
            (
                t(
                    view.locale,
                    &format!("admin.warning_presets.dropdown.{kind}"),
                )
                .to_owned(),
                (*kind).to_owned(),
            )
        })
        .collect();
    input.option_html = types
        .iter()
        .map(|kind| {
            vec![
                (
                    "data-button-label".to_owned(),
                    AttrValue::str(t(
                        view.locale,
                        &format!("admin.account_actions.types.{kind}"),
                    )),
                ),
                (
                    "data-strike-card".to_owned(),
                    AttrValue::str(strike_card(view, kind)),
                ),
            ]
        })
        .collect();
    input.value = view.action_type.map(str::to_owned);
    simple_form::render(&input)
}

fn boolean(view: &New<'_>, attribute: &str, checked: bool, id: Option<&str>) -> String {
    let mut input = Input::new(OBJECT_NAME, attribute, Kind::Boolean, "with_label");
    input.label = Some(simple_form::label_translation(
        view.locale,
        &[OBJECT_NAME],
        None,
        attribute,
        &simple_form::humanize(attribute),
    ));
    input.hint = simple_form::translate_from_namespace(
        view.locale,
        "hints",
        &[OBJECT_NAME],
        None,
        attribute,
    )
    .map(str::to_owned);
    input.checked = checked;
    if let Some(id) = id {
        input.input_html = vec![("id".to_owned(), AttrValue::str(id))];
    }
    format!(
        "<div class=\"fields-group\">\n{}\n</div>\n",
        simple_form::render(&input)
    )
}

/// The strike card preview of the selected type: the explanation the warning e-mail opens with.
fn explanation(view: &New<'_>) -> AppResult<String> {
    let options = [("instance", view.local_domain)];
    Ok(match view.type_param {
        Some(kind) => views_i18n::translate_with(
            view.locale,
            &format!("user_mailer.warning.explanation.{kind}"),
            &options,
        )?,
        // `t "user_mailer.warning.explanation."` is the Hash, shown as `Hash#inspect`.
        None => escape_once_html(
            &views_i18n::subtree(view.locale, "user_mailer.warning.explanation")
                .map(|tree| views_i18n::subtree_inspect(&tree))
                .unwrap_or_default(),
        ),
    })
}

fn submit_label(view: &New<'_>) -> AppResult<String> {
    Ok(match view.type_param {
        Some(kind) => {
            views_i18n::translate(view.locale, &format!("admin.account_actions.types.{kind}"))?
        }
        None => escape_once_html(
            &views_i18n::subtree(view.locale, "admin.account_actions.types")
                .map(|tree| views_i18n::subtree_inspect(&tree))
                .unwrap_or_default(),
        ),
    })
}

fn presets(view: &New<'_>) -> String {
    let label = escape_once_html(
        simple_form::translate(view.locale, "labels.admin_account_action.warning_preset_id")
            .unwrap_or_default(),
    );
    let back_link = escape_once_html(
        simple_form::translate(
            view.locale,
            "labels.admin_account_action.canned_response_back_link",
        )
        .unwrap_or_default(),
    );
    let filters = format!(
        "<div class=\"filters\">\n<div class=\"input with_block_label\">\n<label>{label}</label>\n</div>\n\
         <div class=\"back-link\">\n<a href=\"/admin/warning_presets\">{back_link}\n</a>{}\n</div>\n</div>\n",
        material_symbol(view.assets, "chevron_right"),
    );
    let hint = |key: &str| {
        escape_once_html(
            simple_form::translate(view.locale, &format!("hints.admin_account_action.{key}"))
                .unwrap_or_default(),
        )
    };
    if view.presets.is_empty() {
        return format!(
            "{filters}<span class=\"hint\">{}</span>\n<hr class=\"spacer\">\n",
            hint("warning_preset_explanation")
        );
    }
    let mut select = Input::new(OBJECT_NAME, "warning_preset_id", Kind::Select, "default");
    select.include_blank = true;
    select.input_html = vec![("id".to_owned(), AttrValue::str("presets_dropdown"))];
    select.collection = view
        .presets
        .iter()
        .map(|preset| (preset.label.to_owned(), preset.id.to_string()))
        .collect();
    select.option_html = view
        .presets
        .iter()
        .map(|preset| {
            vec![(
                "data-type".to_owned(),
                AttrValue::str(preset.action_category),
            )]
        })
        .collect();
    select.value = view.warning_preset_id.map(str::to_owned);
    format!(
        "{filters}<div class=\"input with_block_label\">\n<span class=\"hint\">{}</span>\n</div>\n\
         <div class=\"fields-group\">\n{}\n</div>\n",
        hint("warning_preset"),
        simple_form::render(&select),
    )
}

fn mail_content(view: &New<'_>) -> AppResult<String> {
    let acct = escape_once_html(view.pretty_acct);
    let mut out = format!(
        "<hr class=\"spacer\">\n<h3>{}</h3>\n{}<div id=\"mail-content\">\n<h2 class=\"spacer\"></h2>\n\
         <p class=\"hint\">{}</p>\n<div id=\"data-action-strike-card\">\n\
         <div class=\"strike-card preview\"{}>\n<p>{}</p>\n</div>\n<hr class=\"spacer\">\n</div>\n",
        escape_once_html(t(view.locale, "admin.account_actions.notification_title")),
        boolean(view, "send_email_notification", view.send_email_notification, None),
        t_with(
            view.locale,
            "admin.reports.summary.preview_preamble_html",
            &[("acct", &acct)],
        ),
        if view.type_param == Some("none") {
            " hidden"
        } else {
            ""
        },
        explanation(view)?,
    );
    out.push_str(&presets(view));

    let mut text = Input::new(OBJECT_NAME, "text", Kind::Text, "with_block_label");
    text.label = Some(simple_form::label_translation(
        view.locale,
        &[OBJECT_NAME],
        None,
        "text",
        &simple_form::humanize("text"),
    ));
    text.hint = Some(escape_once_html(
        simple_form::translate(view.locale, "hints.admin_account_action.text").unwrap_or_default(),
    ));
    text.value = view.text.map(str::to_owned);
    out.push_str(&format!(
        "<div class=\"fields-group\">\n{}\n</div>\n",
        simple_form::render(&text)
    ));

    if view.report_id.is_some() {
        out.push_str("<hr class=\"spacer\">\n");
        out.push_str(&boolean(
            view,
            "include_statuses",
            view.include_statuses,
            Some("include_statuses"),
        ));
        if let Some(rules) = view
            .report
            .as_ref()
            .and_then(|report| report.violated_rules)
        {
            out.push_str(&boolean(
                view,
                "include_rule_violations",
                view.include_rule_violations,
                None,
            ));
            out.push_str("<ul class=\"strike-card__rules\" id=\"include_rule_violations\">\n");
            for rule in rules {
                out.push_str(&format!(
                    "<li>\n<span class=\"strike-card__rules__text\">{}</span>\n</li>\n",
                    escape_once_html(rule)
                ));
            }
            out.push_str("</ul>\n");
        }
        out.push_str("<hr class=\"spacer\">\n");
    }
    out.push_str("</div>\n");
    Ok(out)
}

pub fn render(view: &New<'_>) -> AppResult<Rendered> {
    let mut banner = String::new();
    if view.suspended_locally {
        banner.push_str(&format!(
            "<div class=\"flash-message alert\">\n{}\n</div>\n",
            escape_once_html(t(view.locale, "admin.account_actions.already_suspended"))
        ));
    } else if view.silenced {
        banner.push_str(&format!(
            "<div class=\"flash-message warn\">\n{}\n</div>\n",
            escape_once_html(t(view.locale, "admin.account_actions.already_silenced"))
        ));
    }

    let mut body = String::new();
    if view.report_id.is_some() {
        let mut report = Input::new(OBJECT_NAME, "report_id", Kind::Hidden, "default");
        report.value = view.hidden_report_id.map(str::to_owned);
        body.push_str(&simple_form::render(&report));
    }
    body.push('\n');
    if let (Some(raw_report_id), Some(report)) = (view.report_id, view.report.as_ref()) {
        let report_id = escape_once_html(raw_report_id);
        let path = escape_once_html(&format!(
            "/admin/reports/{}",
            crate::config::routes::escape_segment(raw_report_id)
        ));
        body.push_str(&format!(
            "<div class=\"fields-group\">\n<p>{}</p>\n</div>\n",
            crate::vendor::i18n::interpolate(
                &views_i18n::t_count(
                    view.locale,
                    "admin.reports.summary.account_action_preamble_html",
                    report.status_count,
                ),
                &[
                    ("report", report_id.as_str()),
                    ("report_path", path.as_str())
                ],
            )
        ));
    }
    body.push_str(&format!(
        "<div id=\"data-action-text-box\">\n{}\n</div>\n",
        actions_text_box::render(&ActionsTextBox {
            locale: view.locale,
            assets: view.assets,
            pretty_acct: view.pretty_acct,
            local: view.local,
            type_param: view.type_param,
            report: view.report.as_ref().map(|report| actions_text_box::Report {
                id: report.id,
                spam: report.spam,
            }),
        })
    ));
    if view.local {
        body.push_str(&mail_content(view)?);
    }
    let cancel_path = match view.report_id {
        Some(report_id) => format!(
            "/admin/reports/{}",
            crate::config::routes::escape_segment(report_id)
        ),
        None => "/admin/accounts".to_owned(),
    };
    body.push_str(&format!(
        "<div class=\"actions\">\n<a class=\"button button-secondary\" href=\"{}\">{}</a>\n\
         <button class=\"button\" type=\"submit\">{}</button>\n</div>\n",
        escape_once_html(&cancel_path),
        escape_once_html(t(view.locale, "admin.reports.cancel")),
        submit_label(view)?,
    ));

    let url = format!(
        "/admin/accounts/{}/moderation_action",
        crate::config::routes::escape_segment(view.account_id)
    );
    let form = simple_form::form_for(
        &Form {
            record: Record::Model {
                dom_class: OBJECT_NAME,
                persisted_id: None,
            },
            as_name: None,
            url: &url,
            html: vec![("id".to_owned(), AttrValue::str("action_type"))],
            authenticity_token: view.authenticity_token,
        },
        &body,
    );
    Ok(Rendered {
        body: format!("{banner}{form}"),
        page_title: format!("{}\n", title(view)),
        heading: format!(
            "<div class=\"moderation-action-header\">\n<h1>{}</h1>\n{}\n</div>\n",
            title(view),
            type_select(view),
        ),
    })
}
