use crate::app::helpers::application_helper::material_symbol;
use crate::app::views::views_i18n::{t, t_with};
use crate::config::propshaft::Assets;
use crate::vendor::action_view::escape_once_html;
use crate::vendor::ruby_datetime::localized_datetime;

pub struct Session<'a> {
    pub locale: &'a str,
    pub user_agent: &'a str,
    pub assets: &'a Assets,
    pub device: &'a str,
    pub browser: &'a str,
    pub platform: &'a str,
    pub ip: &'a str,
    pub updated_at: chrono::NaiveDateTime,
    pub current: bool,
    pub revoke_link: Option<&'a str>,
}

pub fn description(locale: &str, browser: &str, platform: &str) -> String {
    let name = |scope: &str, value: &str| {
        let translated = t(locale, &format!("sessions.{scope}.{value}"));
        if translated.is_empty() {
            value.to_owned()
        } else {
            translated.to_owned()
        }
    };
    t_with(
        locale,
        "sessions.description",
        &[
            ("browser", &escape_once_html(&name("browsers", browser))),
            ("platform", &escape_once_html(&name("platforms", platform))),
        ],
    )
}

pub fn render(view: &Session<'_>) -> String {
    let activity = if view.current {
        format!(
            "{}\n",
            escape_once_html(t(view.locale, "sessions.current_session"))
        )
    } else {
        let formatted = localized_datetime(view.updated_at, view.locale);
        format!(
            "<time class=\"time-ago\" datetime=\"{}\" title=\"{}\">{}</time>\n",
            crate::vendor::ruby_datetime::naive_time_iso8601(view.updated_at),
            escape_once_html(&formatted),
            escape_once_html(&formatted)
        )
    };

    let revoke = view
        .revoke_link
        .map(|link| format!("{link}\n"))
        .unwrap_or_default();

    format!(
        "<tr>\n<td>\n<span title=\"{}\">{}&nbsp;\n{}</span>\n</td>\n\
         <td>\n<samp>{}</samp>\n</td>\n<td>\n{activity}</td>\n<td>\n{revoke}</td>\n</tr>\n",
        escape_once_html(view.user_agent),
        material_symbol(view.assets, view.device),
        description(view.locale, view.browser, view.platform),
        escape_once_html(view.ip)
    )
}
