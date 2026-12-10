//! `Admin::Settings::DiscoveryHelper`, used by the External settings page.

use crate::app::views::views_i18n::t;
use crate::vendor::action_view::escape_once_html;

pub fn authorized_fetch_warning_hint_text(
    locale: &str,
    authorized_fetch_overridden: bool,
) -> Option<String> {
    authorized_fetch_overridden.then(|| {
        escape_once_html(t(
            locale,
            "admin.settings.security.authorized_fetch_overridden_hint",
        ))
    })
}

pub fn authorized_fetch_hint_text(locale: &str) -> String {
    escape_once_html(t(locale, "admin.settings.security.authorized_fetch_hint"))
}

pub fn authorized_fetch_recommended_value(
    authorized_fetch_overridden: bool,
) -> Option<&'static str> {
    authorized_fetch_overridden.then_some("overridden")
}
