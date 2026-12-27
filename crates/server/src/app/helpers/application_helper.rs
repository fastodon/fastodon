use crate::app::lib::oauth_scope::{ParseError, Scope};
use crate::config::env::Env;
use crate::config::propshaft::{material_symbol_path, phosphor_icon_path, Assets};
use crate::vendor::action_view::{self, AttrValue};
use crate::vendor::inline_svg;
use crate::vendor::ruby_string::is_blank;
use indexmap::IndexMap;

pub const RTL_LOCALES: [&str; 4] = ["ar", "ckb", "fa", "he"];
pub const APP_STORE_URL_IOS: &str =
    "https://apps.apple.com/app/mastodon-for-iphone-and-ipad/id1571998974";
pub const APP_STORE_URL_ANDROID: &str =
    "https://play.google.com/store/apps/details?id=org.joinmastodon.android";

pub fn locale_direction(locale: &str) -> &'static str {
    if RTL_LOCALES.contains(&locale) {
        "rtl"
    } else {
        "ltr"
    }
}

pub fn title(site_title: &str, production: bool) -> String {
    if production {
        site_title.to_owned()
    } else {
        format!("{site_title} (Dev)")
    }
}

pub fn html_title(page_title: Option<&str>, title: &str) -> String {
    [page_title, Some(title)]
        .into_iter()
        .flatten()
        .filter(|part| !is_blank(part))
        .collect::<Vec<_>>()
        .join(" - ")
}

pub fn html_classes(
    supplied: Option<&str>,
    system_font: Option<bool>,
    system_scrollbars: Option<bool>,
    reduce_motion: Option<bool>,
    locale: &str,
) -> String {
    let mut classes = Vec::new();
    push_present(&mut classes, supplied);
    if system_font == Some(true) {
        classes.push("system-font");
    }
    if system_scrollbars != Some(true) {
        classes.push("custom-scrollbars");
    }
    classes.push(if reduce_motion == Some(true) {
        "reduce-motion"
    } else {
        "no-reduce-motion"
    });
    if locale_direction(locale) == "rtl" {
        classes.push("rtl");
    }
    classes.join(" ")
}

pub fn body_classes(supplied: Option<&str>) -> String {
    supplied
        .filter(|value| !is_blank(value))
        .unwrap_or("")
        .to_owned()
}

pub fn storage_host_var(env: &Env) -> Option<&str> {
    ["S3_ALIAS_HOST", "S3_CLOUDFRONT_HOST", "AZURE_ALIAS_HOST"]
        .into_iter()
        .find_map(|name| env.get(name).map(String::as_str))
}

pub fn storage_host(env: &Env) -> String {
    format!("https://{}", storage_host_var(env).unwrap_or(""))
}

pub fn storage_host_present(env: &Env) -> bool {
    storage_host_var(env).is_some_and(|host| !is_blank(host))
}

pub fn quote_wrap(text: &str, line_width: usize, break_sequence: &str) -> String {
    let width = line_width.saturating_sub(2);
    word_wrap(text, width, "\n")
        .split('\n')
        .map(|line| format!("> {line}"))
        .collect::<Vec<_>>()
        .join(break_sequence)
}

pub fn word_wrap(text: &str, line_width: usize, break_sequence: &str) -> String {
    let mut lines = Vec::new();
    for source_line in text.split('\n') {
        let mut remaining = source_line;
        while remaining.chars().count() > line_width && line_width > 0 {
            let mut boundary = None;
            for (byte, ch) in remaining.char_indices() {
                if remaining[..byte].chars().count() > line_width {
                    break;
                }
                if ch.is_whitespace() {
                    boundary = Some(byte);
                }
            }
            let Some(boundary) = boundary else {
                break;
            };
            lines.push(remaining[..boundary].trim_end().to_owned());
            remaining = remaining[boundary..].trim_start();
        }
        lines.push(remaining.to_owned());
    }
    lines.join(break_sequence)
}

pub fn permitted_initial_visibility(
    default_privacy: Option<&str>,
    requested: Option<&str>,
) -> Option<String> {
    let mut allowed = vec!["public", "unlisted", "private", "direct"];
    if let Some(default) = default_privacy.filter(|value| !is_blank(value)) {
        if let Some(index) = allowed.iter().position(|value| *value == default) {
            allowed.drain(..=index);
        }
    }
    requested
        .filter(|requested| allowed.contains(requested))
        .map(str::to_owned)
}

pub fn copyable_input(extra_attributes: &[(&str, &str)]) -> String {
    copyable_input_with(
        &extra_attributes
            .iter()
            .map(|&(key, value)| (key, AttrValue::str(value)))
            .collect::<Vec<_>>(),
    )
}

pub fn copyable_input_with(extra_attributes: &[(&str, AttrValue)]) -> String {
    let mut attributes: Vec<(String, AttrValue)> = vec![
        ("type".to_owned(), AttrValue::str("text")),
        ("maxlength".to_owned(), AttrValue::str("999")),
        ("spellcheck".to_owned(), AttrValue::str("false")),
        ("readonly".to_owned(), AttrValue::Boolean(true)),
    ];
    for (key, value) in extra_attributes {
        match attributes.iter_mut().find(|(name, _)| name == key) {
            Some(existing) => existing.1 = value.clone(),
            None => attributes.push(((*key).to_owned(), value.clone())),
        }
    }
    action_view::void("input", &attributes)
}

pub fn within_authorization_flow(recognized_controller: Option<&str>) -> bool {
    recognized_controller == Some("oauth/authorizations")
}

pub fn grouped_scopes(scopes: &[&str]) -> Result<Vec<Scope>, ParseError> {
    let mut grouped: IndexMap<String, Scope> = IndexMap::new();
    for raw in scopes {
        let scope = Scope::parse(raw)?;
        let key = scope.key();
        if let Some(existing) = grouped.get_mut(&key) {
            existing.merge_assign(&scope)?;
        } else {
            grouped.insert(key, scope);
        }
    }
    Ok(grouped.into_values().collect())
}

pub fn opengraph(property: &str, content: &str) -> String {
    action_view::void(
        "meta",
        &[
            ("content".to_owned(), AttrValue::str(content)),
            ("property".to_owned(), AttrValue::str(property)),
        ],
    )
}

/// `ApplicationHelper#html_attributes`. `theme_color` is `page_theme_color(theme)`; nothing
/// sets `content_for(:force_theme_color)`, so it is `theme_color(theme)`.
pub fn html_attributes(
    locale: &str,
    classes: &str,
    contrast: &str,
    color_scheme: &str,
    theme_color: Option<&str>,
) -> IndexMap<&'static str, String> {
    let mut result = IndexMap::new();
    result.insert("lang", locale.to_owned());
    result.insert("class", classes.to_owned());
    result.insert("data-contrast", parameterize(contrast));
    result.insert("data-color-scheme", parameterize(color_scheme));
    if let Some(theme_color) = theme_color {
        result.insert("data-theme-color", parameterize(theme_color));
    }
    if color_scheme == "auto" {
        result.insert("data-system-theme", "true".to_owned());
    }
    result
}

pub fn interrelationships_icon(
    assets: &Assets,
    following: bool,
    followed_by: bool,
    locale: &str,
) -> Option<String> {
    let (icon, class) = match (following, followed_by, locale_direction(locale)) {
        (true, true, _) => ("sync_alt", "active passive"),
        (true, false, "ltr") => ("arrow_right_alt", "active"),
        (true, false, _) => ("arrow_left_alt", "active"),
        (false, true, "ltr") => ("arrow_left_alt", "passive"),
        (false, true, _) => ("arrow_right_alt", "passive"),
        _ => return None,
    };
    Some(material_symbol_with(assets, icon, Some(class), &[], true))
}

pub fn custom_emoji_tag(
    shortcode: &str,
    original_url: &str,
    static_url: &str,
    full_original_url: &str,
    full_static_url: &str,
    autoplay: bool,
) -> String {
    let attributes: Vec<(String, AttrValue)> = if autoplay {
        vec![
            ("class".to_owned(), AttrValue::str("emojione")),
            ("alt".to_owned(), AttrValue::Str(format!(":{shortcode}:"))),
            ("src".to_owned(), AttrValue::str(original_url)),
        ]
    } else {
        vec![
            ("class".to_owned(), AttrValue::str("emojione custom-emoji")),
            ("alt".to_owned(), AttrValue::Str(format!(":{shortcode}"))),
            (
                "data-original".to_owned(),
                AttrValue::str(full_original_url),
            ),
            ("data-static".to_owned(), AttrValue::str(full_static_url)),
            ("src".to_owned(), AttrValue::str(static_url)),
        ]
    };
    image_tag(&attributes)
}

fn image_tag(attributes: &[(String, AttrValue)]) -> String {
    let rendered = action_view::void("img", attributes);
    format!("{} />", rendered.trim_end_matches('>'))
}

pub fn render_initial_state(serialized_json: &str) -> String {
    let escaped = crate::vendor::active_support_json::escape_generated(serialized_json);
    format!("<script id=\"initial-state\" type=\"application/json\">{escaped}</script>")
}

pub async fn render_initial_state_presenter(
    serializer: &crate::app::serializers::initial_state_serializer::InitialStateSerializer,
    presenter: &crate::app::presenters::initial_state_presenter::InitialStatePresenter,
    pool: &sqlx::PgPool,
    software_update_url: &str,
    runtime_version: &crate::support::version::GemVersion,
) -> crate::error::AppResult<String> {
    let json = serializer
        .serialize(presenter, pool, software_update_url, runtime_version)
        .await?
        .to_string();
    Ok(render_initial_state(&json))
}

pub fn friendly_number_to_human(number: i64, locale: &str) -> Option<String> {
    crate::vendor::number_helper::number_to_human_for_locale(
        number,
        locale,
        crate::vendor::number_helper::HumanProfile::Significant,
    )
}

pub fn cdn_host(env: &Env) -> Option<&str> {
    crate::config::env::get(env, "CDN_HOST")
}

pub fn cdn_host_present(env: &Env) -> bool {
    crate::config::env::presence(env, "CDN_HOST").is_some()
}

pub fn label_for_scope(scope: &str, description: &action_view::Content) -> String {
    let danger = if crate::models::session_activation::DEFAULT_SCOPES
        .split(' ')
        .any(|default| default == scope)
    {
        "scope-danger"
    } else {
        ""
    };

    let samp = action_view::content_tag(
        "samp",
        Some(&action_view::Content::text(scope)),
        &[("class".to_owned(), AttrValue::str(danger))],
    );
    let span = action_view::content_tag(
        "span",
        Some(description),
        &[("class".to_owned(), AttrValue::str("hint"))],
    );

    action_view::safe_join(
        &[
            action_view::Content::safe(samp),
            action_view::Content::safe(span),
        ],
        "",
    )
}

pub fn can(policy_answer: Option<bool>) -> bool {
    policy_answer.unwrap_or(false)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConditionalLink {
    Link,
    SpanFromOptions,
    Span,
}

pub fn conditional_link_to_branch(
    condition: bool,
    current_page: bool,
    block_given: bool,
) -> ConditionalLink {
    if condition && !current_page {
        ConditionalLink::Link
    } else if block_given {
        ConditionalLink::SpanFromOptions
    } else {
        ConditionalLink::Span
    }
}

pub fn conditional_link_to(
    condition: bool,
    current_page: bool,
    name: &str,
    href: &str,
    html_options: &[(&str, &str)],
) -> String {
    let attributes: Vec<(String, AttrValue)> = html_options
        .iter()
        .map(|(key, value)| ((*key).to_owned(), AttrValue::str(*value)))
        .collect();

    match conditional_link_to_branch(condition, current_page, false) {
        ConditionalLink::Link => {
            action_view::link_to(Some(&action_view::Content::text(name)), href, &attributes)
        }
        _ => action_view::content_tag("span", Some(&action_view::Content::text(name)), &attributes),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoginTarget {
    pub path: String,
    pub post: bool,
}

pub fn link_to_login_target(
    omniauth_only: bool,
    omniauthable: bool,
    providers: &[String],
    session_path: &str,
    omniauth_authorize_path: impl Fn(&str) -> String,
) -> LoginTarget {
    if omniauth_only && omniauthable && providers.len() == 1 {
        return LoginTarget {
            path: omniauth_authorize_path(&providers[0]),
            post: true,
        };
    }

    LoginTarget {
        path: session_path.to_owned(),
        post: false,
    }
}

pub fn provider_sign_in_label(
    display_name: Option<&str>,
    translation: Option<&str>,
    provider: &str,
) -> String {
    if let Some(name) = display_name.filter(|name| !is_blank(name)) {
        return name.to_owned();
    }
    if let Some(translated) = translation {
        return translated.to_owned();
    }
    ruby_capitalize(provider.strip_suffix("_oauth2").unwrap_or(provider))
}

pub fn provider_sign_in_link(label: &str, href: &str, provider: &str) -> String {
    action_view::link_to(
        Some(&action_view::Content::text(label)),
        href,
        &[
            (
                "class".to_owned(),
                AttrValue::Str(format!("btn button-{provider}")),
            ),
            ("method".to_owned(), AttrValue::str("post")),
        ],
    )
}

fn ruby_capitalize(value: &str) -> String {
    let mut chars = value.chars();
    match chars.next() {
        None => String::new(),
        Some(first) => {
            let rest: String = chars.collect();
            format!(
                "{}{}",
                first.to_uppercase(),
                crate::vendor::ruby_string::downcase(&rest)
            )
        }
    }
}

pub fn material_symbol(assets: &Assets, icon: &str) -> String {
    material_symbol_with(assets, icon, None, &[], true)
}

pub fn material_symbol_with(
    assets: &Assets,
    icon: &str,
    class: Option<&str>,
    data: &[(String, String)],
    whitespace: bool,
) -> String {
    let mut classes = vec!["icon".to_owned(), format!("material-{icon}")];
    classes.extend(
        class
            .unwrap_or_default()
            .split_ascii_whitespace()
            .map(str::to_owned),
    );

    let rendered = match assets.material_symbol(icon) {
        Some(source) => inline_svg::generate_html_from(
            source,
            &inline_svg::Transformations {
                class: Some(&classes.join(" ")),
                data,
                ..inline_svg::Transformations::default()
            },
        ),
        None => svg_not_found_placeholder(&material_symbol_path(icon)),
    };

    format!("{rendered}{}", if whitespace { " " } else { "" })
}

/// `phosphor_icon(icon)`.
pub fn phosphor_icon(assets: &Assets, icon: &str) -> String {
    phosphor_icon_with(assets, icon, None, true)
}

/// `phosphor_icon(icon, class:, whitespace:)`: `inline_svg_tag("regular/#{icon}.svg")`
/// hidden from assistive technology.
pub fn phosphor_icon_with(
    assets: &Assets,
    icon: &str,
    class: Option<&str>,
    whitespace: bool,
) -> String {
    let mut classes = vec!["icon".to_owned(), format!("phosphor-{icon}")];
    classes.extend(
        class
            .unwrap_or_default()
            .split_ascii_whitespace()
            .map(str::to_owned),
    );

    let rendered = match assets.phosphor_icon(icon) {
        Some(source) => inline_svg::generate_html_from(
            source,
            &inline_svg::Transformations {
                aria_hidden: Some("true"),
                class: Some(&classes.join(" ")),
                ..inline_svg::Transformations::default()
            },
        ),
        None => svg_not_found_placeholder(&phosphor_icon_path(icon)),
    };

    format!("{rendered}{}", if whitespace { " " } else { "" })
}

pub fn emptyphaunt(assets: &Assets) -> String {
    inline_svg_tag(assets, "elephant_ui.svg")
}

pub fn inline_svg_tag(assets: &Assets, filename: &str) -> String {
    inline_svg_tag_with(assets, filename, &inline_svg::Transformations::default())
}

/// `inline_svg_tag(filename, **options)`.
pub fn inline_svg_tag_with(
    assets: &Assets,
    filename: &str,
    transformations: &inline_svg::Transformations<'_>,
) -> String {
    match assets.read(filename) {
        Some(source) => inline_svg::generate_html_from(source, transformations),
        None => svg_not_found_placeholder(filename),
    }
}

fn svg_not_found_placeholder(filename: &str) -> String {
    let hint = if filename.ends_with(".svg") {
        ""
    } else {
        "(Try adding .svg to your filename) "
    };
    format!(
        "<svg><!-- SVG file not found: '{}' {hint}--></svg>",
        action_view::escape_once_html(filename)
    )
}

pub fn recent_tag_usage_count(people: i64, locale: &str) -> Option<String> {
    crate::vendor::number_helper::number_with_delimiter_for_locale(people, locale)
}

pub fn recent_tag_usage_window(today: chrono::NaiveDate) -> (chrono::NaiveDate, chrono::NaiveDate) {
    (today - chrono::Duration::days(2), today)
}

pub fn prerender_custom_emojis(
    html: &crate::app::lib::text_formatter::SafeHtml,
    custom_emojis: &[crate::app::lib::emoji_formatter::CustomEmoji],
    prefers_autoplay: bool,
) -> crate::app::lib::text_formatter::SafeHtml {
    let options = crate::app::lib::emoji_formatter::Options {
        animate: prefers_autoplay,
        ..Default::default()
    };
    crate::app::lib::emoji_formatter::format(html, custom_emojis, &options)
}

pub fn mascot_url(
    mascot_file_url: Option<&str>,
    vite: &crate::vendor::vite_ruby::Config,
    manifest: &crate::vendor::vite_ruby::Manifest,
    config: &crate::app::helpers::routing_helper::AssetConfig,
    routes: &crate::config::Routes,
) -> Result<String, crate::app::helpers::routing_helper::Error> {
    let source = match mascot_file_url {
        Some(url) => url.to_owned(),
        None => crate::app::helpers::routing_helper::frontend_asset_path(
            "images/elephant_ui_plane.svg",
            None,
            vite,
            manifest,
            config,
        )?,
    };
    crate::app::helpers::routing_helper::full_asset_url(&source, config, routes)
}

pub async fn recent_tag_users(
    pool: &sqlx::PgPool,
    tag_id: i64,
) -> crate::error::AppResult<Vec<i64>> {
    Ok(sqlx::query_scalar::<_, i64>(
        "SELECT statuses.account_id FROM statuses \
         INNER JOIN statuses_tags ON statuses.id = statuses_tags.status_id \
         INNER JOIN accounts ON accounts.id = statuses.account_id \
         WHERE statuses.deleted_at IS NULL \
           AND statuses_tags.tag_id = $1 \
           AND statuses.visibility = 0 \
           AND accounts.suspended_at IS NULL AND accounts.requested_deletion_at IS NULL \
           AND accounts.silenced_at IS NULL \
         ORDER BY statuses.id DESC LIMIT 3",
    )
    .bind(tag_id)
    .fetch_all(pool)
    .await?)
}

pub async fn single_user_owner(pool: &sqlx::PgPool) -> crate::error::AppResult<Option<i64>> {
    Ok(sqlx::query_scalar::<_, i64>(
        "SELECT id FROM accounts \
         WHERE domain IS NULL AND suspended_at IS NULL AND requested_deletion_at IS NULL AND id >= 1 \
         ORDER BY id ASC LIMIT 1",
    )
    .fetch_optional(pool)
    .await?)
}

pub async fn web_settings_data(
    pool: &sqlx::PgPool,
    user_id: i64,
) -> crate::error::AppResult<serde_json::Value> {
    let data = crate::models::web::setting::Setting::find_by_user(pool, user_id)
        .await?
        .and_then(|setting| setting.data);

    Ok(data.unwrap_or_else(|| serde_json::json!({})))
}

pub fn initial_state_text(title: Option<&str>, text: Option<&str>, url: Option<&str>) -> String {
    [title, text, url]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" ")
}

fn parameterize(value: &str) -> String {
    let mut result = String::new();
    let mut separator = false;
    for character in value.chars().flat_map(char::to_lowercase) {
        if character.is_alphanumeric() {
            if separator && !result.is_empty() {
                result.push('-');
            }
            separator = false;
            result.push(character);
        } else {
            separator = true;
        }
    }
    result
}

fn push_present<'a>(out: &mut Vec<&'a str>, value: Option<&'a str>) {
    if let Some(value) = value.filter(|value| !is_blank(value)) {
        out.push(value);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn class_order_and_nil_truthiness_match_the_helper() {
        assert_eq!(
            html_classes(Some("page"), Some(true), None, None, "ar"),
            "page system-font custom-scrollbars no-reduce-motion rtl"
        );
    }

    #[test]
    fn default_privacy_removes_it_and_everything_more_public() {
        assert_eq!(
            permitted_initial_visibility(Some("unlisted"), Some("public")),
            None
        );
        assert_eq!(
            permitted_initial_visibility(Some("unlisted"), Some("private")),
            Some("private".into())
        );
    }
}
