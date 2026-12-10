//! `admin/moderation_suggestions/_moderation_suggestions`: what each subscription advises for a
//! target, and the pending suggestions. `admin/instances/show` renders it too.

use crate::app::helpers::admin_helpers::filter_helper::table_link_to_icon;
use crate::app::helpers::admin_helpers::moderation_suggestions_helper::advisory_action_icon_name;
use crate::app::views::views_i18n::{t, translate, translate_html_with_safe};
use crate::config::Routes;
use crate::error::AppResult;
use crate::vendor::action_view::{self, Content, SentenceConnectors};

/// A moderation subscription a list links to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Subscription<'a> {
    pub id: i64,
    pub name: Option<&'a str>,
}

/// An advisory: its action and `moderation_subscription`.
pub struct AdvisoryEntry<'a> {
    pub action: &'a str,
    pub subscription: Option<Subscription<'a>>,
}

/// A suggestion: its id, action and `moderation_subscription`, which is gone for an orphan.
pub struct SuggestionEntry<'a> {
    pub id: i64,
    pub action: &'a str,
    pub subscription: Option<Subscription<'a>>,
}

pub struct ModerationSuggestions<'a> {
    pub locale: &'a str,
    pub routes: &'a Routes,
    /// By subscription priority.
    pub advisories: &'a [AdvisoryEntry<'a>],
    pub suggestions: &'a [SuggestionEntry<'a>],
    /// `can?(:apply, moderation_suggestion)`.
    pub can_apply: bool,
    /// `material_symbol(icon)`.
    pub material_symbol: &'a dyn Fn(&str) -> String,
}

/// `to_sentence` of the subscription links.
fn subscription_links(locale: &str, routes: &Routes, subscriptions: &[Subscription<'_>]) -> String {
    let links: Vec<Content> = subscriptions
        .iter()
        .map(|subscription| {
            // `link_to(nil, path)` shows the path.
            Content::safe(action_view::link_to(
                subscription.name.map(Content::text).as_ref(),
                &routes.admin_moderation_subscription_path(subscription.id),
                &[],
            ))
        })
        .collect();
    action_view::to_sentence(
        &links,
        &SentenceConnectors {
            words_connector: t(locale, "support.array.words_connector"),
            two_words_connector: t(locale, "support.array.two_words_connector"),
            last_word_connector: t(locale, "support.array.last_word_connector"),
        },
    )
}

pub fn render(view: &ModerationSuggestions<'_>) -> AppResult<String> {
    // `advisories.pluck(:action).uniq`, after `retract` when a suggestion retracts.
    let mut actions: Vec<&str> = Vec::new();
    if view
        .suggestions
        .iter()
        .any(|suggestion| suggestion.action == "retract")
    {
        actions.push("retract");
    }
    for advisory in view.advisories {
        if !actions.contains(&advisory.action) {
            actions.push(advisory.action);
        }
    }

    let mut items = String::new();
    for action in actions {
        let suggestion = view
            .suggestions
            .iter()
            .find(|suggestion| suggestion.action == action);
        let mut subscriptions: Vec<Subscription<'_>> = Vec::new();
        for subscription in view
            .advisories
            .iter()
            .filter(|advisory| advisory.action == action)
            .map(|advisory| advisory.subscription)
            .chain([suggestion.and_then(|suggestion| suggestion.subscription)])
            .flatten()
        {
            if !subscriptions.iter().any(|seen| seen.id == subscription.id) {
                subscriptions.push(subscription);
            }
        }

        let suggested_from = translate_html_with_safe(
            view.locale,
            "admin.moderation_suggestions.suggested_from_html",
            &[(
                "link",
                &subscription_links(view.locale, view.routes, &subscriptions),
            )],
        )?;
        let apply = match suggestion {
            Some(suggestion) if view.can_apply => format!(
                "{}\n",
                table_link_to_icon(
                    &(view.material_symbol)("check"),
                    t(
                        view.locale,
                        &format!("admin.moderation_suggestions.apply_{}", suggestion.action)
                    ),
                    &view
                        .routes
                        .apply_admin_moderation_suggestion_path(suggestion.id),
                    &[("method", "post")],
                )
            ),
            _ => String::new(),
        };

        items.push_str(&format!(
            "<li class=\"permissions-list__item\">\n\
             <div class=\"permissions-list__item__icon moderation_suggestion-{}\">\n{}\n</div>\n\
             <div class=\"permissions-list__item__text\">\n\
             <div class=\"permissions-list__item__text__title\">\n{}\n</div>\n\
             <div class=\"permissions-list__item__text__type\">\n{suggested_from}\n</div>\n</div>\n\
             {apply}</li>\n",
            action_view::escape_once_html(action),
            (view.material_symbol)(advisory_action_icon_name(action)?),
            translate(
                view.locale,
                &format!("admin.moderation_suggestions.actions.{action}")
            )?,
        ));
    }

    Ok(format!(
        "<div class=\"announcements-list__item__permissions\">\n<ul class=\"permissions-list\">\n\
         {items}</ul>\n</div>\n"
    ))
}
