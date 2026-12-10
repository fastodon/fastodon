use regex::Regex;

use crate::vendor::action_view::{self, AttrValue, Content};

pub const SELECTED_CLASS: &str = "selected";
pub const ACTIVE_LEAF_CLASS: &str = "simple-navigation-active-leaf";

pub struct Item {
    pub key: &'static str,
    pub name: String,
    pub url: Option<String>,
    pub html: Option<Option<String>>,
    pub link_html: Option<Vec<(&'static str, String)>>,
    pub highlights_on: Option<Regex>,
    pub sub_navigation: Option<Vec<Item>>,
}

impl Item {
    pub fn new(key: &'static str, name: String, url: Option<String>) -> Self {
        Self {
            key,
            name,
            url,
            html: None,
            link_html: None,
            highlights_on: None,
            sub_navigation: None,
        }
    }

    pub fn html_class(mut self, class: Option<String>) -> Self {
        self.html = Some(class);
        self
    }

    pub fn link_html(mut self, attributes: Vec<(&'static str, String)>) -> Self {
        self.link_html = Some(attributes);
        self
    }

    pub fn highlights_on(mut self, pattern: &'static str) -> Self {
        static COMPILED: std::sync::LazyLock<
            std::sync::Mutex<std::collections::HashMap<&'static str, Regex>>,
        > = std::sync::LazyLock::new(Default::default);
        let mut compiled = COMPILED
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        self.highlights_on = Some(
            compiled
                .entry(pattern)
                .or_insert_with(|| Regex::new(pattern).expect("navigation pattern compiles"))
                .clone(),
        );
        self
    }

    pub fn sub_navigation(mut self, items: Vec<Item>) -> Self {
        self.sub_navigation = Some(items);
        self
    }

    fn resolved_url(&self) -> Option<&str> {
        match (&self.url, &self.sub_navigation) {
            (None, Some(items)) => items.first().and_then(|item| item.resolved_url()),
            (url, _) => url.as_deref(),
        }
    }

    fn selected_by_subnav(&self, request: &Request) -> bool {
        self.sub_navigation
            .as_ref()
            .is_some_and(|items| items.iter().any(|item| item.selected(request)))
    }

    fn selected_by_condition(&self, request: &Request) -> bool {
        match &self.highlights_on {
            Some(pattern) => pattern.is_match(&request.uri),
            None => self.selected_by_autohighlight(request),
        }
    }

    fn selected_by_autohighlight(&self, request: &Request) -> bool {
        let Some(url) = self.resolved_url() else {
            return false;
        };
        if url == "/" && request.path == "/" {
            return true;
        }
        let relevant = url
            .split('#')
            .next()
            .unwrap_or_default()
            .split('?')
            .next()
            .unwrap_or_default();
        current_page(relevant, &request.path)
    }

    pub fn selected(&self, request: &Request) -> bool {
        self.selected_by_subnav(request) || self.selected_by_condition(request)
    }

    fn selected_class(&self, request: &Request) -> Option<&'static str> {
        self.selected(request).then_some(SELECTED_CLASS)
    }

    fn active_leaf_class(&self, request: &Request) -> Option<&'static str> {
        (!self.selected_by_subnav(request) && self.selected_by_condition(request))
            .then_some(ACTIVE_LEAF_CLASS)
    }

    fn list_attributes(&self, request: &Request) -> Vec<(String, AttrValue)> {
        let html_class = self.html.clone().flatten();
        let classes: Vec<String> = [
            html_class.as_deref(),
            self.selected_class(request),
            self.active_leaf_class(request),
        ]
        .into_iter()
        .flatten()
        .map(str::to_owned)
        .collect();
        let class = if classes.is_empty() {
            AttrValue::Nil
        } else {
            AttrValue::Str(classes.join(" "))
        };
        let id = AttrValue::str(self.key);
        if self.html.is_some() {
            vec![("class".to_owned(), class), ("id".to_owned(), id)]
        } else {
            vec![("id".to_owned(), id), ("class".to_owned(), class)]
        }
    }

    fn link_attributes(&self, request: &Request) -> Vec<(String, AttrValue)> {
        let selected = self.selected_class(request);
        let mut attributes: Vec<(String, AttrValue)> = selected
            .map(|class| vec![("class".to_owned(), AttrValue::str(class))])
            .unwrap_or_default();
        if self.active_leaf_class(request).is_some() {
            attributes.push(("aria-current".to_owned(), AttrValue::str("page")));
        }
        let Some(link_html) = &self.link_html else {
            return attributes;
        };
        attributes.extend(
            link_html
                .iter()
                .map(|(name, value)| ((*name).to_owned(), AttrValue::str(value.as_str()))),
        );
        attributes
    }
}

pub struct Request {
    pub uri: String,
    pub path: String,
}

impl Request {
    pub fn new(uri: impl Into<String>) -> Self {
        let uri = uri.into();
        let path = uri.split('?').next().unwrap_or_default().to_owned();
        Self { uri, path }
    }
}

fn without_trailing_slash(value: &str) -> &str {
    value.strip_suffix('/').unwrap_or(value)
}

fn current_page(url: &str, request_path: &str) -> bool {
    without_trailing_slash(&crate::vendor::rack::unescape_path(url))
        == without_trailing_slash(&crate::vendor::rack::unescape_path(request_path))
}

pub fn render(items: &[Item], request: &Request) -> String {
    let content: String = items
        .iter()
        .map(|item| {
            let mut body = tag_for(item, request);
            if let Some(sub) = &item.sub_navigation {
                if item.selected(request) {
                    body.push_str(&render(sub, request));
                }
            }
            action_view::content_tag(
                "li",
                Some(&Content::safe(body)),
                &item.list_attributes(request),
            )
        })
        .collect();
    action_view::content_tag("ul", Some(&Content::safe(content)), &[])
}

pub fn render_links(items: &[Item], request: &Request) -> String {
    let content: String = items
        .iter()
        .map(|item| links_tag_for(item, request))
        .collect();
    action_view::content_tag("div", Some(&Content::safe(content)), &[])
}

fn links_tag_for(item: &Item, request: &Request) -> String {
    let attributes = item.list_attributes(request);
    match item.resolved_url() {
        Some(url) => {
            action_view::link_to(Some(&Content::safe(item.name.clone())), url, &attributes)
        }
        None => {
            action_view::content_tag("span", Some(&Content::safe(item.name.clone())), &attributes)
        }
    }
}

fn tag_for(item: &Item, request: &Request) -> String {
    let attributes = item.link_attributes(request);
    match item.resolved_url() {
        Some(url) => {
            action_view::link_to(Some(&Content::safe(item.name.clone())), url, &attributes)
        }
        None => {
            action_view::content_tag("span", Some(&Content::safe(item.name.clone())), &attributes)
        }
    }
}
