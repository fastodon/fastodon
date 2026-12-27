use crate::app::views::views_i18n::t;
use crate::vendor::action_view::escape_once_html;

pub enum Reporter<'a> {
    InstanceActor { hostname: &'a str },
    Local { link: &'a str },
    Remote { domain: &'a str },
}

pub enum Assignment<'a> {
    ActionTakenBy {
        link: &'a str,
    },
    Assigned {
        link: Option<&'a str>,
        action: Option<&'a str>,
    },
}

pub struct HeaderDetails<'a> {
    pub locale: &'a str,
    pub created_at_iso8601: &'a str,
    pub reporter: Reporter<'a>,
    pub application_name: Option<&'a str>,
    pub action_taken: bool,
    pub forwarded: Option<bool>,
    pub assignment: Assignment<'a>,
}

pub(super) fn detail(label: &str, content: &str) -> String {
    format!(
        "<div class=\"report-header__details__item\">\n\
         <div class=\"report-header__details__item__header\">\n<strong>{}</strong>\n</div>\n\
         <div class=\"report-header__details__item__content\">\n{content}</div>\n</div>\n",
        escape_once_html(label)
    )
}

pub fn reporter_html(reporter: &Reporter<'_>) -> String {
    match reporter {
        Reporter::InstanceActor { hostname } => format!("{}\n", escape_once_html(hostname)),
        Reporter::Local { link } => format!("{link}\n"),
        Reporter::Remote { domain } => format!("{}\n", escape_once_html(domain)),
    }
}

pub fn render(view: &HeaderDetails<'_>) -> String {
    let mut body = detail(
        t(view.locale, "admin.reports.created_at"),
        &format!(
            "<time class=\"formatted\" datetime=\"{}\"></time>\n",
            escape_once_html(view.created_at_iso8601)
        ),
    );

    body.push_str(&detail(
        t(view.locale, "admin.reports.reported_by"),
        &reporter_html(&view.reporter),
    ));

    if let Some(name) = view.application_name {
        body.push_str(&detail(
            t(view.locale, "admin.reports.reported_with_application"),
            &format!("{}\n", escape_once_html(name)),
        ));
    }

    body.push_str(&detail(
        t(view.locale, "admin.reports.status"),
        &format!(
            "{}\n",
            escape_once_html(t(
                view.locale,
                if view.action_taken {
                    "admin.reports.resolved"
                } else {
                    "admin.reports.unresolved"
                }
            ))
        ),
    ));

    if let Some(forwarded) = view.forwarded {
        body.push_str(&detail(
            t(view.locale, "admin.reports.forwarded"),
            &format!(
                "{}\n",
                escape_once_html(
                    crate::vendor::simple_form::translate(
                        view.locale,
                        if forwarded { "yes" } else { "no" },
                    )
                    .unwrap_or_default()
                )
            ),
        ));
    }

    match &view.assignment {
        Assignment::ActionTakenBy { link } => {
            body.push_str(&detail(
                t(view.locale, "admin.reports.action_taken_by"),
                &format!("{link}\n"),
            ));
        }
        Assignment::Assigned { link, action } => {
            let assigned = match link {
                Some(link) => format!("{link}\n"),
                None => format!(
                    "{}\n",
                    escape_once_html(t(view.locale, "admin.reports.no_one_assigned"))
                ),
            };
            let action = action
                .map(|action| format!("{action}\n"))
                .unwrap_or_default();
            body.push_str(&detail(
                t(view.locale, "admin.reports.assigned"),
                &format!("{assigned}\u{2014}\n{action}"),
            ));
        }
    }

    format!("<div class=\"report-header__details\">\n{body}</div>\n")
}
