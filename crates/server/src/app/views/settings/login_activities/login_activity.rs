use crate::app::helpers::application_helper::material_symbol;
use crate::config::propshaft::Assets;
use crate::vendor::action_view::escape_once_html;
use crate::vendor::ruby_datetime::localized_datetime;

pub struct LoginActivity<'a> {
    pub locale: &'a str,
    pub success: bool,
    pub title: &'a str,
    pub created_at: chrono::NaiveDateTime,
    pub assets: &'a Assets,
}

pub fn render(view: &LoginActivity<'_>) -> String {
    let indicator = if view.success { "success" } else { "failure" };
    let symbol = material_symbol(view.assets, if view.success { "check" } else { "close" });

    format!(
        "<div class=\"log-entry\">\n<div class=\"log-entry__header\">\n\
         <div class=\"log-entry__avatar\">\n<div class=\"indicator-icon {indicator}\">\n{symbol}\n\
         </div>\n</div>\n<div class=\"log-entry__content\">\n<div class=\"log-entry__title\">\n{}\n\
         </div>\n<div class=\"log-entry__timestamp\">\n\
         <time class=\"formatted\" datetime=\"{}\">{}</time>\n</div>\n</div>\n</div>\n</div>\n",
        view.title,
        crate::vendor::ruby_datetime::naive_time_iso8601(view.created_at),
        escape_once_html(&localized_datetime(view.created_at, view.locale))
    )
}
