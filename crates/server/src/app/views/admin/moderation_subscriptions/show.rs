//! `admin/moderation_subscriptions/show`.

use crate::app::views::admin::moderation_subscriptions::{pagination_line, subscription_title};
use crate::app::views::views_i18n::{t, translate};
use crate::config::Routes;
use crate::error::AppResult;
use crate::models::moderation_subscription::ModerationSubscription;
use crate::vendor::action_view::{self, escape_once_html, AttrValue, Content};
use crate::vendor::ruby_datetime::naive_time_iso8601;
use crate::vendor::simple_form;

pub struct Show<'a> {
    pub locale: &'a str,
    pub routes: &'a Routes,
    pub subscription: &'a ModerationSubscription,
    /// `can?(:update, @moderation_subscription)`.
    pub can_update: bool,
    /// The rendered `_advisory` partials of the page.
    pub advisories: &'a [String],
    pub pagination: &'a str,
}

pub fn page_title(locale: &str, subscription: &ModerationSubscription) -> String {
    subscription_title(locale, subscription.name.as_deref())
}

/// `content_for :heading_actions`: the delete button, when `can?(:destroy, ...)`.
pub fn heading_actions(locale: &str, routes: &Routes, subscription_id: i64) -> String {
    format!(
        "{}\n",
        action_view::link_to(
            Some(&Content::text(t(
                locale,
                "admin.moderation_subscriptions.delete"
            ))),
            &routes.admin_moderation_subscription_path(subscription_id),
            &[
                (
                    "data-confirm".to_owned(),
                    AttrValue::str(t(
                        locale,
                        "admin.moderation_subscriptions.show.delete_confirm"
                    )),
                ),
                (
                    "class".to_owned(),
                    AttrValue::str("button button--destructive"),
                ),
                ("method".to_owned(), AttrValue::str("delete")),
            ],
        )
    )
}

fn row(label: &str, value: &str) -> String {
    format!("<tr>\n<th>{label}</th>\n<td>{value}</td>\n</tr>\n")
}

/// `last_synced_at.to_s` of a UTC `ActiveSupport::TimeWithZone`.
fn time_to_s(value: chrono::NaiveDateTime) -> String {
    value.format("%Y-%m-%d %H:%M:%S UTC").to_string()
}

pub fn render(view: &Show<'_>) -> AppResult<String> {
    let locale = view.locale;
    let subscription = view.subscription;
    let label =
        |key: &str| escape_once_html(t(locale, &format!("admin.moderation_subscriptions.{key}")));
    let scoped = |key: String| translate(locale, &format!("admin.moderation_subscriptions.{key}"));

    let mut rows = String::new();
    rows.push_str(&row(
        &label("priority"),
        &subscription
            .priority
            .map(|priority| priority.to_string())
            .unwrap_or_default(),
    ));
    rows.push_str(&row(
        &label("type"),
        &scoped(format!(
            "types.{}",
            subscription.type_name().unwrap_or_default()
        ))?,
    ));
    rows.push_str(&row(&label("url"), &escape_once_html(&subscription.url)));
    rows.push_str(&row(
        &label("list_action"),
        &scoped(format!(
            "list_actions.{}",
            subscription.list_action_name().unwrap_or("default")
        ))?,
    ));
    rows.push_str(&row(
        &label("apply_automatically"),
        &scoped(format!(
            "apply_conditions.{}",
            subscription.apply_conditions()
        ))?,
    ));
    rows.push_str(&row(
        &label("override_unattributed"),
        &escape_once_html(
            simple_form::translate(
                locale,
                if subscription.override_unattributed {
                    "yes"
                } else {
                    "no"
                },
            )
            .unwrap_or_default(),
        ),
    ));
    rows.push_str(&row(
        &label("retract_automatically"),
        &scoped(format!(
            "apply_conditions.{}",
            if subscription.retract_automatically {
                "always"
            } else {
                "never"
            }
        ))?,
    ));
    if let Some(synced_at) = subscription.last_synced_at {
        rows.push_str(&row(
            &label("last_synced_at"),
            &format!(
                "\n<time class=\"formatted\" datetime=\"{}\">{}</time>\n",
                naive_time_iso8601(synced_at),
                time_to_s(synced_at)
            ),
        ));
    }

    let edit = if view.can_update {
        action_view::link_to(
            Some(&Content::text(t(
                locale,
                "admin.moderation_subscriptions.show.edit",
            ))),
            &view
                .routes
                .edit_admin_moderation_subscription_path(subscription.id),
            &[("class".to_owned(), AttrValue::str("button"))],
        )
    } else {
        String::new()
    };

    let advisories = if view.advisories.is_empty() {
        format!(
            "<div class=\"muted-hint center-text\">\n{}\n</div>\n",
            escape_once_html(t(locale, "admin.moderation_subscriptions.show.empty"))
        )
    } else {
        format!("{}\n", view.advisories.concat())
    };

    Ok(format!(
        "<div class=\"table-wrapper\">\n<table class=\"table inline-table\">\n<tbody>\n{rows}\
         </tbody>\n</table>\n</div>\n<div class=\"action-buttons\">\n{edit}\n</div>\n\
         <hr class=\"spacer\">\n{advisories}{}",
        pagination_line(view.pagination)
    ))
}
