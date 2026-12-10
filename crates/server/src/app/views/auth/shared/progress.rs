use crate::app::helpers::application_helper::inline_svg_tag;
use crate::app::views::views_i18n::t;
use crate::config::propshaft::Assets;
use crate::vendor::action_view::escape_once_html;

pub const STAGES: [&str; 5] = ["rules", "details", "confirm", "confirmed", "completed"];

pub fn index(stage: &str) -> usize {
    STAGES
        .iter()
        .position(|candidate| *candidate == stage)
        .unwrap_or_default()
}

fn step(locale: &str, position: usize, current: usize, label_key: &str, assets: &Assets) -> String {
    let mut attributes = String::new();
    if current == position {
        attributes.push_str(" aria-current=\"step\"");
    }
    let class = if current > position { "completed" } else { "" };
    let circle = if current > position {
        format!(
            "<div class=\"circle\">\n{}\n</div>\n",
            inline_svg_tag(assets, "check.svg")
        )
    } else {
        "<div class=\"circle\">\n</div>\n".to_owned()
    };
    format!(
        "<li{attributes} class=\"{class}\">\n{circle}<div class=\"label\">{}</div>\n</li>\n",
        escape_once_html(t(locale, label_key))
    )
}

pub fn render(locale: &str, stage: &str, approved_registrations: bool, assets: &Assets) -> String {
    let current = index(stage);
    let mut items = String::new();
    items.push_str(&step(locale, 0, current, "auth.progress.rules", assets));
    items.push_str(&step(locale, 1, current, "auth.progress.details", assets));
    items.push_str(&step(locale, 2, current, "auth.progress.confirm", assets));
    if approved_registrations {
        items.push_str(&step(locale, 3, current, "auth.progress.review", assets));
    }
    format!(
        "<ol aria-label=\"{}\" class=\"progress-tracker\" role=\"list\">\n{items}</ol>\n",
        escape_once_html(t(locale, "auth.progress.list"))
    )
}
