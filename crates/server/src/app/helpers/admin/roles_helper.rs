use std::collections::HashMap;

use crate::app::helpers::filters_helper::{filter_action_label, Translation};

pub fn privilege_label(label: Translation<'_>, description: Translation<'_>) -> String {
    filter_action_label(label, description)
}

pub fn disable_permissions<'a>(
    permissions: &'a [&'a str],
    flags: &HashMap<&str, u64>,
    computed_permissions: u64,
) -> Vec<&'a str> {
    permissions
        .iter()
        .copied()
        .filter(|privilege| {
            flags.get(privilege).expect("permission flag exists") & computed_permissions == 0
        })
        .collect()
}
