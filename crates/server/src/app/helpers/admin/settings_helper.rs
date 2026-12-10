use crate::vendor::i18n::interpolate;
use crate::vendor::ruby_string::is_blank;

use crate::error::{AppError, AppResult};
use crate::models::concerns::browser_detection::Detection;
use crate::vendor::action_view::{self, AttrValue, Content};

pub use crate::vendor::i18n::Translations;

#[derive(Debug, Clone, Copy)]
pub struct LoginActivity<'a> {
    pub success: bool,
    pub authentication_method: &'a str,
    pub provider: Option<&'a str>,
    pub ip: &'a str,
    pub user_agent: &'a str,
}

pub fn captcha_available(secret_key: Option<&str>, site_key: Option<&str>) -> bool {
    secret_key.is_some_and(|key| !is_blank(key)) && site_key.is_some_and(|key| !is_blank(key))
}

pub fn login_activity_title(
    activity: LoginActivity<'_>,
    translations: &Translations,
) -> AppResult<String> {
    let detection = Detection::new(Some(activity.user_agent))
        .map_err(|error| AppError::Internal(error.to_string()))?;
    let method = if activity.authentication_method == "omniauth" {
        translations.text(&["auth", "providers", activity.provider.unwrap_or_default()])
    } else {
        translations.text(&[
            "login_activities",
            "authentication_methods",
            activity.authentication_method,
        ])
    };
    let browser = translations.text_or(
        &["sessions", "browsers", detection.browser()],
        detection.browser(),
    );
    let platform = translations.text_or(
        &["sessions", "platforms", detection.platform()],
        detection.platform(),
    );
    let browser_description = interpolate(
        &translations.text(&["sessions", "description"]),
        &[("browser", &browser), ("platform", &platform)],
    );
    let target = |value: &str, title: Option<&str>| {
        let mut attributes = vec![("class".to_owned(), AttrValue::str("target"))];
        if let Some(title) = title {
            attributes.push(("title".to_owned(), AttrValue::str(title)));
        }
        action_view::content_tag("span", Some(&Content::text(value)), &attributes)
    };
    let method = target(&method, None);
    let ip = target(activity.ip, None);
    let browser = target(&browser_description, Some(activity.user_agent));
    let key = if activity.success {
        "successful_sign_in_html"
    } else {
        "failed_sign_in_html"
    };
    Ok(interpolate(
        &translations.text(&["login_activities", key]),
        &[("method", &method), ("ip", &ip), ("browser", &browser)],
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn admin_settings_follow_the_rails_rendering_branches() {
        let root = std::path::Path::new(env!("MASTODON_WORKSPACE_ROOT"));
        let translations = Translations::load(root, "en").unwrap();
        let title = login_activity_title(
            LoginActivity {
                success: true,
                authentication_method: "password",
                provider: None,
                ip: "192.0.2.1",
                user_agent: "Mozilla/5.0 (Macintosh) Safari/1",
            },
            &translations,
        )
        .unwrap();
        assert_eq!(
            title,
            "Successful sign-in with <span class=\"target\">password</span> from <span class=\"target\">192.0.2.1</span> (<span class=\"target\" title=\"Mozilla/5.0 (Macintosh) Safari/1\">Safari on macOS</span>)"
        );
        let fallback = Translations::load(root, "missing").unwrap();
        let failed = login_activity_title(
            LoginActivity {
                success: false,
                authentication_method: "omniauth",
                provider: Some("saml"),
                ip: "2001:db8::1",
                user_agent: "Firefox/1",
            },
            &fallback,
        )
        .unwrap();
        assert_eq!(
            failed,
            "Failed sign-in attempt with <span class=\"target\">SAML</span> from <span class=\"target\">2001:db8::1</span> (<span class=\"target\" title=\"Firefox/1\">Firefox on Firefox OS</span>)"
        );
        assert!(captcha_available(Some("secret"), Some("site")));
        assert!(!captcha_available(Some(" "), Some("site")));
        assert!(!captcha_available(None, Some("site")));
    }
}
