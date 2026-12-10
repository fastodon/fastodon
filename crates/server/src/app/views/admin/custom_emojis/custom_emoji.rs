use crate::app::views::admin::custom_emojis::BATCH_OBJECT_NAME;
use crate::app::views::views_i18n::t;
use crate::vendor::action_view::{self, escape_once_html, AttrValue};

pub struct CustomEmoji<'a> {
    pub locale: &'a str,
    pub id: i64,
    pub shortcode: &'a str,
    pub image_tag: &'a str,
    pub domain: Option<&'a str>,
    pub category: Option<&'a str>,
    pub has_local_counterpart: bool,
    pub disabled: bool,
    pub visible_in_picker: bool,
}

pub fn render(view: &CustomEmoji<'_>) -> String {
    let checkbox = action_view::self_closing(
        "input",
        &[
            ("type".to_owned(), AttrValue::str("checkbox")),
            ("value".to_owned(), AttrValue::Str(view.id.to_string())),
            (
                "name".to_owned(),
                AttrValue::Str(format!("{BATCH_OBJECT_NAME}[custom_emoji_ids][]")),
            ),
            (
                "id".to_owned(),
                AttrValue::Str(format!("{BATCH_OBJECT_NAME}_custom_emoji_ids_{}", view.id)),
            ),
        ],
    );

    let local = view.domain.is_none();
    let badge = if local {
        let name = view
            .category
            .map(str::to_owned)
            .unwrap_or_else(|| t(view.locale, "admin.custom_emojis.uncategorized").to_owned());
        format!(
            "<span class=\"information-badge\">{}</span>\n",
            escape_once_html(&name)
        )
    } else {
        String::new()
    };

    let origin = if local {
        format!(
            "{}\n",
            escape_once_html(t(view.locale, "admin.accounts.location.local"))
        )
    } else {
        let mut text = format!("{}\n", escape_once_html(view.domain.unwrap_or_default()));
        if view.has_local_counterpart {
            text.push_str(&format!(
                "&bull;\n{}\n",
                escape_once_html(t(view.locale, "admin.accounts.location.local"))
            ));
        }
        text
    };

    let state = if view.disabled {
        t(view.locale, "admin.custom_emojis.disabled")
    } else {
        t(view.locale, "admin.custom_emojis.enabled")
    };

    let listing = if local {
        let key = if view.visible_in_picker {
            "admin.custom_emojis.listed"
        } else {
            "admin.custom_emojis.unlisted"
        };
        format!("&bull;\n{}\n", escape_once_html(t(view.locale, key)))
    } else {
        String::new()
    };

    format!(
        "<div class=\"batch-table__row\">\n\
         <label class=\"batch-table__row__select batch-table__row__select--aligned batch-checkbox\">\n\
         {checkbox}\n</label>\n\
         <div class=\"batch-table__row__content batch-table__row__content--with-image\">\n\
         <div class=\"batch-table__row__content__image\">\n{}\n</div>\n\
         <div class=\"batch-table__row__content__text\">\n<samp>:{}:</samp>\n{badge}</div>\n\
         <div class=\"batch-table__row__content__extra\">\n{origin}<br>\n{}\n{listing}</div>\n\
         </div>\n</div>\n",
        view.image_tag,
        escape_once_html(view.shortcode),
        escape_once_html(state)
    )
}
