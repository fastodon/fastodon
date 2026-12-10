use crate::app::helpers::application_helper::material_symbol;
use crate::app::views::views_i18n::{t, t_with};
use crate::config::propshaft::Assets;
use crate::vendor::action_view::{escape_once_html, AttrValue};
use crate::vendor::ruby_datetime::{localized_date, localized_datetime};
use crate::vendor::simple_form::{self, Form, Input, Kind, Record};

pub const OBJECT_NAME: &str = "appeal";
pub const DOM_CLASS: &str = "appeal";
pub const TEXT_LENGTH_LIMIT: usize = 2_000;

pub struct Appeal<'a> {
    pub persisted: bool,
    pub rejected: bool,
    /// When the appeal is approved or rejected and `can?(:show, @appeal)`: the handling
    /// moderator's username (if the account exists) and `admin_account_path` for them.
    pub handled_by: Option<(Option<&'a str>, &'a str)>,
    pub created_at: chrono::NaiveDateTime,
    pub text: &'a str,
    pub formatted_text: &'a str,
    pub account_username: &'a str,
    pub account_link: &'a str,
    pub avatar_url: &'a str,
}

pub struct Show<'a> {
    pub locale: &'a str,
    pub action: &'a str,
    pub overruled: bool,
    pub created_at: chrono::NaiveDateTime,
    pub card: &'a str,
    pub target_username: &'a str,
    pub target_link: &'a str,
    pub report: Option<(i64, &'a str)>,
    pub appeal: &'a Appeal<'a>,
    pub can_appeal: bool,
    pub appeal_url: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub assets: &'a Assets,
    pub appeal_errors: &'a [String],
}

pub fn page_title(view: &Show<'_>) -> String {
    format!(
        "{}\n",
        escape_once_html(&t_with(
            view.locale,
            "disputes.strikes.title",
            &[
                (
                    "action",
                    t(
                        view.locale,
                        &format!("disputes.strikes.title_actions.{}", view.action)
                    )
                ),
                ("date", &localized_date(view.created_at.date(), view.locale)),
            ],
        ))
    )
}

pub struct HeadingActions<'a> {
    pub approve_url: Option<&'a str>,
    pub reject_url: Option<&'a str>,
}

pub fn heading_actions(view: &Show<'_>, actions: &HeadingActions<'_>) -> String {
    if !view.appeal.persisted {
        return String::new();
    }
    let mut out = String::new();
    if let Some(url) = actions.approve_url {
        out.push_str(&format!(
            "{}\n",
            crate::vendor::action_view::link_to(
                Some(&crate::vendor::action_view::Content::text(t(
                    view.locale,
                    "disputes.strikes.approve_appeal"
                ))),
                url,
                &[
                    ("method".to_owned(), AttrValue::str("post")),
                    ("class".to_owned(), AttrValue::str("button")),
                ],
            )
        ));
    }
    if let Some(url) = actions.reject_url {
        out.push_str(&format!(
            "{}\n",
            crate::vendor::action_view::link_to(
                Some(&crate::vendor::action_view::Content::text(t(
                    view.locale,
                    "disputes.strikes.reject_appeal"
                ))),
                url,
                &[
                    ("method".to_owned(), AttrValue::str("post")),
                    (
                        "class".to_owned(),
                        AttrValue::str("button button--destructive")
                    ),
                ],
            )
        ));
    }
    out
}

fn detail(header: &str, content: String) -> String {
    format!(
        "<div class=\"report-header__details__item\">\n\
         <div class=\"report-header__details__item__header\">\n<strong>{}</strong>\n</div>\n\
         <div class=\"report-header__details__item__content\">\n{content}</div>\n</div>\n",
        escape_once_html(header)
    )
}

fn timestamp(locale: &str, at: chrono::NaiveDateTime) -> String {
    let formatted = localized_datetime(at, locale);
    format!(
        "<time class=\"formatted\" datetime=\"{}\" title=\"{}\">{}</time>\n",
        crate::vendor::ruby_datetime::naive_time_iso8601(at),
        escape_once_html(&formatted),
        escape_once_html(&formatted)
    )
}

pub fn render(view: &Show<'_>) -> String {
    let mut out = String::new();

    if view.overruled {
        out.push_str(&format!(
            "<p class=\"hint\">\n<span class=\"positive-hint\">\n{}\n&nbsp;\n{}\n</span>\n</p>\n",
            material_symbol(view.assets, "check"),
            escape_once_html(t(view.locale, "disputes.strikes.appeal_approved"))
        ));
    } else if view.appeal.persisted && view.appeal.rejected {
        out.push_str(&format!(
            "<p class=\"hint\">\n<span class=\"negative-hint\">\n{}\n&nbsp;\n{}\n</span>\n</p>\n",
            material_symbol(view.assets, "close"),
            escape_once_html(t(view.locale, "disputes.strikes.appeal_rejected"))
        ));
    }

    let mut details = String::new();
    details.push_str(&detail(
        t(view.locale, "disputes.strikes.created_at"),
        timestamp(view.locale, view.created_at),
    ));
    details.push_str(&detail(
        t(view.locale, "disputes.strikes.recipient"),
        format!(
            "{}\n",
            crate::vendor::action_view::link_to(
                Some(&crate::vendor::action_view::Content::text(
                    view.target_username
                )),
                view.target_link,
                &[("class".to_owned(), AttrValue::str("table-action-link"))],
            )
        ),
    ));
    let action_title = t(
        view.locale,
        &format!("user_mailer.warning.title.{}", view.action),
    );
    details.push_str(&detail(
        t(view.locale, "disputes.strikes.action_taken"),
        if view.overruled {
            format!("<del>{}</del>\n", escape_once_html(action_title))
        } else {
            format!("{}\n", escape_once_html(action_title))
        },
    ));
    if let Some((report_id, report_url)) = view.report {
        details.push_str(&detail(
            t(view.locale, "disputes.strikes.associated_report"),
            format!(
                "{}\n",
                crate::vendor::action_view::link_to(
                    Some(&crate::vendor::action_view::Content::text(t_with(
                        view.locale,
                        "admin.reports.report",
                        &[("id", &report_id.to_string())],
                    ))),
                    report_url,
                    &[("class".to_owned(), AttrValue::str("table-action-link"))],
                )
            ),
        ));
    }
    if view.appeal.persisted {
        details.push_str(&detail(
            t(view.locale, "disputes.strikes.appeal_submitted_at"),
            timestamp(view.locale, view.appeal.created_at),
        ));
    }
    if let Some((username, url)) = view.appeal.handled_by {
        // `link_to nil, url` shows the url.
        details.push_str(&detail(
            t(view.locale, "disputes.strikes.appeal_handled_by"),
            format!(
                "{}\n",
                crate::vendor::action_view::link_to(
                    Some(&crate::vendor::action_view::Content::text(
                        username.unwrap_or(url)
                    )),
                    url,
                    &[],
                )
            ),
        ));
    }

    out.push_str(&format!(
        "<div class=\"report-header\">\n<div class=\"report-header__card\">\n{}\n</div>\n\
         <div class=\"report-header__details\">\n{details}</div>\n</div>\n<hr class=\"spacer\">\n",
        view.card
    ));

    if view.appeal.persisted {
        out.push_str(&format!(
            "<h3>{}</h3>\n<div class=\"report-notes\">\n<div class=\"report-notes__item\">\n\
             <img class=\"report-notes__item__avatar\" src=\"{}\" />\n\
             <div class=\"report-notes__item__header\">\n<span class=\"username\">\n{}\n</span>\n\
             <time class=\"relative-formatted\" datetime=\"{}\" title=\"{}\">\n{}\n</time>\n</div>\n\
             <div class=\"report-notes__item__content\">\n{}\n</div>\n</div>\n</div>\n",
            escape_once_html(t(view.locale, "disputes.strikes.appeal")),
            escape_once_html(view.appeal.avatar_url),
            crate::vendor::action_view::link_to(
                Some(&crate::vendor::action_view::Content::text(
                    view.appeal.account_username
                )),
                view.appeal.account_link,
                &[] as &[(String, AttrValue)],
            ),
            crate::vendor::ruby_datetime::naive_time_iso8601(view.appeal.created_at),
            escape_once_html(
                &view
                    .appeal
                    .created_at
                    .and_utc()
                    .format("%Y-%m-%d %H:%M:%S UTC")
                    .to_string()
            ),
            escape_once_html(&localized_date(
                view.appeal.created_at.date(),
                view.locale
            )),
            view.appeal.formatted_text
        ));
    } else if view.can_appeal {
        // `appeals.text` is a text column, so simple_form renders a textarea.
        let mut input = Input::new(OBJECT_NAME, "text", Kind::Text, "with_label");
        input.label = simple_form::translate(view.locale, "labels.appeal.text").map(str::to_owned);
        input.hint = simple_form::translate(view.locale, "hints.appeal.text").map(str::to_owned);
        input.value = Some(view.appeal.text.to_owned());
        input.input_html = vec![(
            "maxlength".to_owned(),
            AttrValue::Str(TEXT_LENGTH_LIMIT.to_string()),
        )];
        input.errors = view.appeal_errors.to_vec();
        // `Appeal` validates the presence of `text`; with browser validations off,
        // simple_form marks it required without the attribute.
        input.required_class_only = true;

        let body = format!(
            "<div class=\"fields-group\">\n{}\n</div>\n<div class=\"actions\">\n{}\n</div>\n",
            simple_form::render(&input),
            simple_form::button(
                "button",
                t(view.locale, "disputes.strikes.appeals.submit"),
                "submit"
            )
        );

        out.push_str(&format!(
            "<h3>{}</h3>\n{}",
            escape_once_html(t(view.locale, "disputes.strikes.appeals.submit")),
            simple_form::form_for(
                &Form {
                    record: Record::Model {
                        dom_class: DOM_CLASS,
                        persisted_id: None,
                    },
                    as_name: None,
                    url: view.appeal_url,
                    html: Vec::new(),
                    authenticity_token: view.authenticity_token,
                },
                &body,
            )
        ));
    }

    out
}
