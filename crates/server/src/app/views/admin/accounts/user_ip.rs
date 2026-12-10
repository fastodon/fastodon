use crate::app::views::views_i18n::t;
use crate::vendor::action_view::escape_once_html;

pub struct UserIp<'a> {
    pub locale: &'a str,
    pub ip: &'a str,
    pub first: bool,
    pub size: usize,
    pub search_link: &'a str,
}

pub fn render(view: &UserIp<'_>) -> String {
    let header = if view.first {
        format!(
            "<th rowspan=\"{}\">{}</th>\n",
            view.size,
            escape_once_html(t(view.locale, "admin.accounts.most_recent_ip")),
        )
    } else {
        String::new()
    };
    format!(
        "<tr>\n{header}<td>{}</td>\n<td>{}</td>\n</tr>\n",
        escape_once_html(view.ip),
        view.search_link,
    )
}
