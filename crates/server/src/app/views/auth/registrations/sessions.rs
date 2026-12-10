use crate::app::views::views_i18n::t;
use crate::vendor::action_view::escape_once_html;

pub struct Sessions<'a> {
    pub locale: &'a str,
    pub login_activities_link: &'a str,
    pub rows: &'a [String],
}

pub fn render(view: &Sessions<'_>) -> String {
    let header = |key: &str| escape_once_html(t(view.locale, key));
    let rows: String = view.rows.concat();

    format!(
        "<h3 class=\"heading-medium\">{}</h3>\n<p class=\"muted-hint\">\n{}\n{}\n</p>\n\
         <hr class=\"spacer\">\n<div class=\"table-wrapper\">\n<table class=\"table inline-table\">\n\
         <thead>\n<tr>\n<th>{}</th>\n<th>{}</th>\n<th>{}</th>\n<th></th>\n</tr>\n</thead>\n\
         <tbody>\n{rows}\n</tbody>\n</table>\n</div>\n",
        header("sessions.title"),
        header("sessions.explanation"),
        view.login_activities_link,
        header("sessions.browser"),
        header("sessions.ip"),
        header("sessions.activity")
    )
}
