//! `admin/moderation_subscriptions/_form`.

use crate::app::helpers::admin_helpers::moderation_subscriptions_helper::{
    moderation_subscription_action_label, moderation_subscription_apply_conditions_label,
};
use crate::app::views::admin::moderation_subscriptions::OBJECT_NAME;
use crate::app::views::views_i18n::t;
use crate::error::AppResult;
use crate::models::moderation_subscription::{Attributes, Error};
use crate::vendor::simple_form::{self, Input, Kind};

pub struct FormFields<'a> {
    pub locale: &'a str,
    pub attributes: &'a Attributes,
    pub errors: &'a [Error],
}

/// `form.input attribute, label: t("admin.moderation_subscriptions.#{label}"), hint:`, with the
/// hint looked up as simple_form does when the view gives none.
fn input(view: &FormFields<'_>, attribute: &str, kind: Kind, hint: Option<&str>) -> Input {
    let mut input = Input::new(OBJECT_NAME, attribute, kind, "with_label");
    let label = match attribute {
        "apply_conditions" => "apply_automatically",
        other => other,
    };
    input.label = Some(
        t(
            view.locale,
            &format!("admin.moderation_subscriptions.{label}"),
        )
        .to_owned(),
    );
    input.hint = match hint {
        Some(key) => Some(t(view.locale, key).to_owned()),
        None => simple_form::translate_from_namespace(
            view.locale,
            "hints",
            &[OBJECT_NAME],
            None,
            attribute,
        )
        .map(str::to_owned),
    };
    input.errors = view
        .errors
        .iter()
        .filter(|error| error.attribute() == attribute)
        .map(|error| error.message())
        .collect();
    input
}

fn radio_buttons(mut input: Input, collection: Vec<(String, String)>, selected: String) -> Input {
    input.collection = collection;
    input.collection_html_labels = true;
    input.collection_wrapper_tag = Some("ul".to_owned());
    input.item_wrapper_tag = Some("li".to_owned());
    input.selected = vec![selected];
    input
}

fn group(input: &Input) -> String {
    format!(
        "<div class=\"fields-group\">\n{}\n</div>\n",
        simple_form::render(input)
    )
}

pub fn render(view: &FormFields<'_>) -> AppResult<String> {
    let attributes = view.attributes;

    // `validates :name, :url, :priority, presence: true` mark the three as required.
    let mut name = input(view, "name", Kind::String, None);
    name.required_class_only = true;
    name.value = attributes.name.clone();

    let mut url = input(view, "url", Kind::Url, None);
    url.required_class_only = true;
    url.value = attributes.url.clone();

    let mut priority = input(
        view,
        "priority",
        Kind::Integer,
        Some("admin.moderation_subscriptions.priority_hint"),
    );
    priority.required_class_only = true;
    priority.value = attributes.priority.clone();

    let mut list_action_collection = Vec::new();
    for (label, value) in [("default", ""), ("accept", "accept"), ("reject", "reject")] {
        list_action_collection.push((
            moderation_subscription_action_label(view.locale, label)?,
            value.to_owned(),
        ));
    }
    let list_action = radio_buttons(
        input(view, "list_action", Kind::RadioButtons, None),
        list_action_collection,
        attributes.list_action.clone().unwrap_or_default(),
    );

    let mut conditions_collection = Vec::new();
    for condition in ["never", "safely", "always"] {
        conditions_collection.push((
            moderation_subscription_apply_conditions_label(view.locale, condition)?,
            condition.to_owned(),
        ));
    }
    let apply_conditions = radio_buttons(
        input(view, "apply_conditions", Kind::RadioButtons, None),
        conditions_collection,
        attributes.apply_conditions().to_owned(),
    );

    let mut override_unattributed = input(
        view,
        "override_unattributed",
        Kind::Boolean,
        Some("admin.moderation_subscriptions.override_unattributed_hint"),
    );
    override_unattributed.checked = attributes.override_unattributed;

    let mut retract_automatically = input(
        view,
        "retract_automatically",
        Kind::Boolean,
        Some("admin.moderation_subscriptions.retract_automatically_hint"),
    );
    retract_automatically.checked = attributes.retract_automatically.unwrap_or(false);

    Ok([
        &name,
        &url,
        &priority,
        &list_action,
        &apply_conditions,
        &override_unattributed,
        &retract_automatically,
    ]
    .into_iter()
    .map(group)
    .collect())
}
