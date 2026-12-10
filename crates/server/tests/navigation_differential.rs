use std::collections::HashMap;

use indexmap::IndexMap;
use mastodon::app::views::layouts::admin::{self, Admin, HeaderTags};
use mastodon::app::views::layouts::application::Layout;
use mastodon::config::navigation::{self, Context};
use mastodon::config::routes::Routes;
use mastodon::models::user_role::Privilege;
use mastodon::vendor::action_view::escape_once_html;
use mastodon::vendor::simple_navigation::{render, Request};
use serde_json::json;

fn oracle() -> HashMap<String, String> {
    serde_json::from_str(include_str!("fixtures/navigation.json")).expect("fixture parses")
}

const ALL_PRIVILEGES: [Privilege; 17] = [
    Privilege::ViewDevops,
    Privilege::ViewAuditLog,
    Privilege::ViewDashboard,
    Privilege::ManageReports,
    Privilege::ManageFederation,
    Privilege::ManageSettings,
    Privilege::ManageBlocks,
    Privilege::ManageTaxonomies,
    Privilege::ManageAppeals,
    Privilege::ManageUsers,
    Privilege::ManageInvites,
    Privilege::ManageRules,
    Privilege::ManageAnnouncements,
    Privilege::ManageCustomEmojis,
    Privilege::ManageWebhooks,
    Privilege::InviteUsers,
    Privilege::ManageRoles,
];

struct Scenario {
    privileges: Vec<Privilege>,
    uri: &'static str,
    functional: bool,
    functional_or_moved: bool,
    self_destruct: bool,
    limited: bool,
    fasp: bool,
    moderation_subscriptions: bool,
    pending: bool,
    urgent: bool,
    unsupported: bool,
}

impl Default for Scenario {
    fn default() -> Self {
        Self {
            privileges: Vec::new(),
            uri: "/",
            functional: true,
            functional_or_moved: true,
            self_destruct: false,
            limited: false,
            fasp: false,
            moderation_subscriptions: false,
            pending: false,
            urgent: false,
            unsupported: false,
        }
    }
}

fn navigation_of(scenario: &Scenario) -> String {
    let routes = Routes::new("example.test", true);
    let privileges = |privilege: Privilege| scenario.privileges.contains(&privilege);
    let context = Context {
        locale: "en",
        routes: &routes,
        assets: crate::support::views::assets_without_role(),
        self_destruct: scenario.self_destruct,
        limited_federation_mode: scenario.limited,
        fasp_enabled: scenario.fasp,
        moderation_subscriptions_enabled: scenario.moderation_subscriptions,
        software_update_url_present: true,
        software_update_pending: scenario.pending,
        software_update_urgent_pending: scenario.urgent,
        software_deprecation_unsupported: scenario.unsupported,
        user_functional: scenario.functional,
        user_functional_or_moved: scenario.functional_or_moved,
        privileges: &privileges,
    };
    render(&navigation::items(&context), &Request::new(scenario.uri))
}

fn translated(rendered: &str) -> String {
    let mut out = String::new();
    let mut rest = rendered;
    while let Some(start) = rest.find("T[") {
        out.push_str(&rest[..start]);
        let tail = &rest[start + 2..];
        let end = tail.find(']').expect("closing bracket");
        let key = &tail[..end];
        out.push_str(&escape_once_html(mastodon::app::views::views_i18n::t(
            "en", key,
        )));
        rest = &tail[end + 1..];
    }
    out.push_str(rest);
    out
}

/// Deviation: upstream's devops menu links Sidekiq's web UI and PgHero, each in its own window.
/// The port links its admin Jobs page in their place, and has no PgHero page.
const UPSTREAM_DEVOPS_ITEMS: &str = "<li id=\"sidekiq\"><a target=\"sidekiq\" href=\"/sidekiq\">\
<svg class=\"icon material-diamond\"></svg> Sidekiq</a></li>\
<li id=\"pghero\"><a target=\"pghero\" href=\"/pghero\">\
<svg class=\"icon material-database\"></svg> PgHero</a></li>";
const JOBS_ITEM: &str = "<li id=\"jobs\"><a href=\"/admin/jobs\">\
<svg class=\"icon material-smart_toy\"></svg> Jobs</a></li>";

fn assert_case(cases: &HashMap<String, String>, name: &str, scenario: Scenario) {
    let upstream = translated(&cases[name]);
    let devops = scenario.privileges.contains(&Privilege::ViewDevops);
    assert_eq!(
        upstream.contains(UPSTREAM_DEVOPS_ITEMS),
        devops,
        "{name}: upstream's Sidekiq and PgHero entries"
    );
    assert_eq!(
        navigation_of(&scenario),
        upstream.replacen(UPSTREAM_DEVOPS_ITEMS, JOBS_ITEM, 1),
        "{name}"
    );
}

#[test]
fn the_navigation_matches_the_simple_navigation_oracle() {
    let cases = oracle();

    assert_case(
        &cases,
        "navigation_admin",
        Scenario {
            privileges: ALL_PRIVILEGES.to_vec(),
            uri: "/admin/dashboard",
            ..Scenario::default()
        },
    );
    assert_case(
        &cases,
        "navigation_admin_reports",
        Scenario {
            privileges: ALL_PRIVILEGES.to_vec(),
            uri: "/admin/reports?resolved=1",
            ..Scenario::default()
        },
    );
    assert_case(
        &cases,
        "navigation_user",
        Scenario {
            uri: "/settings/preferences/other",
            ..Scenario::default()
        },
    );
    assert_case(
        &cases,
        "navigation_user_root",
        Scenario {
            uri: "/",
            ..Scenario::default()
        },
    );
    assert_case(
        &cases,
        "navigation_moderator_limited",
        Scenario {
            privileges: vec![Privilege::ManageFederation, Privilege::ManageBlocks],
            uri: "/admin/instances",
            limited: true,
            fasp: true,
            moderation_subscriptions: true,
            ..Scenario::default()
        },
    );
    assert_case(
        &cases,
        "navigation_blocks_only",
        Scenario {
            privileges: vec![Privilege::ManageBlocks],
            uri: "/admin/ip_blocks",
            ..Scenario::default()
        },
    );
    assert_case(
        &cases,
        "navigation_update_urgent",
        Scenario {
            privileges: vec![Privilege::ViewDevops],
            uri: "/admin/software_updates",
            pending: true,
            urgent: true,
            ..Scenario::default()
        },
    );
    assert_case(
        &cases,
        "navigation_update_available",
        Scenario {
            privileges: vec![Privilege::ViewDevops],
            uri: "/settings/profile",
            pending: true,
            ..Scenario::default()
        },
    );
    assert_case(
        &cases,
        "navigation_update_unsupported",
        Scenario {
            privileges: vec![Privilege::ViewDevops],
            uri: "/admin/software_updates",
            pending: true,
            unsupported: true,
            ..Scenario::default()
        },
    );
    assert_case(
        &cases,
        "navigation_self_destruct",
        Scenario {
            privileges: ALL_PRIVILEGES.to_vec(),
            uri: "/settings/export",
            self_destruct: true,
            ..Scenario::default()
        },
    );
    assert_case(
        &cases,
        "navigation_not_functional",
        Scenario {
            uri: "/auth/edit",
            functional: false,
            functional_or_moved: false,
            ..Scenario::default()
        },
    );
}

#[test]
fn the_flashes_partial_matches_the_haml_oracle() {
    let cases = oracle();
    assert_eq!(
        mastodon::app::views::application::flashes::render(&serde_json::Map::new()),
        cases["flashes_empty"]
    );
    let all = json!({
        "success": "Done",
        "notice": "Saved",
        "error": "Boom",
        "alert": "Bad & wrong",
    });
    assert_eq!(
        mastodon::app::views::application::flashes::render(all.as_object().unwrap()),
        cases["flashes_all"]
    );
}

fn html_attributes() -> IndexMap<&'static str, String> {
    let mut attributes = IndexMap::new();
    attributes.insert("lang", "en".to_owned());
    attributes.insert("class", "no-reduce-motion".to_owned());
    attributes.insert("data-contrast", "auto".to_owned());
    attributes.insert("data-color-scheme", "auto".to_owned());
    attributes.insert("data-system-theme", "true".to_owned());
    attributes
}

const FAVICON_SIZES: [u32; 3] = [16, 32, 48];
const APPLE_ICON_SIZES: [u32; 11] = [57, 60, 72, 76, 114, 120, 144, 152, 167, 180, 1024];

fn icons(sizes: &[u32], name: &str) -> Vec<(u32, String)> {
    sizes
        .iter()
        .map(|size| (*size, format!("/packs/icons/{name}-{size}x{size}.png")))
        .collect()
}

fn layout<'a>(
    content: &'a str,
    header_tags: &'a str,
    attributes: &'a IndexMap<&'static str, String>,
    favicons: &'a [(u32, String)],
    apple: &'a [(u32, String)],
) -> Layout<'a> {
    Layout {
        html_attributes: attributes,
        cdn_host: None,
        storage_host: None,
        favicons,
        apple_icons: apple,
        mask_icon: Some("/packs/images/logo-symbol-icon.svg"),
        manifest_path: "/manifest",
        javascript_inline_tag: "<script type=\"text/javascript\">INLINE</script>",
        theme_color_tags:
            "<meta name=\"theme-color\" content=\"#181820\" media=\"(prefers-color-scheme: dark)\">",
        html_title: "Page - Mastodon",
        theme_style_tags: "<link rel=\"stylesheet\" href=\"/packs/theme.css\" />",
        vite_polyfills_tag: Some("<script src=\"/packs/polyfills.js\"></script>"),
        vite_inert_stylesheet: "<link rel=\"stylesheet\" id=\"inert-style\" />",
        vite_common_tag: "<script src=\"/packs/common.ts\"></script>",
        vite_preload_locale: "<link rel=\"modulepreload\" href=\"/packs/en.json\">",
        csrf_meta_tags: Some(
            "<meta name=\"csrf-param\" content=\"authenticity_token\" /><meta name=\"csrf-token\" content=\"TOKEN\" />",
        ),
        csp_nonce: "NONCE123",
        custom_stylesheet: None,
        header_tags: Some(header_tags),
        body_classes: admin::BODY_CLASSES,
        content,
    }
}

fn admin_page(admin: &Admin<'_>) -> String {
    let header = admin::header_tags(&HeaderTags {
        initial_state: "<script id=\"initial-state\" type=\"application/json\">STATE</script>",
        public_tag: "<script src=\"/packs/public.tsx\"></script>",
        admin_tag: "<script src=\"/packs/admin.tsx\"></script>",
    });
    let attributes = html_attributes();
    let favicons = icons(&FAVICON_SIZES, "favicon");
    let apple = icons(&APPLE_ICON_SIZES, "apple-touch-icon");
    admin::render(&layout(
        &admin::content(admin),
        &header,
        &attributes,
        &favicons,
        &apple,
    ))
}

fn base_admin<'a>(body: &'a str, flashes: &'a str) -> Admin<'a> {
    Admin {
        locale: "en",
        root_path: "/",
        logo: "<img alt=\"Mastodon\" class=\"logo logo--icon\" src=\"/packs/logo.svg\">",
        logo_wordmark: "<svg class=\"logo logo--wordmark\"></svg>",
        assets: crate::support::views::assets_without_role(),
        navigation: "<ul id=\"navigation\">NAVIGATION</ul>",
        flashes,
        heading: None,
        page_title: "Dashboard",
        heading_actions: None,
        body,
    }
}

#[test]
fn the_admin_layout_matches_the_haml_oracle() {
    let cases = oracle();

    let flashes = mastodon::app::views::application::flashes::render(
        json!({ "notice": "Saved" }).as_object().unwrap(),
    );
    assert_eq!(
        admin_page(&base_admin("<p>BODY</p>", &flashes)),
        translated(&cases["admin_layout"])
    );

    assert_eq!(
        admin_page(&Admin {
            heading: Some("<div class=\"content__heading__row\">CUSTOM</div>"),
            ..base_admin("", "")
        }),
        translated(&cases["admin_layout_heading"])
    );

    assert_eq!(
        admin_page(&Admin {
            page_title: "Reports",
            heading_actions: Some("<a href=\"/x\">Act</a>"),
            ..base_admin("<p>BODY</p>", "")
        }),
        translated(&cases["admin_layout_actions"])
    );
}
