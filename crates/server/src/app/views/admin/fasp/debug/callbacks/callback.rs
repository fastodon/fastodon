use crate::vendor::action_view::escape_once_html;

pub struct Callback<'a> {
    pub provider_name: &'a str,
    pub provider_base_url: &'a str,
    pub ip: &'a str,
    pub created_at_iso8601: &'a str,
    pub request_body: &'a str,
    pub delete_link: &'a str,
}

pub fn render(view: &Callback<'_>) -> String {
    format!(
        "<tr>\n<td>{}</td>\n<td>{}</td>\n<td>{}</td>\n\
         <td>\n<time class=\"relative-formatted\" datetime=\"{}\"></time>\n</td>\n\
         <td>\n<code>{}</code>\n</td>\n<td>\n{}\n</td>\n</tr>\n",
        escape_once_html(view.provider_name),
        escape_once_html(view.provider_base_url),
        escape_once_html(view.ip),
        escape_once_html(view.created_at_iso8601),
        escape_once_html(view.request_body),
        view.delete_link,
    )
}
