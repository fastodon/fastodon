use crate::vendor::ruby_string::is_blank;
use redis::aio::ConnectionManager;
use scraper::Selector;
use sqlx::PgPool;

use crate::app::lib::inline_renderer::Renderer;
use crate::error::AppResult;
use crate::models::custom_emoji::CustomEmojiRow;
use crate::models::status::StatusRow;

pub async fn one_line_preview(
    pool: &PgPool,
    redis: &mut ConnectionManager,
    renderer: &Renderer,
    status: &StatusRow,
    prefers_autoplay: bool,
) -> AppResult<String> {
    let text = preview_text(status.decision().is_local(), &status.text);
    if is_blank(&text) {
        return Ok(String::new());
    }
    let domain: Option<String> = sqlx::query_scalar("SELECT domain FROM accounts WHERE id = $1")
        .bind(status.account_id)
        .fetch_one(pool)
        .await?;
    let mut emojifiable = vec![status.spoiler_text.clone(), status.text.clone()];
    if let Some(poll_id) = status.poll_id {
        let options: Vec<String> = sqlx::query_scalar("SELECT options FROM polls WHERE id = $1")
            .bind(poll_id)
            .fetch_one(pool)
            .await?;
        emojifiable.extend(options);
    }
    let rows =
        CustomEmojiRow::from_text(pool, redis, &emojifiable.join(" "), domain.as_deref()).await?;
    let emojis = crate::app::lib::emoji_formatter::CustomEmoji::from_records(&rows, renderer)?;
    Ok(render_preview(&text, &emojis, prefers_autoplay))
}

fn preview_text(local: bool, text: &str) -> String {
    if local {
        return text.split('\n').next().unwrap_or_default().to_owned();
    }
    let Ok(document) = crate::vendor::html_parse::parse_document_checked(text) else {
        return String::new();
    };
    let selector = Selector::parse("html > body > *").expect("static selector");
    document
        .select(&selector)
        .next()
        .map(|element| element.text().collect())
        .unwrap_or_default()
}

fn render_preview(
    text: &str,
    emojis: &[crate::app::lib::emoji_formatter::CustomEmoji],
    prefers_autoplay: bool,
) -> String {
    if is_blank(text) {
        return String::new();
    }
    let escaped = crate::app::lib::text_formatter::SafeHtml::from(
        crate::vendor::action_view::escape_once_html(text),
    );
    crate::app::helpers::application_helper::prerender_custom_emojis(
        &escaped,
        emojis,
        crate::app::lib::emoji_formatter::Options::default(),
        prefers_autoplay,
    )
    .into_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn previews_follow_local_remote_blank_limit_and_emoji_branches() {
        assert_eq!(preview_text(true, "first\nsecond"), "first");
        assert_eq!(
            preview_text(false, "<p>Hello <strong>world</strong></p><p>ignored</p>"),
            "Hello world"
        );
        assert_eq!(preview_text(false, "plain text"), "");
        assert_eq!(preview_text(false, &"<div>".repeat(401)), "");
        assert_eq!(render_preview("   ", &[], false), "");
        let emoji = crate::app::lib::emoji_formatter::CustomEmoji {
            shortcode: "wave".to_owned(),
            original_url: "https://example.test/wave.gif".to_owned(),
            static_url: "https://example.test/wave.png".to_owned(),
        };
        let rendered = render_preview("<hello> :wave:", &[emoji], false);
        assert!(rendered.starts_with("&lt;hello&gt; "));
        assert!(rendered.contains("class=\"emojione custom-emoji\""));
        assert!(rendered.contains("src=\"https://example.test/wave.png\""));
    }
}
