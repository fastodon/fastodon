use crate::app::helpers::filters_helper::{filter_action_label, Translation};

pub fn ip_blocks_severity_label(label: Translation<'_>, hint: Translation<'_>) -> String {
    filter_action_label(label, hint)
}
