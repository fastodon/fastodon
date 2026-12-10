use crate::app::helpers::application_helper::emptyphaunt;
use crate::app::helpers::application_helper::material_symbol;
use crate::app::views::views_i18n::{t, t_with};
use crate::config::propshaft::Assets;
use crate::vendor::action_view::{self, escape_once_html, AttrValue, Content};
use crate::vendor::number_helper;

pub enum Notice {
    Disabled,
    NoAccess,
    Consent,
}

pub struct Subscriber<'a> {
    pub email: &'a str,
    pub created_at_label: &'a str,
    pub delete_link: &'a str,
}

pub struct Show<'a> {
    pub locale: &'a str,
    pub display_name: &'a str,
    pub acct: &'a str,
    pub account_path: &'a str,
    pub enable_path: Option<&'a str>,
    pub disable_path: Option<&'a str>,
    pub status: &'a str,
    pub subscribers_count: i64,
    pub last_email: Option<&'a str>,
    pub notice: Notice,
    pub assets: &'a Assets,
    pub roles_path: &'a str,
    pub subscribers: &'a [Subscriber<'a>],
    pub pagination: &'a str,
}

pub fn page_title(locale: &str, display_name: &str) -> String {
    format!(
        "{}\n",
        escape_once_html(&t_with(
            locale,
            "admin.email_subscriptions.accounts.show.title",
            &[("name", display_name)],
        ))
    )
}

pub fn heading(view: &Show<'_>) -> String {
    let mut actions = format!(
        "{}\n",
        action_view::link_to(
            Some(&Content::text(t(
                view.locale,
                "admin.email_subscriptions.accounts.show.view_account"
            ))),
            view.account_path,
            &[(
                "class".to_owned(),
                AttrValue::str("button button-secondary")
            )],
        )
    );
    if let Some(path) = view.disable_path {
        actions.push_str(&format!(
            "{}\n",
            action_view::link_to(
                Some(&Content::text(t(
                    view.locale,
                    "admin.email_subscriptions.accounts.show.disable_feature"
                ))),
                path,
                &[
                    (
                        "class".to_owned(),
                        AttrValue::str("button button-secondary button--destructive")
                    ),
                    ("data-method".to_owned(), AttrValue::str("post")),
                    (
                        "data-confirm".to_owned(),
                        AttrValue::Str(t_with(
                            view.locale,
                            "admin.email_subscriptions.accounts.show.confirm_disable_feature",
                            &[("name", view.display_name)],
                        )),
                    ),
                ],
            )
        ));
    } else if let Some(path) = view.enable_path {
        actions.push_str(&format!(
            "{}\n",
            action_view::link_to(
                Some(&Content::text(t(
                    view.locale,
                    "admin.email_subscriptions.accounts.show.enable_feature"
                ))),
                path,
                &[
                    (
                        "class".to_owned(),
                        AttrValue::str("button button-secondary")
                    ),
                    ("data-method".to_owned(), AttrValue::str("post")),
                ],
            )
        ));
    }

    format!(
        "<div class=\"content__heading__row\">\n<div class=\"heading-with-lead\">\n<h1>{}</h1>\n\
         <p class=\"lead\">{}</p>\n</div>\n<div class=\"content__heading__actions\">\n{actions}</div>\n</div>\n",
        escape_once_html(view.display_name),
        escape_once_html(view.acct),
    )
}

pub fn render(view: &Show<'_>) -> String {
    let entry = |label: &str, content: &str| {
        format!(
            "<div>\n<dt>{}</dt>\n<dd>{content}</dd>\n</div>\n",
            escape_once_html(label)
        )
    };

    let last_email = match view.last_email {
        Some(value) => format!("\n{}\n", escape_once_html(value)),
        None => "\n-\n".to_owned(),
    };

    let metadata = format!(
        "<dl class=\"metadata\">\n{}{}{}</dl>\n",
        entry(t(view.locale, "email_subscriptions.status"), view.status),
        entry(
            t(view.locale, "email_subscriptions.subscribers"),
            &escape_once_html(
                &number_helper::number_with_delimiter_for_locale(
                    view.subscribers_count,
                    view.locale
                )
                .unwrap_or_else(|| view.subscribers_count.to_string())
            )
        ),
        entry(
            t(view.locale, "admin.email_subscriptions.accounts.last_email"),
            &last_email
        ),
    );

    let callout = match view.notice {
        Notice::Disabled => format!(
            "<aside class=\"callout variantError\">\n{}\n<div class=\"content\">\n<div class=\"body\">\n\
             <p>{}</p>\n</div>\n</div>\n</aside>\n",
            material_symbol(view.assets, "info"),
            escape_once_html(t(
                view.locale,
                "admin.email_subscriptions.accounts.show.disabled"
            ))
        ),
        Notice::NoAccess => format!(
            "<aside class=\"callout variantError\">\n{}\n<div class=\"content\">\n<div class=\"body\">\n\
             <p>{}</p>\n</div>\n</div>\n</aside>\n",
            material_symbol(view.assets, "info"),
            t_with(
                view.locale,
                "admin.email_subscriptions.accounts.show.no_access_html",
                &[("roles_path", view.roles_path)],
            )
        ),
        Notice::Consent => format!(
            "<aside class=\"callout variantWarning\">\n{}\n<div class=\"content\">\n<div class=\"body\">\n\
             <p>{}</p>\n</div>\n</div>\n</aside>\n",
            material_symbol(view.assets, "warning"),
            escape_once_html(t(
                view.locale,
                "admin.email_subscriptions.accounts.show.consent"
            ))
        ),
    };

    let table = if view.subscribers.is_empty() {
        format!(
            "<div class=\"empty-state\">\n{}\n<div class=\"empty-state__title-and-description\">\n\
             <div class=\"empty-state__title-and-description__title\">\n{}\n</div>\n\
             <div class=\"empty-state__title-and-description__description\">\n{}\n</div>\n</div>\n</div>\n",
            emptyphaunt(view.assets),
            escape_once_html(t(
                view.locale,
                "admin.email_subscriptions.accounts.show.empty.no_subscribers_yet"
            )),
            escape_once_html(t(
                view.locale,
                "admin.email_subscriptions.accounts.show.empty.hint"
            )),
        )
    } else {
        let rows: String = view
            .subscribers
            .iter()
            .map(|subscriber| {
                format!(
                    "<tr>\n<td class=\"valign-middle\">\n{}\n</td>\n\
                     <td class=\"valign-middle\">\n{}\n</td>\n\
                     <td class=\"valign-middle align-end\">\n{}\n</td>\n</tr>\n",
                    escape_once_html(subscriber.email),
                    escape_once_html(subscriber.created_at_label),
                    subscriber.delete_link,
                )
            })
            .collect();
        format!(
            "<table class=\"table\">\n<thead>\n<tr>\n<th>{}</th>\n<th>{}</th>\n<th></th>\n</tr>\n\
             </thead>\n<tbody>\n{rows}</tbody>\n</table>\n",
            escape_once_html(t(
                view.locale,
                "admin.email_subscriptions.accounts.show.email"
            )),
            escape_once_html(t(
                view.locale,
                "admin.email_subscriptions.accounts.show.date"
            )),
        )
    };

    format!(
        "{metadata}{callout}<div class=\"table-wrapper\">\n{table}</div>\n{}\n",
        view.pagination
    )
}
