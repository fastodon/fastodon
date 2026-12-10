use crate::vendor::action_view::{escape_once_html, truncate};

pub struct Announcement<'a> {
    pub id: i64,
    pub text: &'a str,
    pub meta: &'a str,
    pub edit_path: &'a str,
    pub notify_link: &'a str,
    pub toggle_link: &'a str,
    pub delete_link: &'a str,
}

pub fn render(view: &Announcement<'_>) -> String {
    let mut actions = String::new();
    for link in [view.notify_link, view.toggle_link, view.delete_link] {
        if !link.is_empty() {
            actions.push_str(link);
            actions.push('\n');
        }
    }
    if actions.is_empty() {
        actions.push('\n');
    }

    format!(
        "<div class=\"announcements-list__item\" id=\"announcement_{}\">\n\
         <a class=\"announcements-list__item__title\" href=\"{}\">{}\n</a>\
         <div class=\"announcements-list__item__action-bar\">\n\
         <div class=\"announcements-list__item__meta\">\n{}\n</div>\n\
         <div class=\"announcements-list__item__actions\">\n{actions}</div>\n</div>\n</div>\n",
        view.id,
        escape_once_html(view.edit_path),
        truncate(view.text),
        escape_once_html(view.meta)
    )
}
