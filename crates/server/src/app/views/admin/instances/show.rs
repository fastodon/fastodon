use crate::app::views::admin::instances::FAILURE_THRESHOLD_DAYS;
use crate::app::views::views_i18n::{t, t_count, t_with};
use crate::vendor::action_view::{self, escape_once_html, AttrValue};
use crate::vendor::ruby_string::is_blank;
use crate::vendor::simple_form::{self, Form, Input, Kind, Record};

pub const NOTE_OBJECT_NAME: &str = "instance_moderation_note";

pub const NOTE_DOM_CLASS: &str = "instance_moderation_note";

pub const NOTE_CONTENT_SIZE_LIMIT: i64 = 2_000;

pub struct Availability<'a> {
    pub date_title: &'a str,
    pub failing: bool,
}

pub enum Delivery<'a> {
    Unavailable {
        since: &'a str,
        restart_link: &'a str,
    },
    Healthy {
        stop_link: &'a str,
    },
    Failing {
        days: i64,
        clear_link: &'a str,
        stop_link: &'a str,
    },
}

pub struct Show<'a> {
    pub locale: &'a str,
    pub domain: &'a str,
    pub persisted: bool,
    pub can_view_dashboard: bool,
    pub dashboard: &'a str,
    pub limited_federation: bool,
    pub policy_list: Option<&'a str>,
    /// The subscription link of the block, when moderation subscriptions are enabled and the
    /// block has one.
    pub moderation_subscription_link: Option<&'a str>,
    /// The rendered `admin/moderation_suggestions/_moderation_suggestions`, when the domain has
    /// advisories.
    pub advisories: Option<&'a str>,
    pub private_comment: Option<&'a str>,
    pub public_comment: Option<&'a str>,
    pub domain_block_links: &'a str,
    pub domain_allow_links: &'a str,
    pub action_logs: &'a [String],
    pub view_all_logs_link: &'a str,
    pub notes: &'a [String],
    pub note_form_url: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub note_content: Option<&'a str>,
    pub note_autofocus: bool,
    pub note_error_messages: &'a str,
    pub note_errors: &'a dyn Fn(&str) -> Vec<String>,
    pub availability: &'a [Availability<'a>],
    pub delivery: Option<&'a Delivery<'a>>,
    pub purge_link: Option<&'a str>,
}

pub fn page_title(domain: &str) -> String {
    format!("{}\n", escape_once_html(domain))
}

fn row(label: &str, value: &str) -> String {
    format!("<tr>\n<th>{label}</th>\n<td>{value}</td>\n</tr>\n")
}

pub fn render(view: &Show<'_>) -> String {
    let mut out = String::new();

    if view.can_view_dashboard {
        if view.persisted {
            out.push_str(view.dashboard);
            out.push('\n');
        } else {
            out.push_str(&format!(
                "<p>\n{}\n</p>\n",
                escape_once_html(t(view.locale, "admin.instances.unknown_instance"))
            ));
        }
    }

    if let Some(advisories) = view.advisories {
        out.push_str(&format!(
            "<hr class=\"spacer\">\n<div class=\"applications-list__item\">\n\
             <div class=\"announcements-list__item__title\">{}</div>\n{advisories}\n</div>\n",
            escape_once_html(t(view.locale, "admin.instances.advisories.title"))
        ));
    }

    out.push_str("<hr class=\"spacer\">\n");
    out.push_str(&format!(
        "<h3>{}</h3>\n",
        escape_once_html(t(view.locale, "admin.instances.content_policies.title"))
    ));

    if view.limited_federation {
        out.push_str(&format!(
            "<p>{}</p>\n{}",
            t(
                view.locale,
                "admin.instances.content_policies.limited_federation_mode_description_html"
            ),
            view.domain_allow_links
        ));
    } else {
        out.push_str(&format!(
            "<p>{}</p>\n",
            t(
                view.locale,
                "admin.instances.content_policies.description_html"
            )
        ));
        if let Some(policies) = view.policy_list {
            let subscription = view
                .moderation_subscription_link
                .map(|link| {
                    row(
                        &escape_once_html(t(
                            view.locale,
                            "admin.instances.content_policies.moderation_subscription",
                        )),
                        link,
                    )
                })
                .unwrap_or_default();
            out.push_str(&format!(
                "<div class=\"table-wrapper\">\n<table class=\"table horizontal-table\">\n<tbody>\n\
                 {}{}{}{subscription}</tbody>\n</table>\n</div>\n",
                row(
                    &escape_once_html(t(view.locale, "admin.instances.content_policies.comment")),
                    &escape_once_html(view.private_comment.unwrap_or_default())
                ),
                row(
                    &escape_once_html(t(view.locale, "admin.instances.content_policies.reason")),
                    &escape_once_html(view.public_comment.unwrap_or_default())
                ),
                row(
                    &escape_once_html(t(view.locale, "admin.instances.content_policies.policy")),
                    policies
                ),
            ));
        }
        out.push_str(view.domain_block_links);
    }

    if view.persisted {
        out.push_str("<hr class=\"spacer\">\n");
        out.push_str(&format!(
            "<h3>{}</h3>\n",
            escape_once_html(t(view.locale, "admin.instances.audit_log.title"))
        ));
        if view.action_logs.is_empty() {
            out.push_str(&format!(
                "<p>{}</p>\n",
                escape_once_html(t(view.locale, "accounts.nothing_here"))
            ));
        } else {
            out.push_str(&format!(
                "<div class=\"report-notes\">\n{}\n</div>\n{}\n",
                view.action_logs.concat(),
                view.view_all_logs_link
            ));
        }
    }

    out.push_str("<hr class=\"spacer\">\n");

    if !is_blank(view.domain) {
        out.push_str(&format!(
            "<h3 id=\"instance-notes\">{}</h3>\n<p>{}</p>\n<div class=\"report-notes\">\n{}\n</div>\n",
            escape_once_html(t(view.locale, "admin.instances.moderation_notes.title")),
            t(
                view.locale,
                "admin.instances.moderation_notes.description_html"
            ),
            view.notes.concat(),
        ));

        let mut content = Input::new(NOTE_OBJECT_NAME, "content", Kind::Text, "default");
        // `validates :content, presence: true`
        content.required_class_only = true;
        content.show_label = false;
        content.value = view.note_content.map(str::to_owned);
        content.errors = (view.note_errors)("content");
        content.input_html = vec![
            (
                "placeholder".to_owned(),
                AttrValue::str(t(
                    view.locale,
                    "admin.instances.moderation_notes.placeholder",
                )),
            ),
            (
                "maxlength".to_owned(),
                AttrValue::Str(NOTE_CONTENT_SIZE_LIMIT.to_string()),
            ),
            ("rows".to_owned(), AttrValue::str("6")),
            (
                "autofocus".to_owned(),
                AttrValue::Boolean(view.note_autofocus),
            ),
        ];

        let body = format!(
            "{}\n<div class=\"field-group\">\n{}\n</div>\n<div class=\"actions\">\n{}\n</div>\n",
            view.note_error_messages,
            simple_form::render(&content),
            simple_form::button(
                "button",
                t(view.locale, "admin.instances.moderation_notes.create"),
                "submit"
            ),
        );

        out.push_str(&simple_form::form_for(
            &Form {
                record: Record::Model {
                    dom_class: NOTE_DOM_CLASS,
                    persisted_id: None,
                },
                as_name: None,
                url: view.note_form_url,
                html: Vec::new(),
                authenticity_token: view.authenticity_token,
            },
            &body,
        ));
    }

    if view.persisted {
        out.push_str("<hr class=\"spacer\">\n");
        out.push_str(&format!(
            "<h3>{}</h3>\n<p>\n{}\n</p>\n",
            escape_once_html(t(view.locale, "admin.instances.availability.title")),
            t_count(
                view.locale,
                "admin.instances.availability.description_html",
                FAILURE_THRESHOLD_DAYS,
            ),
        ));

        let graphic: String = view
            .availability
            .iter()
            .map(|day| {
                format!(
                    "{}\n",
                    action_view::tag(
                        "li",
                        None,
                        &[
                            (
                                "class".to_owned(),
                                AttrValue::List(vec![
                                    "availability-indicator__graphic__item".to_owned(),
                                    if day.failing { "negative" } else { "neutral" }.to_owned(),
                                ]),
                            ),
                            ("title".to_owned(), AttrValue::str(day.date_title)),
                        ],
                    )
                )
            })
            .collect();

        let hint = match view.delivery {
            Some(Delivery::Unavailable {
                since,
                restart_link,
            }) => format!(
                "<span class=\"negative-hint\">\n{}\n{restart_link}\n</span>\n",
                escape_once_html(&t_with(
                    view.locale,
                    "admin.instances.availability.failure_threshold_reached",
                    &[("date", since)],
                ))
            ),
            Some(Delivery::Healthy { stop_link }) => format!(
                "<span class=\"positive-hint\">\n{}\n{stop_link}\n</span>\n",
                escape_once_html(t(
                    view.locale,
                    "admin.instances.availability.no_failures_recorded"
                ))
            ),
            Some(Delivery::Failing {
                days,
                clear_link,
                stop_link,
            }) => format!(
                "<span class=\"negative-hint\">\n{}\n<span>{clear_link}</span>\n\
                 <span>{stop_link}</span>\n</span>\n",
                escape_once_html(&t_count(
                    view.locale,
                    "admin.instances.availability.failures_recorded",
                    *days,
                ))
            ),
            None => String::new(),
        };

        out.push_str(&format!(
            "<div class=\"availability-indicator\">\n\
             <ul class=\"availability-indicator__graphic\">\n{graphic}</ul>\n\
             <div class=\"availability-indicator__hint\">\n{hint}</div>\n</div>\n"
        ));

        if let Some(purge) = view.purge_link {
            out.push_str(&format!(
                "<p>{}</p>\n{purge}\n",
                t(view.locale, "admin.instances.purge_description_html")
            ));
        }
    }

    out
}
