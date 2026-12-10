use crate::app::helpers::application_helper::{material_symbol, phosphor_icon};
use crate::app::helpers::settings_helper::{self, translate_or};
use crate::app::views::settings::preferences::{boolean, form, OBJECT_NAME, SETTINGS_OBJECT_NAME};
use crate::app::views::views_i18n::{t, t_with, title};
use crate::config::propshaft::Assets;
use crate::vendor::action_view::{self, escape_once_html, AttrValue, Content};
use crate::vendor::simple_form::{self, Input, Kind};

pub const FORM_ID: &str = "edit_user";

pub struct Appearance<'a> {
    pub locale: &'a str,
    pub url: &'a str,
    pub authenticity_token: Option<&'a str>,
    pub ui_languages: &'a [(String, String)],
    pub selected_locale: &'a str,
    pub time_zones: &'a [(String, String)],
    pub selected_time_zone: &'a str,
    /// `Themes.instance.names`, each with its `available_theme_colors`.
    pub themes: &'a [(String, Vec<String>)],
    pub theme: &'a str,
    /// `available_theme_colors(current_theme)`.
    pub theme_colors: &'a [String],
    pub theme_color: &'a str,
    pub color_schemes: &'a [String],
    pub color_scheme: &'a str,
    pub contrasts: &'a [String],
    pub contrast: &'a str,
    pub emoji_styles: &'a [String],
    pub emoji_style: &'a str,
    pub display_medias: &'a [String],
    pub display_media: &'a str,
    pub use_pending_items: bool,
    pub auto_play: bool,
    pub reduce_motion: bool,
    pub disable_swiping: bool,
    pub disable_hover_cards: bool,
    pub use_system_font: bool,
    pub use_system_scrollbars: bool,
    pub reblog_modal: bool,
    pub quick_boosting: bool,
    pub use_blurhash: bool,
    pub expand_content_warnings: bool,
    pub advanced_layout: bool,
    pub show_stats_in_feed: bool,
    pub display_own_boosts: bool,
    pub display_own_posts: bool,
    pub delete_modal: bool,
    pub missing_alt_text_modal: bool,
    pub assets: &'a Assets,
}

pub fn page_title(locale: &str) -> String {
    title(locale, "settings.appearance")
}

pub fn heading_actions(locale: &str) -> String {
    super::heading_actions(locale, FORM_ID)
}

fn radio(
    locale: &str,
    attribute: &str,
    label_key: &str,
    scope: &str,
    collection: &[String],
    selected: &str,
    hint: Option<String>,
) -> Input {
    let mut input = Input::new(
        SETTINGS_OBJECT_NAME,
        attribute,
        Kind::RadioButtons,
        "with_label",
    );
    input.label = simple_form::translate(locale, label_key).map(str::to_owned);
    input.hint = hint;
    input.collection = collection
        .iter()
        .map(|value| (translate_or(locale, scope, value), value.clone()))
        .collect();
    input.selected = vec![selected.to_owned()];
    input
}

fn horizontal(input: &Input) -> String {
    format!(
        "<div class=\"input horizontal-options\">\n{}\n</div>\n",
        simple_form::render(input)
    )
}

fn group(body: &str) -> String {
    format!("<div class=\"fields-group\">\n{body}</div>\n")
}

fn toggle(locale: &str, attribute: &str, label_key: &str, checked: bool) -> String {
    format!(
        "{}\n",
        simple_form::render(&boolean(
            attribute,
            simple_form::translate(locale, label_key).unwrap_or_default(),
            None,
            checked,
        ))
    )
}

pub fn render(view: &Appearance<'_>) -> String {
    let mut locale_input = Input::new(OBJECT_NAME, "locale", Kind::Select, "with_label");
    locale_input.label =
        simple_form::translate_from_namespace(view.locale, "labels", &["user"], None, "locale")
            .map(str::to_owned);
    locale_input.collection = view.ui_languages.to_vec();
    locale_input.value = Some(view.selected_locale.to_owned());

    let mut zone = Input::new(OBJECT_NAME, "time_zone", Kind::Select, "with_label");
    zone.label =
        simple_form::translate_from_namespace(view.locale, "labels", &["user"], None, "time_zone")
            .map(str::to_owned);
    zone.collection = view.time_zones.to_vec();
    zone.value = Some(view.selected_time_zone.to_owned());

    let rows = format!(
        "<div class=\"fields-row\">\n\
         <div class=\"fields-group fields-row__column fields-row__column-6\">\n{}\n</div>\n\
         <div class=\"fields-group fields-row__column fields-row__column-6\">\n{}\n</div>\n</div>\n",
        simple_form::render(&locale_input),
        simple_form::render(&zone)
    );

    let mut options = String::new();
    if view.themes.len() > 1 {
        let mut theme = Input::new(SETTINGS_OBJECT_NAME, "theme", Kind::Select, "with_label");
        theme.label =
            simple_form::translate(view.locale, "labels.defaults.setting_theme").map(str::to_owned);
        (theme.collection, theme.option_html) =
            settings_helper::themes_select_collection(view.locale, view.themes);
        theme.value = Some(view.theme.to_owned());
        options.push_str(&format!("{}\n", simple_form::render(&theme)));
    }
    options.push_str(&horizontal(&radio(
        view.locale,
        "web.color_scheme",
        "labels.defaults.setting_color_scheme",
        "color_scheme",
        view.color_schemes,
        view.color_scheme,
        None,
    )));
    options.push_str(&horizontal(&radio(
        view.locale,
        "web.theme_color",
        "labels.defaults.setting_theme_color",
        "color_theme",
        view.theme_colors,
        view.theme_color,
        None,
    )));
    options.push_str(&horizontal(&radio(
        view.locale,
        "web.contrast",
        "labels.defaults.setting_contrast",
        "contrast",
        view.contrasts,
        view.contrast,
        None,
    )));
    options.push_str(&horizontal(&radio(
        view.locale,
        "web.emoji_style",
        "labels.defaults.setting_emoji_style",
        "emoji_styles",
        view.emoji_styles,
        view.emoji_style,
        super::hint(view.locale, "hints.defaults.setting_emoji_style"),
    )));

    let prompt = if view.locale == "en" {
        String::new()
    } else {
        format!(
            "<div class=\"flash-message translation-prompt\">\n{}\n{}\n</div>\n",
            escape_once_html(t(view.locale, "appearance.localization.body")),
            action_view::link_to(
                Some(&Content::text(t(
                    view.locale,
                    "appearance.localization.guide_link_text"
                ))),
                t(view.locale, "appearance.localization.guide_link"),
                &[
                    ("target".to_owned(), AttrValue::str("_blank")),
                    ("rel".to_owned(), AttrValue::str("noopener")),
                ],
            )
        )
    };

    let mut pending = boolean(
        "web.use_pending_items",
        simple_form::translate(view.locale, "labels.defaults.setting_use_pending_items")
            .unwrap_or_default(),
        super::hint(view.locale, "hints.defaults.setting_use_pending_items"),
        view.use_pending_items,
    );
    pending.show_label = true;

    let mut auto_play = boolean(
        "web.auto_play",
        simple_form::translate(view.locale, "labels.defaults.setting_auto_play_gif")
            .unwrap_or_default(),
        None,
        view.auto_play,
    );
    auto_play.recommended = Some(super::recommendation(view.locale));

    let accessibility = format!(
        "{}{}{}{}{}{}",
        format_args!("{}\n", simple_form::render(&auto_play)),
        toggle(
            view.locale,
            "web.reduce_motion",
            "labels.defaults.setting_reduce_motion",
            view.reduce_motion
        ),
        toggle(
            view.locale,
            "web.disable_swiping",
            "labels.defaults.setting_disable_swiping",
            view.disable_swiping
        ),
        toggle(
            view.locale,
            "web.disable_hover_cards",
            "labels.defaults.setting_disable_hover_cards",
            view.disable_hover_cards
        ),
        toggle(
            view.locale,
            "web.use_system_font",
            "labels.defaults.setting_system_font_ui",
            view.use_system_font
        ),
        toggle(
            view.locale,
            "web.use_system_scrollbars",
            "labels.defaults.setting_system_scrollbars_ui",
            view.use_system_scrollbars
        ),
    );

    let reblog_modal = boolean(
        "web.reblog_modal",
        simple_form::translate(view.locale, "labels.defaults.setting_boost_modal")
            .unwrap_or_default(),
        super::hint(view.locale, "hints.defaults.setting_boost_modal"),
        view.reblog_modal,
    );

    let boost_icon = phosphor_icon(view.assets, "arrows-clockwise");
    let quick_boosting_hint = crate::vendor::i18n::interpolate(
        simple_form::translate(view.locale, "hints.defaults.setting_quick_boosting_html")
            .unwrap_or_default(),
        &[
            ("boost_icon", boost_icon.as_str()),
            ("options_icon", &material_symbol(view.assets, "more_horiz")),
        ],
    );
    let quick_boosting = boolean(
        "web.quick_boosting",
        simple_form::translate(view.locale, "labels.defaults.setting_quick_boosting")
            .unwrap_or_default(),
        Some(quick_boosting_hint),
        view.quick_boosting,
    );

    let tip = t_with(
        view.locale,
        "appearance.boosting_preferences_info_html",
        &[("icon", &boost_icon)],
    );

    let mut media = Input::new(
        SETTINGS_OBJECT_NAME,
        "web.display_media",
        Kind::RadioButtons,
        "with_floating_label",
    );
    media.label = simple_form::translate(view.locale, "labels.defaults.setting_display_media")
        .map(str::to_owned);
    media.collection = view
        .display_medias
        .iter()
        .map(|value| {
            (
                simple_form::translate(
                    view.locale,
                    &format!("hints.defaults.setting_display_media_{value}"),
                )
                .unwrap_or_default()
                .to_owned(),
                value.clone(),
            )
        })
        .collect();
    media.collection_wrapper_tag = Some("ul".to_owned());
    media.item_wrapper_tag = Some("li".to_owned());
    media.selected = vec![view.display_media.to_owned()];

    let blurhash = boolean(
        "web.use_blurhash",
        simple_form::translate(view.locale, "labels.defaults.setting_use_blurhash")
            .unwrap_or_default(),
        super::hint(view.locale, "hints.defaults.setting_use_blurhash"),
        view.use_blurhash,
    );

    let advanced = boolean(
        "web.advanced_layout",
        simple_form::translate(view.locale, "labels.defaults.setting_advanced_layout")
            .unwrap_or_default(),
        super::hint(view.locale, "hints.defaults.setting_advanced_layout"),
        view.advanced_layout,
    );

    let heading = |key: &str| format!("<h2>{}</h2>\n", escape_once_html(t(view.locale, key)));

    let body = format!(
        "{rows}{}{prompt}{}{}{}{}{}{}{}{}{}{}{}{}{}{}<div class=\"actions\">\n{}\n</div>\n",
        group(&options),
        heading("appearance.animations_and_accessibility"),
        group(&format!("{}\n", simple_form::render(&pending))),
        group(&accessibility),
        heading("appearance.boosting_preferences"),
        group(&format!("{}\n", simple_form::render(&reblog_modal))),
        group(&format!("{}\n", simple_form::render(&quick_boosting))),
        format_args!("<div class=\"flash-message hidden-on-touch-devices\">{tip}</div>\n"),
        heading("appearance.sensitive_content"),
        group(&format!("{}\n", simple_form::render(&media))),
        group(&format!("{}\n", simple_form::render(&blurhash))),
        group(&toggle(
            view.locale,
            "web.expand_content_warnings",
            "labels.defaults.setting_expand_spoilers",
            view.expand_content_warnings
        )),
        heading("appearance.advanced_settings"),
        group(&format!("{}\n", simple_form::render(&advanced))),
        group(&format!(
            "{}{}{}{}{}",
            toggle(
                view.locale,
                "web.show_stats_in_feed",
                "labels.defaults.setting_show_stats_in_feed",
                view.show_stats_in_feed
            ),
            toggle(
                view.locale,
                "display_own_boosts",
                "labels.defaults.setting_display_own_boosts",
                view.display_own_boosts
            ),
            toggle(
                view.locale,
                "display_own_posts",
                "labels.defaults.setting_display_own_posts",
                view.display_own_posts
            ),
            toggle(
                view.locale,
                "web.delete_modal",
                "labels.defaults.setting_delete_modal",
                view.delete_modal
            ),
            toggle(
                view.locale,
                "web.missing_alt_text_modal",
                "labels.defaults.setting_missing_alt_text_modal",
                view.missing_alt_text_modal
            )
        )),
        simple_form::button("button", t(view.locale, "generic.save_changes"), "submit"),
    );

    form(view.url, FORM_ID, view.authenticity_token, &body)
}
