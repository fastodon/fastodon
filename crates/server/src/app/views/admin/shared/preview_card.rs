use crate::app::views::views_i18n::{t, t_with};
use crate::vendor::action_view::escape_once_html;

pub struct PreviewCard<'a> {
    pub locale: &'a str,
    pub aspect_ratio_classname: &'a str,
    pub blurhash: Option<&'a str>,
    pub image_url: &'a str,
    pub url: &'a str,
    pub language: &'a str,
    pub provider_name: &'a str,
    pub published_at_iso8601: Option<&'a str>,
    pub published_at_label: Option<&'a str>,
    pub title: &'a str,
    pub author_name: Option<&'a str>,
    pub description: &'a str,
}

pub fn render(view: &PreviewCard<'_>) -> String {
    let blurhash = view
        .blurhash
        .map(|value| format!(" data-blurhash=\"{}\"", escape_once_html(value)))
        .unwrap_or_default();

    let published = match (view.published_at_iso8601, view.published_at_label) {
        (Some(iso8601), Some(label)) => format!(
            "\u{b7}\n<time class=\"relative-formatted\" datetime=\"{}\" title=\"{}\">{}</time>\n",
            escape_once_html(iso8601),
            escape_once_html(label),
            escape_once_html(label)
        ),
        _ => String::new(),
    };

    let body = match view.author_name {
        Some(author_name) => format!(
            "<span class=\"status-card__author\">\n{}\n</span>\n",
            t_with(
                view.locale,
                "link_preview.author_html",
                &[(
                    "name",
                    &format!("<strong>{}</strong>", escape_once_html(author_name))
                )],
            )
        ),
        None => format!(
            "<span class=\"status-card__description\" lang=\"{}\">\n{}\n</span>\n",
            escape_once_html(view.language),
            escape_once_html(view.description)
        ),
    };

    format!(
        "<div class=\"preview-card\">\n<div class=\"status-card expanded\">\n\
         <div class=\"status-card__image {}\">\n<div class=\"spoiler-button\">\n\
         <button class=\"hide-button\" type=\"button\">{}</button>\n\
         <button class=\"spoiler-button__overlay\" type=\"button\">\n\
         <span class=\"spoiler-button__overlay__label\">\n<span>{}</span>\n\
         <span class=\"spoiler-button__overlay__action\">\n<span>{}</span>\n</span>\n</span>\n\
         </button>\n</div>\n\
         <canvas class=\"status-card__image-preview\"{blurhash} height=\"32\" width=\"32\"></canvas>\n\
         <img alt=\"\" class=\"status-card__image-image\" src=\"{}\" />\n</div>\n\
         <a target=\"_blank\" rel=\"noopener\" data-confirm=\"{}\" href=\"{}\">\
         <div class=\"status-card__content\" dir=\"auto\">\n\
         <span class=\"status-card__host\">\n<span lang=\"{}\">\n{}\n</span>\n{published}</span>\n\
         <strong class=\"status-card__title\" lang=\"{}\" title=\"{}\">\n{}\n</strong>\n\
         {body}</div>\n</a></div>\n</div>\n",
        escape_once_html(view.aspect_ratio_classname),
        escape_once_html(t(
            view.locale,
            "link_preview.potentially_sensitive_content.hide_button"
        )),
        escape_once_html(t(
            view.locale,
            "link_preview.potentially_sensitive_content.label"
        )),
        escape_once_html(t(
            view.locale,
            "link_preview.potentially_sensitive_content.action"
        )),
        escape_once_html(view.image_url),
        escape_once_html(t(
            view.locale,
            "link_preview.potentially_sensitive_content.confirm_visit"
        )),
        escape_once_html(view.url),
        escape_once_html(view.language),
        escape_once_html(view.provider_name),
        escape_once_html(view.language),
        escape_once_html(view.title),
        escape_once_html(view.title),
    )
}
