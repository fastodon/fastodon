use crate::app::views::layouts::application::{self, Layout};
use crate::vendor::action_view::escape_once_html;

pub fn render(layout: &Layout<'_>) -> String {
    format!("{}\n", application::render(layout))
}

pub fn header_tags(public_tag: &str) -> String {
    format!("{public_tag}\n")
}

pub struct Auth<'a> {
    pub root_path: &'a str,
    pub logo_wordmark: &'a str,
    pub within_authorization_flow: bool,
    pub flashes: &'a str,
    pub body: &'a str,
}

pub fn content(auth: &Auth<'_>) -> String {
    let logo = if auth.within_authorization_flow {
        format!("{}\n", auth.logo_wordmark)
    } else {
        format!(
            "<a href=\"{}\">{}\n</a>",
            escape_once_html(auth.root_path),
            auth.logo_wordmark
        )
    };
    format!(
        "<div class=\"container-alt\">\n<header class=\"logo-container\">\n{logo}</header>\n\
         <main class=\"form-container\">\n{}\n{}\n</main>\n</div>\n",
        auth.flashes, auth.body
    )
}
