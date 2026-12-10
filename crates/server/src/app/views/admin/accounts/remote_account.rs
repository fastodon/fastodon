use crate::app::helpers::application_helper::material_symbol;
use crate::app::views::views_i18n::t;
use crate::config::propshaft::Assets;
use crate::vendor::action_view::escape_once_html;

pub struct RemoteAccount<'a> {
    pub locale: &'a str,
    pub inbox_url: &'a str,
    pub shared_inbox_url: &'a str,
    pub inbox_available: bool,
    pub shared_inbox_available: bool,
    pub assets: &'a Assets,
    pub domain_link: &'a str,
    pub add_domain_block_link: Option<&'a str>,
}

fn availability(assets: &Assets, available: bool) -> String {
    material_symbol(assets, if available { "check" } else { "close" })
}

fn row(label: &str, url: &str, symbol: &str, action: &str) -> String {
    let action = if action.is_empty() {
        "<td>\n</td>\n".to_owned()
    } else {
        format!("<td>\n{action}\n</td>\n")
    };
    format!(
        "<tr>\n<th>{}</th>\n<td>\n{}\n{}\n</td>\n{}</tr>\n",
        escape_once_html(label),
        escape_once_html(url),
        symbol,
        action,
    )
}

pub fn render(view: &RemoteAccount<'_>) -> String {
    let mut out = row(
        t(view.locale, "admin.accounts.inbox_url"),
        view.inbox_url,
        &availability(view.assets, view.inbox_available),
        view.domain_link,
    );
    let action = view.add_domain_block_link.unwrap_or_default();
    out.push_str(&row(
        t(view.locale, "admin.accounts.shared_inbox_url"),
        view.shared_inbox_url,
        &availability(view.assets, view.shared_inbox_available),
        action,
    ));
    out
}
