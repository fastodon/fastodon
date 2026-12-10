use crate::app::helpers::application_helper::material_symbol;
use crate::config::kaminari_config::{OUTER_WINDOW, WINDOW};
use crate::config::propshaft::Assets;
use crate::vendor::action_view::escape_once_html;

pub struct Options<'a> {
    pub assets: &'a Assets,
    pub current_page: i64,
    pub total_pages: i64,
    pub window: i64,
    pub left: i64,
    pub right: i64,
    pub prev_label: &'a str,
    pub next_label: &'a str,
    pub truncate: &'a str,
}

impl<'a> Options<'a> {
    pub fn new(assets: &'a Assets, current_page: i64, total_pages: i64) -> Self {
        Self {
            assets,
            current_page,
            total_pages,
            window: WINDOW,
            left: OUTER_WINDOW,
            right: OUTER_WINDOW,
            prev_label: "",
            next_label: "",
            truncate: "",
        }
    }
}

pub fn page_number(param: Option<impl AsRef<str>>) -> i64 {
    param
        .map(|value| crate::vendor::ruby_coerce::to_i(value.as_ref()))
        .filter(|value| *value > 0)
        .unwrap_or(1)
}

pub fn total_pages(total: i64, per_page: i64) -> i64 {
    total / per_page + i64::from(total % per_page != 0)
}

pub fn offset(page: i64, per_page: i64) -> i64 {
    ((page - 1) * per_page).max(0)
}

pub fn relevant_pages(options: &Options<'_>) -> Vec<i64> {
    let mut pages: Vec<i64> = Vec::new();
    let push = |page: i64, pages: &mut Vec<i64>| {
        if !pages.contains(&page) {
            pages.push(page);
        }
    };

    for page in 1..=options.left + 1 {
        push(page, &mut pages);
    }
    for page in
        options.current_page - options.window - 1..=options.current_page + options.window + 1
    {
        push(page, &mut pages);
    }
    for page in options.total_pages - options.right..=options.total_pages {
        push(page, &mut pages);
    }

    pages.sort_unstable();
    pages.retain(|page| *page >= 1 && *page <= options.total_pages);
    pages
}

fn left_outer(options: &Options<'_>, page: i64) -> bool {
    page <= options.left
}

fn right_outer(options: &Options<'_>, page: i64) -> bool {
    options.total_pages - page < options.right
}

fn inside_window(options: &Options<'_>, page: i64) -> bool {
    (options.current_page - page).abs() <= options.window
}

fn single_gap(options: &Options<'_>, page: i64) -> bool {
    (page == options.current_page - options.window - 1 && page == options.left + 1)
        || (page == options.current_page + options.window + 1
            && page == options.total_pages - options.right)
}

fn display_tag(options: &Options<'_>, page: i64) -> bool {
    left_outer(options, page)
        || right_outer(options, page)
        || inside_window(options, page)
        || single_gap(options, page)
}

fn rel_of(options: &Options<'_>, page: i64) -> Option<&'static str> {
    if page == options.current_page + 1 {
        Some("next")
    } else if page == options.current_page - 1 {
        Some("prev")
    } else {
        None
    }
}

fn page_tag(options: &Options<'_>, page: i64, url: &str) -> String {
    if page == options.current_page {
        return format!("<span class=\"page current\">\n  {page}\n</span>\n");
    }
    let rel = rel_of(options, page)
        .map(|rel| format!("rel=\"{rel}\" "))
        .unwrap_or_default();
    format!(
        "<span class=\"page\">\n  <a {rel}href=\"{}\">{page}</a>\n</span>\n",
        escape_once_html(url)
    )
}

fn gap_tag(options: &Options<'_>) -> String {
    format!("<span class=\"page gap\">\n{}\n</span>\n", options.truncate)
}

fn prev_tag(options: &Options<'_>, url: &str) -> String {
    format!(
        "<span class=\"prev\">\n<a rel=\"prev\" href=\"{}\">{} {}</a>\n</span>\n",
        escape_once_html(url),
        material_symbol(options.assets, "chevron_left"),
        escape_once_html(options.prev_label)
    )
}

fn next_tag(options: &Options<'_>, url: &str) -> String {
    format!(
        "<span class=\"next\">\n<a rel=\"next\" href=\"{}\">{} {}</a>\n</span>\n",
        escape_once_html(url),
        escape_once_html(options.next_label),
        material_symbol(options.assets, "chevron_right")
    )
}

pub fn render(options: &Options<'_>, url_for: &dyn Fn(i64) -> String) -> String {
    if options.total_pages <= 1 {
        return String::new();
    }

    let mut body = String::new();

    if options.current_page != 1 {
        body.push_str(&prev_tag(options, &url_for(options.current_page - 1)));
    }
    body.push('\n');

    let mut truncated = false;
    for page in relevant_pages(options) {
        if display_tag(options, page) {
            body.push_str(&page_tag(options, page, &url_for(page)));
            body.push('\n');
            truncated = false;
        } else if !truncated {
            body.push_str(&gap_tag(options));
            body.push('\n');
            truncated = true;
        }
    }

    if options.current_page != options.total_pages {
        body.push_str(&next_tag(options, &url_for(options.current_page + 1)));
    }
    body.push('\n');

    format!("<nav class=\"pagination\">\n{body}</nav>\n")
}
