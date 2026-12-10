use crate::app::views::admin::settings::{actions, boolean, form, group, lead, OBJECT_NAME};
use crate::app::views::views_i18n::t;
use crate::vendor::action_view::{escape_once_html, AttrValue};
use crate::vendor::simple_form::{self, Input, Kind};

pub const TITLE_KEY: &str = "admin.settings.crawlers.title";

/// The `path` of the `custom_robots_html` hint.
pub const ROBOTS_SYNTAX_URL: &str = "https://datatracker.ietf.org/doc/html/rfc9309";

pub struct Show<'a> {
    pub locale: &'a str,
    pub url: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub override_robots: bool,
    /// `Setting.override_robots`, the stored value, which shows the `custom_robots` group.
    pub override_robots_setting: bool,
    pub custom_robots: &'a str,
    pub noindex: bool,
    pub error_messages: &'a str,
    pub errors: &'a dyn Fn(&str) -> Vec<String>,
}

pub fn render(view: &Show<'_>) -> String {
    let mut custom_robots =
        Input::new(OBJECT_NAME, "custom_robots", Kind::Text, "with_block_label");
    custom_robots.translate_label_and_hint(view.locale);
    custom_robots.value = Some(view.custom_robots.to_owned());
    custom_robots.errors = (view.errors)("custom_robots");
    custom_robots.input_html = vec![("rows".to_owned(), AttrValue::str("8"))];
    // `t('simple_form.hints.form_admin_settings.custom_robots_html', path: ...)`: an `_html`
    // translation, with the interpolated value escaped.
    custom_robots.hint = simple_form::translate(
        view.locale,
        "hints.form_admin_settings.custom_robots_html",
    )
    .map(|template| {
        crate::vendor::i18n::interpolate(template, &[("path", escape_once_html(ROBOTS_SYNTAX_URL))])
    });

    let mut noindex = boolean(view.locale, "noindex", view.noindex);
    noindex.label = Some(t(view.locale, "admin.settings.default_noindex.title").to_owned());
    noindex.hint = Some(t(view.locale, "admin.settings.default_noindex.desc_html").to_owned());

    let robots_class = if view.override_robots_setting {
        "fields-group"
    } else {
        "fields-group hidden"
    };

    let body = [
        format!("{}\n", view.error_messages),
        lead(view.locale, "admin.settings.crawlers.preamble"),
        group(simple_form::render(&boolean(
            view.locale,
            "override_robots",
            view.override_robots,
        ))),
        format!(
            "<div class=\"{robots_class}\">\n{}\n</div>\n",
            simple_form::render(&custom_robots)
        ),
        group(simple_form::render(&noindex)),
        actions(view.locale),
    ]
    .concat();

    form(view.url, view.authenticity_token, false, &body)
}
