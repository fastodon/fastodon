use crate::app::helpers::filters_helper::{filter_action_label, Translation};

pub fn account_action_type_label(label: Translation<'_>, hint: Translation<'_>) -> String {
    filter_action_label(label, hint)
}
