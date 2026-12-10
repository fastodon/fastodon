use crate::vendor::action_view::{self, AttrValue, Content};
use crate::vendor::i18n_pluralization;

pub const CLASSES: [&str; 2] = ["flash-message", "alert"];

fn alert(body: String) -> String {
    let strong = action_view::tag("strong", Some(&Content::safe(body)), &[]);
    format!(
        "{}\n",
        action_view::tag(
            "div",
            Some(&Content::safe(format!("\n{strong}\n"))),
            &[(
                "class".to_owned(),
                AttrValue::List(CLASSES.iter().map(|value| (*value).to_owned()).collect()),
            )],
        )
    )
}

pub fn render(locale: &str, error_count: usize, base_errors: &[String]) -> String {
    let mut out = String::new();

    if error_count > 0 {
        let category = i18n_pluralization::key(locale, error_count as i64);
        let template = crate::app::controllers::controllers_i18n::t(
            locale,
            &format!("generic.validation_errors.{category}"),
        );
        let text = template.replace("%{count}", &error_count.to_string());
        out.push_str(&alert(action_view::escape_once_html(&text)));
    }

    for error in base_errors {
        out.push_str(&alert(action_view::escape_once_html(error)));
    }

    out
}
