use crate::app::helpers::application_helper::material_symbol;
use crate::config::propshaft::Assets;
use crate::vendor::action_view::{self, AttrValue, Content};
use crate::vendor::ruby_file::basename;

pub struct Attachment<'a> {
    pub url: &'a str,
    pub description: Option<&'a str>,
}

pub fn render(assets: &Assets, attachments: &[Attachment<'_>]) -> String {
    let items: String = attachments
        .iter()
        .map(|attachment| {
            let mut options = Vec::new();
            if let Some(description) = attachment.description {
                options.push(("title".to_owned(), AttrValue::str(description)));
            }
            format!(
                "<li>\n{}\n</li>\n",
                action_view::link_to(
                    Some(&Content::text(basename(attachment.url))),
                    attachment.url,
                    &options,
                )
            )
        })
        .collect();

    format!(
        "<div class=\"attachment-list\">\n<div class=\"attachment-list__icon\">\n{}\n</div>\n\
         <ul class=\"attachment-list__list\">\n{items}</ul>\n</div>\n",
        material_symbol(assets, "link")
    )
}
