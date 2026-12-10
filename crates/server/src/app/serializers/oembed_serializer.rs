use crate::vendor::ruby_string::is_present;
use serde_json::{Map, Value};

use crate::app::lib::inline_renderer::Renderer;
use crate::error::{AppError, AppResult};

pub const DEFAULT_WIDTH: i64 = 400;
pub const BLOCKQUOTE_STYLE: &str = "background: #FCF8FF; border-radius: 8px; border: 1px solid #C9C4DA; margin: 0; max-width: 540px; min-width: 270px; overflow: hidden; padding: 0;";
pub const STATUS_LINK_STYLE: &str = "align-items: center; color: #1C1A25; display: flex; flex-direction: column; font-family: system-ui, -apple-system, BlinkMacSystemFont, 'Segoe UI', Oxygen, Ubuntu, Cantarell, 'Fira Sans', 'Droid Sans', 'Helvetica Neue', Roboto, sans-serif; font-size: 14px; justify-content: center; letter-spacing: 0.25px; line-height: 20px; padding: 24px; text-decoration: none;";
pub const ACCOUNT_STYLE: &str = "color: #787588; margin-top: 16px;";
pub const VIEW_STYLE: &str = "font-weight: bold;";
pub const LOGO: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="32" height="32" viewBox="0 0 79 75"><path d="M63 45.3v-20c0-4.1-1-7.3-3.2-9.7-2.1-2.4-5-3.7-8.5-3.7-4.1 0-7.2 1.6-9.3 4.7l-2 3.3-2-3.3c-2-3.1-5.1-4.7-9.2-4.7-3.5 0-6.4 1.3-8.6 3.7-2.1 2.4-3.1 5.6-3.1 9.7v20h8V25.9c0-4.1 1.7-6.2 5.2-6.2 3.8 0 5.8 2.5 5.8 7.4V37.7H44V27.1c0-4.9 1.9-7.4 5.8-7.4 3.5 0 5.2 2.1 5.2 6.2V45.3h8ZM74.7 16.6c.6 6 .1 15.7.1 17.3 0 .5-.1 4.8-.1 5.3-.7 11.5-8 16-15.6 17.5-.1 0-.2 0-.3 0-4.9 1-10 1.2-14.9 1.4-1.2 0-2.4 0-3.6 0-4.8 0-9.7-.6-14.4-1.7-.1 0-.1 0-.1 0s-.1 0-.1 0 0 .1 0 .1 0 0 0 0c.1 1.6.4 3.1 1 4.5.6 1.7 2.9 5.7 11.4 5.7 5 0 9.9-.6 14.8-1.7 0 0 0 0 0 0 .1 0 .1 0 .1 0 0 .1 0 .1 0 .1.1 0 .1 0 .1.1v5.6s0 .1-.1.1c0 0 0 0 0 .1-1.6 1.1-3.7 1.7-5.6 2.3-.8.3-1.6.5-2.4.7-7.5 1.7-15.4 1.3-22.7-1.2-6.8-2.4-13.8-8.2-15.5-15.2-.9-3.8-1.6-7.6-1.9-11.5-.6-5.8-.6-11.7-.8-17.5C3.9 24.5 4 20 4.9 16 6.7 7.9 14.1 2.2 22.3 1c1.4-.2 4.1-1 16.5-1h.1C51.4 0 56.7.8 58.1 1c8.4 1.2 15.5 7.5 16.6 15.6Z" fill="currentColor"/></svg>"#;

#[derive(Debug, Clone)]
pub struct OEmbed<'a> {
    pub status_id: i64,
    pub username: &'a str,
    pub display_name: &'a str,
    pub pretty_acct: &'a str,
    pub width: Option<&'a str>,
    pub height: Option<&'a str>,
}

pub fn serialize(renderer: &Renderer, record: &OEmbed<'_>) -> AppResult<Value> {
    let author_url = renderer
        .ctx
        .routes
        .short_account_url(record.username)
        .ok_or(AppError::InvalidUri)?;
    let status_url = renderer
        .ctx
        .routes
        .short_account_status_url(record.username, record.status_id)
        .ok_or(AppError::InvalidUri)?;
    let embed_url = renderer
        .ctx
        .routes
        .embed_short_account_status_url(record.username, record.status_id)
        .ok_or(AppError::InvalidUri)?;
    let provider_name = &renderer.tag_manager.local_domain;
    let provider_url = renderer.ctx.routes.root_url();
    let embed_script = renderer.ctx.full_asset_url("/embed.js");
    let author_name = if is_present(record.display_name) {
        record.display_name
    } else {
        record.username
    };
    let html = format!(
        "<blockquote class=\"mastodon-embed\" data-embed-url=\"{embed_url}\" style=\"{BLOCKQUOTE_STYLE}\"> <a href=\"{status_url}\" target=\"_blank\" style=\"{STATUS_LINK_STYLE}\"> {LOGO} <div style=\"{ACCOUNT_STYLE}\">Post by @{}@{provider_name}</div> <div style=\"{VIEW_STYLE}\">View on Mastodon</div> </a> </blockquote> <script data-allowed-prefixes=\"{provider_url}\" async src=\"{embed_script}\"></script>",
        record.pretty_acct
    );
    let width = record
        .width
        .map(crate::vendor::ruby_coerce::to_i)
        .unwrap_or(DEFAULT_WIDTH);
    let height = record
        .height
        .filter(|height| is_present(height))
        .map(crate::vendor::ruby_coerce::to_i);

    let mut output = Map::new();
    output.insert("type".to_owned(), Value::String("rich".to_owned()));
    output.insert("version".to_owned(), Value::String("1.0".to_owned()));
    output.insert(
        "author_name".to_owned(),
        Value::String(author_name.to_owned()),
    );
    output.insert("author_url".to_owned(), Value::String(author_url));
    output.insert(
        "provider_name".to_owned(),
        Value::String(provider_name.clone()),
    );
    output.insert("provider_url".to_owned(), Value::String(provider_url));
    output.insert("cache_age".to_owned(), Value::from(86_400));
    output.insert("html".to_owned(), Value::String(html));
    output.insert("width".to_owned(), Value::from(width));
    output.insert(
        "height".to_owned(),
        height.map(Value::from).unwrap_or(Value::Null),
    );
    Ok(Value::Object(output))
}
