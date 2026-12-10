use crate::app::helpers::application_helper::material_symbol;
use crate::app::views::views_i18n::t;
use crate::config::propshaft::Assets;
use crate::vendor::action_view::escape_once_html;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Accepted,
    Pending,
    Other,
}

/// `admin/relays/_relay`: one relay, named after its actor, with its state, URI, direction and
/// opt-in mode.
pub struct Relay<'a> {
    pub locale: &'a str,
    pub display_name: &'a str,
    pub uri: &'a str,
    pub bidirectional: bool,
    pub requires_opt_in: bool,
    pub status: Status,
    pub assets: &'a Assets,
    pub toggle_link: &'a str,
    pub delete_link: &'a str,
}

/// `Admin::RelaysHelper#relay_badge_class`.
fn badge_class(status: Status) -> Option<&'static str> {
    match status {
        Status::Accepted => Some("accept"),
        Status::Pending => None,
        Status::Other => Some("reject"),
    }
}

pub fn render(view: &Relay<'_>) -> String {
    let (icon, label) = match view.status {
        Status::Accepted => ("check", "admin.relays.enabled"),
        Status::Pending => ("hourglass", "admin.relays.pending"),
        Status::Other => ("close", "admin.relays.disabled"),
    };
    let badge = match badge_class(view.status) {
        Some(class) => format!("<span class=\"information-badge {class}\">"),
        None => "<span class=\"information-badge\">".to_owned(),
    };
    let direction = if view.bidirectional {
        "admin.relays.bidirectional"
    } else {
        "admin.relays.broadcast"
    };
    let opt_in = if view.requires_opt_in {
        "admin.relays.opt_in"
    } else {
        "admin.relays.opt_out"
    };

    format!(
        "<div class=\"applications-list__item\">\n\
         <strong class=\"announcements-list__item__title\">\n{}\n{badge}\n{}\n{}\n</span>\n</strong>\n\
         <div class=\"announcements-list__item__action-bar\">\n\
         <div class=\"announcements-list__item__meta\">\n<samp>{}</samp>\n·\n{}\n·\n{}\n</div>\n\
         <div class=\"announcements-list__item__actions\">\n{}{}\n</div>\n</div>\n</div>\n",
        escape_once_html(view.display_name),
        material_symbol(view.assets, icon),
        escape_once_html(t(view.locale, label)),
        escape_once_html(view.uri),
        escape_once_html(t(view.locale, direction)),
        escape_once_html(t(view.locale, opt_in)),
        if view.toggle_link.is_empty() {
            String::new()
        } else {
            format!("{}\n", view.toggle_link)
        },
        view.delete_link
    )
}
