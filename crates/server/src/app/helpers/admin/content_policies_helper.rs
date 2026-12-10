pub fn policy_list<'a, I, F>(policies: I, mut translate: F) -> String
where
    I: IntoIterator<Item = &'a str>,
    F: FnMut(&str) -> String,
{
    policies
        .into_iter()
        .map(|policy| {
            translate(&format!(
                "admin.instances.content_policies.policies.{policy}"
            ))
        })
        .collect::<Vec<_>>()
        .join(" · ")
}

/// `moderation_subscription_policy_list(moderation_subscription)`, before the view escapes it.
pub fn moderation_subscription_policy_list<F>(
    apply_automatically: bool,
    preserve_relationships: bool,
    retract_automatically: bool,
    mut translate: F,
) -> String
where
    F: FnMut(&str) -> String,
{
    let mut policies = Vec::new();
    if apply_automatically {
        policies.push(if preserve_relationships {
            "apply_advisories_safely"
        } else {
            "apply_advisories"
        });
    }
    if retract_automatically {
        policies.push("apply_retractions");
    }
    policies
        .into_iter()
        .map(|policy| translate(&format!("admin.moderation_subscriptions.policies.{policy}")))
        .collect::<Vec<_>>()
        .join(" · ")
}
