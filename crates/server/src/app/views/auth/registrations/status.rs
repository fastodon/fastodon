use crate::app::views::views_i18n::{t, t_with};
use crate::vendor::action_view::escape_once_html;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    Suspended,
    Disabled,
    Silenced,
    Functional,
}

impl Standing {
    fn class(self) -> &'static str {
        match self {
            Self::Suspended | Self::Disabled => "negative-hint",
            Self::Silenced => "warning-hint",
            Self::Functional => "positive-hint",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::Suspended => "user_mailer.warning.explanation.suspend",
            Self::Disabled => "user_mailer.warning.explanation.disable",
            Self::Silenced => "user_mailer.warning.explanation.silence",
            Self::Functional => "auth.status.functional",
        }
    }
}

pub struct Status<'a> {
    pub locale: &'a str,
    pub confirmed: bool,
    pub approved: bool,
    pub moved_to_acct: Option<&'a str>,
    pub standing: Standing,
    pub confirmation_link: &'a str,
    pub cancel_migration_link: &'a str,
    pub view_strikes_link: &'a str,
    pub has_strikes: bool,
    pub warnings: &'a [String],
}

fn banner(body: String) -> String {
    format!("<div class=\"flash-message warning\">\n{body}</div>\n")
}

pub fn render(view: &Status<'_>) -> String {
    let mut out = String::new();

    if !view.confirmed {
        out.push_str(&banner(format!(
            "{}\n{}\n",
            escape_once_html(t(view.locale, "auth.status.confirming")),
            view.confirmation_link
        )));
    } else if !view.approved {
        out.push_str(&banner(format!(
            "{}\n",
            escape_once_html(t(view.locale, "auth.status.pending"))
        )));
    } else if let Some(acct) = view.moved_to_acct {
        out.push_str(&banner(format!(
            "{}\n{}\n",
            escape_once_html(&t_with(
                view.locale,
                "auth.status.redirecting_to",
                &[("acct", acct)]
            )),
            view.cancel_migration_link
        )));
    }

    out.push_str(&format!(
        "<h2 class=\"heading-medium\">{}</h2>\n<p class=\"hint\">\n<span class=\"{}\">{}</span>\n</p>\n",
        escape_once_html(t(view.locale, "auth.status.account_status")),
        view.standing.class(),
        escape_once_html(t(view.locale, view.standing.key()))
    ));

    out.push_str(&view.warnings.concat());
    out.push('\n');

    if view.has_strikes {
        out.push_str(&format!(
            "<hr class=\"spacer\">\n<p class=\"muted-hint\">\n{}\n</p>\n",
            view.view_strikes_link
        ));
    }

    out.push_str("<hr class=\"spacer\">\n");
    out
}
