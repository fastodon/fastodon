use crate::models::site_upload::SiteUpload;

/// `Addressable::URI.parse("//#{local_domain}").display_uri.host`
pub fn site_hostname(local_domain: &str) -> Option<String> {
    let uri = crate::vendor::addressable_uri::Uri::parse_str(&format!("//{local_domain}")).ok()?;
    uri.display_uri().ok()?.host().map(str::to_owned)
}

pub fn description_for_sign_up(
    invited_by_username: Option<&str>,
    invited_prefix: &str,
    ordinary_prefix: &str,
    suffix: &str,
) -> String {
    let prefix = match invited_by_username {
        Some(username) => invited_prefix.replace("%{name}", username),
        None => ordinary_prefix.to_owned(),
    };
    format!("{prefix} {suffix}")
}

pub fn use_mask_icon(app_icon: Option<&SiteUpload>) -> bool {
    app_icon.is_none()
}
