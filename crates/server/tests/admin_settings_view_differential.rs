use std::collections::HashMap;

use chrono::DateTime;
use mastodon::app::helpers::authorized_fetch_helper::Mode;
use mastodon::app::views::admin::settings;
use mastodon::app::views::admin::settings::appearance::Upload;
use mastodon::config::{Env, RailsEnv};
use mastodon::models::site_upload::SiteUpload;
use mastodon::vendor::psych::Value as YamlValue;

#[derive(serde::Deserialize)]
struct Page {
    body: String,
    page_title: String,
    heading: String,
}

fn oracle() -> HashMap<String, Page> {
    serde_json::from_str(include_str!("fixtures/admin_settings.json")).expect("fixture parses")
}

/// The harness's `render_navigation` inside the links partial's wrapper.
const LINKS: &str =
    "<div class=\"content__heading__tabs\">\n<ul id=\"navigation\">NAVIGATION</ul></div>\n";

fn none(_: &str) -> Vec<String> {
    Vec::new()
}

/// The generator's stored upload, with the URL and delete path `settings_controller` gives it.
fn upload(id: i64, var: &str, style: Option<&str>) -> Upload<'static> {
    let record = SiteUpload {
        id,
        blurhash: None,
        created_at: DateTime::UNIX_EPOCH.naive_utc(),
        file_content_type: Some("image/png".to_owned()),
        file_file_name: Some(format!("{var}.png")),
        file_file_size: Some(100),
        file_updated_at: DateTime::from_timestamp(1_700_000_000, 0).map(|at| at.naive_utc()),
        meta: None,
        updated_at: DateTime::UNIX_EPOCH.naive_utc(),
        var: var.to_owned(),
    };
    let options =
        mastodon::config::paperclip::resolve(&Env::new(), RailsEnv::Test, "/srv/mastodon");
    Upload {
        url: Box::leak(record.file_url(&options, style).into_boxed_str()),
        delete_path: Box::leak(format!("/admin/site_uploads/{id}").into_boxed_str()),
        assets: crate::support::views::assets_without_role(),
    }
}

fn themes() -> Vec<(String, Vec<String>)> {
    let themes = mastodon::app::lib::themes::Themes::load_default().expect("themes.yml loads");
    themes
        .names()
        .iter()
        .map(|name| (name.clone(), themes.available_theme_colors(name).to_vec()))
        .collect()
}

#[test]
fn the_admin_settings_pages_match_the_haml_oracle() {
    let cases = oracle();

    for (key, title_key) in [
        ("about", settings::about::TITLE_KEY),
        ("appearance", settings::appearance::TITLE_KEY),
        ("branding", settings::branding::TITLE_KEY),
        ("content_retention", settings::content_retention::TITLE_KEY),
        ("crawlers", settings::crawlers::TITLE_KEY),
        ("discovery", settings::discovery::TITLE_KEY),
        ("external", settings::external::TITLE_KEY),
        ("registrations", settings::registrations::TITLE_KEY),
    ] {
        let page = &cases[key];
        assert_eq!(
            settings::page_title("en", title_key),
            page.page_title,
            "{key}"
        );
        assert_eq!(settings::heading("en", LINKS), page.heading, "{key}");
    }

    assert_eq!(
        settings::about::render(&settings::about::Show {
            locale: "en",
            url: "/admin/settings/about",
            authenticity_token: None,
            site_extended_description: "Long description",
            show_domain_blocks: "disabled",
            show_domain_blocks_rationale: "disabled",
            status_page_url: "",
            site_terms: "Terms",
            status_page_placeholder: "https://status.cb6e6126.ngrok.io",
            admin_rules_path: "/admin/rules",
            error_messages: "",
            errors: &none,
        }),
        cases["about"].body
    );

    let themes = themes();
    let mascot = upload(2, "mascot", None);
    for (key, theme, theme_color, custom_css, mascot) in [
        ("appearance", "default", "lime", "body {}", None),
        ("appearance_with_mascot", "default", "", "", Some(&mascot)),
        ("appearance_unknown_theme", "retired", "lime", "", None),
    ] {
        assert_eq!(
            settings::appearance::render(&settings::appearance::Show {
                locale: "en",
                url: "/admin/settings/appearance",
                authenticity_token: None,
                theme,
                themes: &themes,
                theme_color,
                custom_css,
                mascot,
                error_messages: "",
                errors: &none,
            }),
            cases[key].body,
            "{key}"
        );
    }

    assert_eq!(
        settings::content_retention::render(&settings::content_retention::Show {
            locale: "en",
            url: "/admin/settings/content_retention",
            authenticity_token: None,
            media_cache_retention_period: "7",
            backups_retention_period: "7",
            content_cache_retention_period: "",
            error_messages: "",
            errors: &none,
        }),
        cases["content_retention"].body
    );

    for (key, min_age, postpone, approved_registrations, captcha_available) in [
        ("registrations", "16", true, true, true),
        ("registrations_no_captcha", "", false, false, false),
    ] {
        assert_eq!(
            settings::registrations::render(&settings::registrations::Show {
                locale: "en",
                url: "/admin/settings/registrations",
                authenticity_token: None,
                min_age,
                registrations_mode: "approved",
                require_invite_text: false,
                postpone_confirmation_emails: postpone,
                approved_registrations,
                captcha_available,
                captcha_enabled: false,
                closed_registrations_message: "",
                error_messages: "",
                errors: &none,
            }),
            cases[key].body,
            "{key}"
        );
    }

    assert_eq!(
        settings::branding::render(&settings::branding::Show {
            locale: "en",
            url: "/admin/settings/branding",
            authenticity_token: None,
            site_title: "Mastodon",
            site_contact_username: "admin",
            site_contact_email: "admin@example.test",
            site_short_description: "Short",
            thumbnail_description: "",
            landing_page: "trends",
            thumbnail: None,
            favicon: None,
            app_icon: None,
            error_messages: "",
            errors: &none,
        }),
        cases["branding"].body
    );

    let thumbnail = upload(1, "thumbnail", Some("@1x"));
    let app_icon = upload(3, "app_icon", Some("48"));
    let favicon = upload(4, "favicon", Some("48"));
    assert_eq!(
        settings::branding::render(&settings::branding::Show {
            locale: "en",
            url: "/admin/settings/branding",
            authenticity_token: None,
            site_title: "Mastodon",
            site_contact_username: "admin",
            site_contact_email: "admin@example.test",
            site_short_description: "Short",
            thumbnail_description: "Thumb",
            landing_page: "about",
            thumbnail: Some(&thumbnail),
            favicon: Some(&favicon),
            app_icon: Some(&app_icon),
            error_messages: "",
            errors: &none,
        }),
        cases["branding_with_uploads"].body
    );

    assert_eq!(
        settings::discovery::render(&settings::discovery::Show {
            locale: "en",
            url: "/admin/settings/discovery",
            authenticity_token: None,
            trends: true,
            trendable_by_default: false,
            local_live_feed_access: "public",
            remote_live_feed_access: "public",
            local_topic_feed_access: "public",
            remote_topic_feed_access: "public",
            bootstrap_timeline_accounts: "",
            profile_directory: true,
            wrapstodon: true,
            error_messages: "",
            errors: &none,
        }),
        cases["discovery"].body
    );

    // The rendered mode is `authorized_fetch_mode` of the stored setting and `AUTHORIZED_FETCH`.
    for (key, env, setting) in [
        ("external", None, YamlValue::Str("none".to_owned())),
        ("external_legacy_setting", None, YamlValue::Bool(true)),
        ("external_unset", None, YamlValue::Null),
        (
            "external_overridden",
            Some("false"),
            YamlValue::Str("none".to_owned()),
        ),
    ] {
        assert_eq!(
            settings::external::render(&settings::external::Show {
                locale: "en",
                url: "/admin/settings/external",
                authenticity_token: None,
                opt_in_server_directory: true,
                opt_in_server_recommendation: false,
                allow_referrer_origin: false,
                activity_api_enabled: true,
                peers_api_enabled: true,
                authorized_fetch: Mode::resolve(env, &setting),
                authorized_fetch_overridden: env.is_some(),
                error_messages: "",
                errors: &none,
            }),
            cases[key].body,
            "{key}"
        );
    }

    for (key, custom_robots, noindex, override_robots_setting) in [
        ("crawlers", "User-agent: *\nDisallow: /", false, true),
        ("crawlers_hidden", "", true, false),
    ] {
        assert_eq!(
            settings::crawlers::render(&settings::crawlers::Show {
                locale: "en",
                url: "/admin/settings/crawlers",
                authenticity_token: None,
                override_robots: true,
                override_robots_setting,
                custom_robots,
                noindex,
                error_messages: "",
                errors: &none,
            }),
            cases[key].body,
            "{key}"
        );
    }
}
