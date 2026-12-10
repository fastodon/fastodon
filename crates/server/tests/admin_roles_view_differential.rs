use std::collections::HashMap;

use mastodon::app::views::admin::roles::form::{Fields, CATEGORIES};
use mastodon::app::views::admin::roles::{edit, form, index, new, role};

use crate::support::views::assets;

#[derive(serde::Deserialize)]
struct Page {
    body: String,
    page_title: String,
    heading_actions: String,
}

fn oracle() -> HashMap<String, Page> {
    serde_json::from_str(include_str!("fixtures/admin_roles.json")).expect("fixture parses")
}

fn none(_: &str) -> Vec<String> {
    Vec::new()
}

fn table_link(icon: &str, text: &str, path: &str) -> String {
    mastodon::app::helpers::admin_helpers::filter_helper::table_link_to(
        assets(),
        icon,
        text,
        path,
        &[],
    )
}

fn all_permissions() -> Vec<String> {
    CATEGORIES
        .iter()
        .flat_map(|(_, permissions)| permissions.iter())
        .map(|permission| (*permission).to_owned())
        .collect()
}

fn strings(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| (*value).to_owned()).collect()
}

/// The controller's labels: `UserRole#permissions_as_keys` lists privileges in flag order.
fn labels(permissions: &[String]) -> Vec<String> {
    let mut role = mastodon::models::user_role::UserRole::default();
    role.set_permissions_as_keys(permissions);
    role.permissions_as_keys()
        .into_iter()
        .map(|permission| {
            mastodon::app::views::views_i18n::t(
                "en",
                &format!("admin.roles.privileges.{permission}"),
            )
            .to_owned()
        })
        .collect()
}

fn item(
    id: i64,
    everyone: bool,
    name: &str,
    permissions: &[String],
    user_count: i64,
    require_2fa: bool,
    can_update: bool,
) -> String {
    let labels = labels(permissions);
    role::render(&role::Role {
        locale: "en",
        everyone,
        name,
        assets: assets(),
        require_2fa,
        user_count,
        accounts_path: &format!("/admin/accounts?role_ids={id}"),
        privilege_labels: &labels,
        edit_path: &format!("/admin/roles/{id}/edit"),
        can_update,
        edit_link: &if can_update {
            table_link("edit", "Edit", &format!("/admin/roles/{id}/edit"))
        } else {
            String::new()
        },
    })
}

#[test]
fn the_admin_roles_views_match_the_haml_oracle() {
    let cases = oracle();
    let all = all_permissions();
    let moderator = strings(&["manage_users", "manage_reports"]);
    let everyone_permissions = strings(&["invite_users"]);

    for (key, can) in [("index", true), ("index_read_only", false)] {
        let page = &cases[key];
        assert_eq!(index::page_title("en"), page.page_title, "{key}");
        assert_eq!(
            index::heading_actions("en", can, "/admin/roles/new"),
            page.heading_actions,
            "{key}"
        );
        assert_eq!(
            index::render(&index::Index {
                locale: "en",
                everyone_items: &[item(-99, true, "", &everyone_permissions, 0, true, can)],
                items: &[
                    item(1, false, "Admin", &all, 1, false, can),
                    item(2, false, "Moderator", &moderator, 3, false, can),
                ],
            }),
            page.body,
            "{key}"
        );
    }

    let empty: Vec<String> = Vec::new();
    let blank = Fields {
        locale: "en",
        everyone: false,
        editing_own_role: false,
        current_is_administrator: true,
        max_position: 99,
        // `UserRole.new`: the column defaults.
        name: Some(""),
        position: Some("0"),
        color: Some(""),
        collection_limit: Some("10"),
        highlighted: false,
        require_2fa: false,
        permissions: &empty,
        disabled_permissions: &empty,
        error_messages: "",
        errors: &none,
    };
    let new_case = &cases["new"];
    assert_eq!(new::page_title("en"), new_case.page_title);
    assert_eq!(
        new::render(&new::New {
            url: "/admin/roles",
            authenticity_token: None,
            fields: &blank,
        }),
        new_case.body
    );

    let ungranted: Vec<String> = all
        .iter()
        .filter(|permission| !moderator.contains(permission))
        .cloned()
        .collect();
    let limited = Fields {
        current_is_administrator: false,
        max_position: 9,
        disabled_permissions: &ungranted,
        ..blank
    };
    assert_eq!(
        new::render(&new::New {
            url: "/admin/roles",
            authenticity_token: None,
            fields: &limited,
        }),
        cases["new_limited"].body
    );

    let moderator_fields = Fields {
        locale: "en",
        everyone: false,
        editing_own_role: false,
        current_is_administrator: true,
        max_position: 99,
        name: Some("Moderator"),
        position: Some("10"),
        color: Some("#ff0000"),
        collection_limit: Some("5"),
        highlighted: true,
        require_2fa: false,
        permissions: &moderator,
        disabled_permissions: &empty,
        error_messages: "",
        errors: &none,
    };
    for (key, can_destroy) in [("edit", true), ("edit_read_only", false)] {
        let page = &cases[key];
        assert_eq!(
            edit::page_title("en", false, "Moderator"),
            page.page_title,
            "{key}"
        );
        assert_eq!(
            edit::heading_actions("en", can_destroy, "/admin/roles/2"),
            page.heading_actions,
            "{key}"
        );
        assert_eq!(
            edit::render(&edit::Edit {
                id: 2,
                url: "/admin/roles/2",
                authenticity_token: None,
                fields: &moderator_fields,
            }),
            page.body,
            "{key}"
        );
    }

    let self_fields = Fields {
        locale: "en",
        everyone: false,
        editing_own_role: true,
        current_is_administrator: true,
        max_position: 99,
        name: Some("Admin"),
        position: Some("100"),
        color: Some(""),
        collection_limit: Some("5"),
        highlighted: false,
        require_2fa: false,
        permissions: &all,
        disabled_permissions: &empty,
        error_messages: "",
        errors: &none,
    };
    let self_case = &cases["edit_self"];
    assert_eq!(edit::page_title("en", false, "Admin"), self_case.page_title);
    assert_eq!(
        edit::render(&edit::Edit {
            id: 1,
            url: "/admin/roles/1",
            authenticity_token: None,
            fields: &self_fields,
        }),
        self_case.body
    );

    let everyone_fields = Fields {
        locale: "en",
        everyone: true,
        editing_own_role: false,
        current_is_administrator: true,
        max_position: 99,
        name: Some(""),
        position: Some("-1"),
        color: Some(""),
        collection_limit: Some("5"),
        highlighted: false,
        require_2fa: true,
        permissions: &everyone_permissions,
        disabled_permissions: &empty,
        error_messages: "",
        errors: &none,
    };
    let everyone_case = &cases["edit_everyone"];
    assert_eq!(edit::page_title("en", true, ""), everyone_case.page_title);
    assert_eq!(
        edit::render(&edit::Edit {
            id: -99,
            url: "/admin/roles/-99",
            authenticity_token: None,
            fields: &everyone_fields,
        }),
        everyone_case.body
    );

    assert_eq!(form::CATEGORIES.len(), 6);
}
