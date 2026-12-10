use crate::app::helpers::application_helper::material_symbol;
use crate::app::views::views_i18n::{t, t_count};
use crate::config::propshaft::Assets;
use crate::vendor::action_view::{self, escape_once_html, AttrValue, Content};

pub struct Role<'a> {
    pub locale: &'a str,
    pub everyone: bool,
    pub name: &'a str,
    pub assets: &'a Assets,
    pub require_2fa: bool,
    pub user_count: i64,
    pub accounts_path: &'a str,
    pub privilege_labels: &'a [String],
    pub edit_path: &'a str,
    pub can_update: bool,
    pub edit_link: &'a str,
}

pub fn render(view: &Role<'_>) -> String {
    let label = if view.everyone {
        escape_once_html(t(view.locale, "admin.roles.everyone"))
    } else {
        escape_once_html(view.name)
    };
    let inner = format!("\n{}\n{label}\n", material_symbol(view.assets, "group"));

    let title = if view.can_update {
        action_view::link_to(
            Some(&Content::safe(format!(
                "{}\n",
                action_view::tag("span", Some(&Content::safe(inner)), &[])
            ))),
            view.edit_path,
            &[(
                "class".to_owned(),
                AttrValue::str("announcements-list__item__title"),
            )],
        )
    } else {
        format!(
            "{}\n",
            action_view::tag(
                "span",
                Some(&Content::safe(inner)),
                &[(
                    "class".to_owned(),
                    AttrValue::str("announcements-list__item__title"),
                )],
            )
        )
    };

    let meta = if view.everyone {
        let mut text = format!(
            "{}\n",
            t(view.locale, "admin.roles.everyone_full_description_html")
        );
        if view.require_2fa {
            text.push_str(&format!(
                "{}\n",
                escape_once_html(t(view.locale, "admin.roles.requires_2fa"))
            ));
        }
        text
    } else {
        let users = action_view::link_to(
            Some(&Content::text(t_count(
                view.locale,
                "admin.roles.assigned_users",
                view.user_count,
            ))),
            view.accounts_path,
            &[],
        );
        let permissions = action_view::tag(
            "abbr",
            Some(&Content::text(t_count(
                view.locale,
                "admin.roles.permissions_count",
                view.privilege_labels.len() as i64,
            ))),
            &[(
                "title".to_owned(),
                AttrValue::Str(view.privilege_labels.join(", ")),
            )],
        );
        let mut text = format!("{users}\n\u{b7}\n{permissions}\n");
        if view.require_2fa {
            text.push_str(&format!(
                "\u{b7}\n{}\n",
                escape_once_html(t(view.locale, "admin.roles.requires_2fa"))
            ));
        }
        text
    };

    format!(
        "<div class=\"announcements-list__item\">\n{title}\
         <div class=\"announcements-list__item__action-bar\">\n\
         <div class=\"announcements-list__item__meta\">\n{meta}</div>\n\
         <div class=\"announcements-list__item__actions\">\n{}\n</div>\n</div>\n</div>\n",
        view.edit_link
    )
}
