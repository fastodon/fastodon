use crate::app::helpers::application_helper::material_symbol;
use crate::app::helpers::settings_helper::{self, translate_or};
use crate::app::views::admin::settings::{actions, form, OBJECT_NAME};
use crate::app::views::views_i18n::t;
use crate::config::propshaft::Assets;
use crate::vendor::action_view::{self, escape_once_html, AttrValue, Content};
use crate::vendor::simple_form::{self, Input, Kind};

pub const TITLE_KEY: &str = "admin.settings.appearance.title";

pub struct Show<'a> {
    pub locale: &'a str,
    pub url: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub theme: &'a str,
    /// `Themes.instance.names`, each with its `available_theme_colors`.
    pub themes: &'a [(String, Vec<String>)],
    pub theme_color: &'a str,
    pub custom_css: &'a str,
    pub mascot: Option<&'a Upload<'a>>,
    pub error_messages: &'a str,
    pub errors: &'a dyn Fn(&str) -> Vec<String>,
}

pub struct Upload<'a> {
    pub url: &'a str,
    pub delete_path: &'a str,
    pub assets: &'a Assets,
}

pub fn thumbnail(locale: &str, upload: &Upload<'_>) -> String {
    let image = action_view::self_closing(
        "img",
        &[
            (
                "class".to_owned(),
                AttrValue::str("fields-group__thumbnail"),
            ),
            ("src".to_owned(), AttrValue::str(upload.url)),
        ],
    );
    let link = action_view::link_to(
        Some(&Content::safe(format!(
            "{}\n{}\n",
            material_symbol(upload.assets, "delete"),
            escape_once_html(t(locale, "admin.site_uploads.delete"))
        ))),
        upload.delete_path,
        &[
            ("data-method".to_owned(), AttrValue::str("delete")),
            (
                "class".to_owned(),
                AttrValue::str("link-button link-button--destructive"),
            ),
        ],
    );
    format!("{image}\n{link}")
}

pub fn render(view: &Show<'_>) -> String {
    let mut theme = Input::new(OBJECT_NAME, "theme", Kind::Select, "with_label");
    theme.translate_label_and_hint(view.locale);
    (theme.collection, theme.option_html) =
        settings_helper::themes_select_collection(view.locale, view.themes);
    theme.value = Some(view.theme.to_owned());
    theme.errors = (view.errors)("theme");

    // `available_theme_colors(f.object.theme)`, labelled `I18n.t("color_theme.#{color}",
    // default: color)`; `hint: false` and `required: false`.
    let mut theme_color = Input::new(OBJECT_NAME, "theme_color", Kind::RadioButtons, "with_label");
    theme_color.label = simple_form::translate(view.locale, "labels.defaults.setting_theme_color")
        .map(str::to_owned);
    theme_color.collection = view
        .themes
        .iter()
        .find(|(name, _)| name == view.theme)
        .map(|(_, colors)| colors.as_slice())
        .unwrap_or_default()
        .iter()
        .map(|color| {
            (
                translate_or(view.locale, "color_theme", color),
                color.clone(),
            )
        })
        .collect();
    theme_color.value = Some(view.theme_color.to_owned());
    theme_color.errors = (view.errors)("theme_color");

    let mut custom_css = Input::new(OBJECT_NAME, "custom_css", Kind::Text, "with_block_label");
    custom_css.translate_label_and_hint(view.locale);
    custom_css.value = Some(view.custom_css.to_owned());
    custom_css.errors = (view.errors)("custom_css");
    custom_css.input_html = vec![("rows".to_owned(), AttrValue::str("8"))];

    let mut mascot = Input::new(OBJECT_NAME, "mascot", Kind::File, "with_block_label");
    mascot.translate_label_and_hint(view.locale);
    mascot.errors = (view.errors)("mascot");

    let preview = match view.mascot {
        Some(upload) => thumbnail(view.locale, upload),
        None => String::new(),
    };

    let body = format!(
        "{}\n<p class=\"lead\">{}</p>\n<div class=\"fields-group\">\n{}\n\
         <div class=\"input horizontal-options\">\n{}\n</div>\n</div>\n\
         <div class=\"fields-group\">\n{}\n</div>\n\
         <div class=\"fields-row\">\n\
         <div class=\"fields-row__column fields-row__column-6 fields-group\">\n{}\n</div>\n\
         <div class=\"fields-row__column fields-row__column-6 fields-group\">\n{preview}</div>\n</div>\n{}",
        view.error_messages,
        escape_once_html(t(view.locale, "admin.settings.appearance.preamble")),
        simple_form::render(&theme),
        simple_form::render(&theme_color),
        simple_form::render(&custom_css),
        simple_form::render(&mascot),
        actions(view.locale)
    );

    form(view.url, view.authenticity_token, true, &body)
}
