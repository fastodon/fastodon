use std::collections::HashMap;

use mastodon::app::controllers::settings::preferences::posting_defaults_controller::{
    split_default_privacy, split_default_privacy_discoverable,
};
use mastodon::app::views::settings::preferences::appearance::{self, Appearance};
use mastodon::app::views::settings::preferences::notifications::{self, Notifications};
use mastodon::app::views::settings::preferences::other::{self, Other};
use mastodon::app::views::settings::preferences::posting_defaults::{self, PostingDefaults};

#[derive(serde::Deserialize)]
struct Page {
    body: String,
    page_title: String,
    heading_actions: String,
}

fn oracle() -> HashMap<String, Page> {
    serde_json::from_str(include_str!("fixtures/settings_preferences.json"))
        .expect("fixture parses")
}

const ERROR_MESSAGES: &str = "<div class=\"errors-stub\"></div>\n";

fn languages() -> Vec<(String, String)> {
    ["en", "fr", "ja"]
        .into_iter()
        .map(|code| (format!("native-{code}"), code.to_owned()))
        .collect()
}

#[test]
fn the_settings_preferences_other_page_matches_the_haml_oracle() {
    let cases = oracle();

    let page = &cases["other"];
    assert_eq!(other::page_title("en"), page.page_title);
    assert_eq!(other::heading_actions("en"), page.heading_actions);
    assert_eq!(
        other::render(&Other {
            locale: "en",
            url: "/settings/preferences/other",
            authenticity_token: None,
            error_messages: ERROR_MESSAGES,
            aggregate_reblogs: true,
            languages: &languages(),
            chosen_languages: &[],
        }),
        page.body
    );

    assert_eq!(
        other::render(&Other {
            locale: "en",
            url: "/settings/preferences/other",
            authenticity_token: None,
            error_messages: ERROR_MESSAGES,
            aggregate_reblogs: true,
            languages: &languages(),
            chosen_languages: &["en".to_owned(), "ja".to_owned()],
        }),
        cases["other_chosen"].body
    );
}

fn notifications_view<'a>() -> Notifications<'a> {
    Notifications {
        locale: "en",
        url: "/settings/preferences/notifications",
        authenticity_token: None,
        error_messages: ERROR_MESSAGES,
        email_events: &[true, true, false, false, true, true],
        always_send_emails: false,
        report: None,
        appeal: None,
        pending_account: None,
        trends: None,
        moderation_suggestions: None,
        end_of_support: Some(true),
        software_updates: None,
    }
}

#[test]
fn the_settings_preferences_notifications_page_matches_the_haml_oracle() {
    let cases = oracle();

    let page = &cases["notifications"];
    assert_eq!(notifications::page_title("en"), page.page_title);
    assert_eq!(notifications::heading_actions("en"), page.heading_actions);
    assert_eq!(notifications::render(&notifications_view()), page.body);

    assert_eq!(
        notifications::render(&Notifications {
            report: Some(true),
            appeal: Some(true),
            pending_account: Some(true),
            trends: Some(true),
            ..notifications_view()
        }),
        cases["notifications_admin"].body
    );

    assert_eq!(
        notifications::render(&Notifications {
            report: Some(false),
            trends: Some(false),
            ..notifications_view()
        }),
        cases["notifications_admin_opted_out"].body
    );

    // Only with `Mastodon::Feature.moderation_subscriptions_enabled?`.
    assert_eq!(
        notifications::render(&Notifications {
            moderation_suggestions: Some(true),
            ..notifications_view()
        }),
        cases["notifications_federation"].body
    );
    assert_eq!(
        notifications::render(&notifications_view()),
        cases["notifications_federation_disabled"].body
    );

    assert_eq!(
        notifications::render(&Notifications {
            software_updates: Some("critical"),
            ..notifications_view()
        }),
        cases["notifications_devops"].body
    );
}

fn posting_defaults_view<'a>() -> PostingDefaults<'a> {
    posting_defaults_view_for("public")
}

fn posting_defaults_view_for(default_privacy: &'static str) -> PostingDefaults<'static> {
    PostingDefaults {
        locale: "en",
        url: "/settings/preferences/posting_defaults",
        authenticity_token: None,
        error_messages: ERROR_MESSAGES,
        visibilities: &["public", "unlisted", "private"],
        default_privacy,
        split_default_privacy: split_default_privacy(default_privacy),
        split_default_privacy_discoverable: split_default_privacy_discoverable(default_privacy),
        default_quote_policy: "public",
        languages: &[],
        default_language: None,
        default_sensitive: false,
    }
}

#[test]
fn the_settings_preferences_posting_defaults_page_matches_the_haml_oracle() {
    let cases = oracle();
    let languages = languages();

    let page = &cases["posting_defaults"];
    assert_eq!(posting_defaults::page_title("en"), page.page_title);
    assert_eq!(
        posting_defaults::heading_actions("en"),
        page.heading_actions
    );
    assert_eq!(
        posting_defaults::render(&PostingDefaults {
            languages: &languages,
            ..posting_defaults_view()
        }),
        page.body
    );

    // A locked account's `setting_default_privacy` falls back to private.
    for case in ["posting_defaults_private", "posting_defaults_locked"] {
        assert_eq!(
            posting_defaults::render(&PostingDefaults {
                languages: &languages,
                ..posting_defaults_view_for("private")
            }),
            cases[case].body,
            "{case}"
        );
    }

    assert_eq!(
        posting_defaults::render(&PostingDefaults {
            languages: &languages,
            default_language: Some("fr"),
            ..posting_defaults_view_for("unlisted")
        }),
        cases["posting_defaults_unlisted"].body
    );
}

fn strings(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| (*value).to_owned()).collect()
}

fn appearance_view<'a>(
    themes: &'a [(String, Vec<String>)],
    ui: &'a [(String, String)],
    zones: &'a [(String, String)],
    schemes: &'a [String],
    contrasts: &'a [String],
    emoji: &'a [String],
    medias: &'a [String],
) -> Appearance<'a> {
    Appearance {
        locale: "en",
        url: "/settings/preferences/appearance",
        authenticity_token: None,
        ui_languages: ui,
        selected_locale: "en",
        time_zones: zones,
        selected_time_zone: "Etc/UTC",
        themes,
        theme: "default",
        theme_colors: &themes[0].1,
        theme_color: "indigo",
        color_schemes: schemes,
        color_scheme: "auto",
        contrasts,
        contrast: "auto",
        emoji_styles: emoji,
        emoji_style: "auto",
        display_medias: medias,
        display_media: "default",
        use_pending_items: false,
        auto_play: false,
        reduce_motion: false,
        disable_swiping: false,
        disable_hover_cards: false,
        use_system_font: false,
        use_system_scrollbars: false,
        reblog_modal: false,
        quick_boosting: false,
        use_blurhash: true,
        expand_content_warnings: false,
        advanced_layout: false,
        show_stats_in_feed: true,
        display_own_boosts: false,
        display_own_posts: true,
        delete_modal: true,
        missing_alt_text_modal: true,
        assets: crate::support::views::assets_class_first(),
    }
}

#[test]
fn the_settings_preferences_appearance_page_matches_the_haml_oracle() {
    let cases = oracle();

    let ui: Vec<(String, String)> = ["en", "fr"]
        .into_iter()
        .map(|code| (format!("native-{code}"), code.to_owned()))
        .collect();
    let zones = vec![
        ("(GMT+00:00) UTC".to_owned(), "Etc/UTC".to_owned()),
        ("(GMT+09:00) Tokyo".to_owned(), "Asia/Tokyo".to_owned()),
    ];
    // config/themes.yml: only the default theme lists colors.
    let colors = strings(&["indigo", "lime", "pink", "orange", "cyan"]);
    let one_theme = vec![("default".to_owned(), colors.clone())];
    let many_themes = vec![
        ("default".to_owned(), colors),
        ("contrast".to_owned(), Vec::new()),
        ("mastodon-light".to_owned(), Vec::new()),
    ];
    let schemes = strings(&["auto", "light", "dark"]);
    let contrasts = strings(&["auto", "high"]);
    let emoji = strings(&["auto", "native", "twemoji"]);
    let medias = strings(&["hide_all", "default", "show_all"]);

    let page = &cases["appearance"];
    assert_eq!(appearance::page_title("en"), page.page_title);
    assert_eq!(appearance::heading_actions("en"), page.heading_actions);
    assert_eq!(
        appearance::render(&appearance_view(
            &one_theme, &ui, &zones, &schemes, &contrasts, &emoji, &medias
        )),
        page.body
    );

    assert_eq!(
        appearance::render(&Appearance {
            selected_time_zone: "Asia/Tokyo",
            ..appearance_view(&one_theme, &ui, &zones, &schemes, &contrasts, &emoji, &medias)
        }),
        cases["appearance_zone"].body
    );

    assert_eq!(
        appearance::render(&appearance_view(
            &many_themes,
            &ui,
            &zones,
            &schemes,
            &contrasts,
            &emoji,
            &medias
        )),
        cases["appearance_themes"].body
    );

    assert_eq!(
        appearance::render(&Appearance {
            locale: "fr",
            selected_locale: "fr",
            ..appearance_view(&one_theme, &ui, &zones, &schemes, &contrasts, &emoji, &medias)
        }),
        cases["appearance_fr"].body
    );
}
