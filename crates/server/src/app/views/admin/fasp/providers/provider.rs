use crate::vendor::action_view::escape_once_html;

pub struct Provider<'a> {
    pub name: &'a str,
    pub base_url: &'a str,
    pub status: &'a str,
    pub links: &'a [String],
}

pub fn render(view: &Provider<'_>) -> String {
    let links: String = view.links.iter().map(|link| format!("{link}\n")).collect();

    format!(
        "<tr>\n<td>{}</td>\n<td>{}</td>\n<td>\n{}\n</td>\n<td>\n{links}</td>\n</tr>\n",
        escape_once_html(view.name),
        escape_once_html(view.base_url),
        escape_once_html(view.status),
    )
}
