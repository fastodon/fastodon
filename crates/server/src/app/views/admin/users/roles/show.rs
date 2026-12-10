use crate::app::views::views_i18n::{t, t_with};
use crate::vendor::action_view::{self, escape_once_html, Content};
use crate::vendor::simple_form::{self, Form, Input, Kind, Record};

pub const OBJECT_NAME: &str = "user";

pub const DOM_CLASS: &str = "user";

pub struct Show<'a> {
    pub locale: &'a str,
    pub url: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub user_id: i64,
    pub role_id: Option<i64>,
    pub roles: &'a [(String, String)],
    pub admin_roles_path: &'a str,
}

pub fn page_title(locale: &str, username: &str) -> String {
    format!(
        "{}\n",
        escape_once_html(&t_with(
            locale,
            "admin.accounts.change_role.title",
            &[("username", username)],
        ))
    )
}

pub fn render(view: &Show<'_>) -> String {
    let hint = format!(
        "{} {}",
        escape_once_html(
            simple_form::translate(view.locale, "hints.user.role").unwrap_or_default()
        ),
        action_view::link_to(
            Some(&Content::text(t(
                view.locale,
                "admin.accounts.change_role.edit_roles"
            ))),
            view.admin_roles_path,
            &[],
        )
    );

    let mut role = Input::new(OBJECT_NAME, "role_id", Kind::Select, "with_block_label");
    role.label =
        simple_form::translate_from_namespace(view.locale, "labels", &[OBJECT_NAME], None, "role")
            .map(str::to_owned);
    role.hint = Some(hint);
    role.include_blank = true;
    role.blank_label = Some(t(view.locale, "admin.accounts.change_role.no_role").to_owned());
    role.collection = view.roles.to_vec();
    role.value = view.role_id.map(|value| value.to_string());
    role.wrapper_id_class = Some(format!("{OBJECT_NAME}_role"));

    let body = format!(
        "<div class=\"fields-group\">\n{}\n</div>\n<div class=\"actions\">\n{}\n</div>\n",
        simple_form::render(&role),
        simple_form::button("button", t(view.locale, "generic.save_changes"), "submit")
    );

    simple_form::form_for(
        &Form {
            record: Record::Model {
                dom_class: DOM_CLASS,
                persisted_id: Some(view.user_id),
            },
            as_name: None,
            url: view.url,
            html: Vec::new(),
            authenticity_token: view.authenticity_token,
        },
        &body,
    )
}
