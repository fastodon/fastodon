use crate::app::views::admin::roles::{COLOR_PLACEHOLDER, OBJECT_NAME};
use crate::app::views::views_i18n::t;
use crate::vendor::action_view::escape_once_html;
use crate::vendor::action_view::AttrValue;
use crate::vendor::simple_form::{self, Input, Kind};

pub const CATEGORIES: [(&str, &[&str]); 6] = [
    ("invites", &["invite_users", "invite_bypass_approval"]),
    ("email", &["manage_email_subscriptions"]),
    (
        "moderation",
        &[
            "view_dashboard",
            "view_audit_log",
            "manage_users",
            "manage_user_access",
            "delete_user_data",
            "manage_reports",
            "manage_appeals",
            "manage_federation",
            "manage_blocks",
            "manage_taxonomies",
            "manage_invites",
            "view_feeds",
        ],
    ),
    (
        "administration",
        &[
            "manage_settings",
            "manage_rules",
            "manage_roles",
            "manage_webhooks",
            "manage_custom_emojis",
            "manage_announcements",
        ],
    ),
    ("devops", &["view_devops"]),
    ("special", &["administrator"]),
];

pub struct Fields<'a> {
    pub locale: &'a str,
    pub everyone: bool,
    pub editing_own_role: bool,
    pub current_is_administrator: bool,
    pub max_position: i32,
    pub name: Option<&'a str>,
    pub position: Option<&'a str>,
    pub color: Option<&'a str>,
    pub collection_limit: Option<&'a str>,
    pub highlighted: bool,
    pub require_2fa: bool,
    pub permissions: &'a [String],
    pub disabled_permissions: &'a [String],
    pub error_messages: &'a str,
    pub errors: &'a dyn Fn(&str) -> Vec<String>,
}

fn group(body: String) -> String {
    format!("<div class=\"fields-group\">\n{body}\n</div>\n")
}

pub fn privilege_label(locale: &str, privilege: &str) -> String {
    use crate::app::helpers::filters_helper::Translation;

    crate::app::helpers::admin_helpers::roles_helper::privilege_label(
        Translation {
            text: t(locale, &format!("admin.roles.privileges.{privilege}")),
            html_safe: false,
        },
        Translation {
            text: t(
                locale,
                &format!("admin.roles.privileges.{privilege}_description"),
            ),
            html_safe: false,
        },
    )
}

pub fn render(view: &Fields<'_>) -> String {
    let mut out = format!("{}\n", view.error_messages);

    if view.everyone {
        out.push_str(&format!(
            "<div class=\"flash-message info\">\n{}\n</div>\n",
            t(view.locale, "admin.roles.everyone_full_description_html")
        ));
    } else {
        let mut name = Input::new(OBJECT_NAME, "name", Kind::String, "with_label");
        name.translate_label_and_hint_or_humanize(view.locale);
        name.value = view.name.map(str::to_owned);
        name.errors = (view.errors)("name");
        out.push_str(&group(simple_form::render(&name)));

        if !view.editing_own_role {
            let mut position = Input::new(OBJECT_NAME, "position", Kind::Integer, "with_label");
            position.translate_label_and_hint_or_humanize(view.locale);
            position.value = view.position.map(str::to_owned);
            position.errors = (view.errors)("position");
            position.input_html = vec![(
                "max".to_owned(),
                AttrValue::Str(view.max_position.to_string()),
            )];
            out.push_str(&group(simple_form::render(&position)));
        }

        let mut color = Input::new(OBJECT_NAME, "color", Kind::String, "with_label");
        color.translate_label_and_hint_or_humanize(view.locale);
        color.value = view.color.map(str::to_owned);
        color.errors = (view.errors)("color");
        color.input_html = vec![
            ("placeholder".to_owned(), AttrValue::str(COLOR_PLACEHOLDER)),
            ("type".to_owned(), AttrValue::str("color")),
        ];
        out.push_str(&group(simple_form::render(&color)));

        out.push_str("<hr class=\"spacer\">\n");

        let mut highlighted = Input::new(OBJECT_NAME, "highlighted", Kind::Boolean, "with_label");
        highlighted.translate_label_and_hint_or_humanize(view.locale);
        highlighted.checked = view.highlighted;
        highlighted.errors = (view.errors)("highlighted");
        out.push_str(&group(simple_form::render(&highlighted)));
    }

    if view.current_is_administrator || !view.editing_own_role {
        let mut require_2fa = Input::new(OBJECT_NAME, "require_2fa", Kind::Boolean, "with_label");
        require_2fa.translate_label_and_hint_or_humanize(view.locale);
        require_2fa.checked = view.require_2fa;
        require_2fa.errors = (view.errors)("require_2fa");
        out.push_str(&group(simple_form::render(&require_2fa)));
    }

    out.push_str("<hr class=\"spacer\">\n");

    let mut limit = Input::new(OBJECT_NAME, "collection_limit", Kind::Integer, "with_label");
    limit.translate_label_and_hint_or_humanize(view.locale);
    limit.value = view.collection_limit.map(str::to_owned);
    limit.errors = (view.errors)("collection_limit");
    out.push_str(&group(simple_form::render(&limit)));

    out.push_str("<hr class=\"spacer\">\n");

    if !view.editing_own_role {
        let label = simple_form::translate_from_namespace(
            view.locale,
            "labels",
            &[OBJECT_NAME],
            None,
            "permissions_as_keys",
        )
        .unwrap_or_default();
        let hint = simple_form::translate_from_namespace(
            view.locale,
            "hints",
            &[OBJECT_NAME],
            None,
            "permissions_as_keys",
        )
        .unwrap_or_default();

        let mut section = format!(
            "<div class=\"field-group\">\n<div class=\"input with_block_label\">\n\
             <label>{}</label>\n<span class=\"hint\">{}</span>\n</div>\n",
            escape_once_html(label),
            escape_once_html(hint)
        );

        let categories: Vec<(&str, &[&str])> = if view.everyone {
            CATEGORIES
                .iter()
                .filter(|(category, _)| *category == "invites")
                .copied()
                .collect()
        } else {
            CATEGORIES.to_vec()
        };

        for (category, permissions) in categories {
            section.push_str(&format!(
                "<h2>{}</h2>\n",
                escape_once_html(t(
                    view.locale,
                    &format!("admin.roles.categories.{category}")
                ))
            ));

            let mut input = Input::new(
                OBJECT_NAME,
                "permissions_as_keys",
                Kind::CheckBoxes,
                "with_block_label",
            );
            input.show_label = false;
            input.collection = permissions
                .iter()
                .map(|privilege| {
                    (
                        privilege_label(view.locale, privilege),
                        (*privilege).to_owned(),
                    )
                })
                .collect();
            input.collection_html_labels = true;
            input.collection_wrapper_tag = Some("ul".to_owned());
            input.item_wrapper_tag = Some("li".to_owned());
            input.selected = view.permissions.to_vec();
            input.disabled_values = view.disabled_permissions.to_vec();
            section.push_str(&format!("{}\n", simple_form::render(&input)));
        }

        section.push_str("</div>\n<hr class=\"spacer\">\n");
        out.push_str(&section);
    }

    out
}

pub fn actions(locale: &str, label_key: &str) -> String {
    format!(
        "<div class=\"actions\">\n{}\n</div>\n",
        simple_form::button("button", t(locale, label_key), "submit")
    )
}
