use crate::vendor::action_view::escape_once_html;

pub struct Rule<'a> {
    pub position: usize,
    pub text: &'a str,
    pub hint: &'a str,
    pub edit_path: &'a str,
    pub move_up_link: &'a str,
    pub delete_link: &'a str,
    pub move_down_link: &'a str,
}

pub fn render(view: &Rule<'_>) -> String {
    format!(
        "<div class=\"announcements-list__item\">\n\
         <div class=\"rule-content\">\n\
         <a class=\"announcements-list__item__title\" href=\"{}\"><span class=\"rule-counter\">{}.</span>\n{}\n</a>\
         <div class=\"announcements-list__item__meta\">\n{}\n</div>\n</div>\n\
         <div class=\"rule-actions\">\n{}\n{}\n{}\n</div>\n</div>\n",
        escape_once_html(view.edit_path),
        view.position,
        escape_once_html(view.text),
        escape_once_html(view.hint),
        view.move_up_link,
        view.delete_link,
        view.move_down_link
    )
}
