use crate::vendor::ruby_string::is_blank;
use serde_json::{Map, Value};
use sqlx::PgPool;

use crate::app::lib::inline_renderer::Renderer;
use crate::error::{AppError, AppResult};
use crate::models::notification::NotificationRow;
use crate::models::web_push_subscription::WebPushSubscription;

#[derive(Debug, Clone)]
pub struct Notification<'a> {
    pub access_token: &'a str,
    pub preferred_locale: Option<&'a str>,
    pub notification_id: i64,
    pub notification_type: &'a str,
    pub icon: &'a str,
    pub from_display_name: &'a str,
    pub from_username: &'a str,
    pub from_note: &'a str,
    pub target_spoiler_text: Option<&'a str>,
    pub target_text: Option<&'a str>,
}

pub fn serialize(notification: &Notification<'_>) -> Value {
    let locale = notification.preferred_locale.unwrap_or("en");
    let name = if is_blank(notification.from_display_name) {
        notification.from_username
    } else {
        notification.from_display_name
    };
    let source = notification
        .target_spoiler_text
        .filter(|value| !is_blank(value))
        .or(notification.target_text)
        .unwrap_or(notification.from_note);
    let body = truncate(
        &crate::vendor::html_entities::decode(&strip_tags(source)),
        140,
    );

    let mut output = Map::new();
    output.insert(
        "access_token".to_owned(),
        Value::String(notification.access_token.to_owned()),
    );
    output.insert(
        "preferred_locale".to_owned(),
        Value::String(locale.to_owned()),
    );
    output.insert(
        "notification_id".to_owned(),
        Value::from(notification.notification_id),
    );
    output.insert(
        "notification_type".to_owned(),
        Value::String(notification.notification_type.to_owned()),
    );
    output.insert(
        "icon".to_owned(),
        Value::String(notification.icon.to_owned()),
    );
    output.insert(
        "title".to_owned(),
        Value::String(super::web_notification_i18n::subject(
            locale,
            notification.notification_type,
            name,
        )),
    );
    output.insert("body".to_owned(), Value::String(body));
    Value::Object(output)
}

pub async fn render(
    pool: &PgPool,
    renderer: &Renderer,
    notification: &NotificationRow,
    subscription: &WebPushSubscription,
) -> AppResult<Value> {
    let from = crate::models::account::find_by_id(pool, notification.from_account_id)
        .await?
        .ok_or(AppError::NotFound)?;
    let access_token = subscription
        .associated_access_token(pool)
        .await?
        .ok_or(AppError::NotFound)?;
    let locale = subscription.locale(pool).await?;

    let target = match notification.target_status_id(pool).await? {
        Some(id) => {
            sqlx::query_as::<_, (Option<String>, String)>(
                "SELECT spoiler_text, text FROM statuses WHERE id=$1",
            )
            .bind(id)
            .fetch_optional(pool)
            .await?
        }
        None => None,
    };
    let (spoiler, text) = match &target {
        Some((spoiler, text)) => (spoiler.as_deref(), Some(text.as_str())),
        None => (None, None),
    };
    let icon_source = from.avatar_static_url(&renderer.paperclip);
    let icon = renderer.ctx.full_asset_url(&icon_source);
    let kind = notification
        .resolved_type()
        .map(|kind| match kind {
            crate::models::notification::NotificationType::Known(known) => known.name().to_owned(),
            crate::models::notification::NotificationType::Other(name) => name,
        })
        .ok_or(AppError::NotFound)?;

    Ok(serialize(&Notification {
        access_token: &access_token,
        preferred_locale: locale.as_deref(),
        notification_id: notification.id,
        notification_type: &kind,
        icon: &icon,
        from_display_name: &from.display_name,
        from_username: &from.username,
        from_note: &from.note,
        target_spoiler_text: spoiler,
        target_text: text,
    }))
}

fn strip_tags(html: &str) -> String {
    let document = crate::vendor::html_parse::parse_fragment(html);
    let text: String = crate::vendor::html5_serialize::Dom::from_html(&document)
        .iter()
        .map(crate::vendor::html5_serialize::Dom::text_content)
        .collect();
    crate::vendor::html5_serialize::serialize(&[crate::vendor::html5_serialize::Dom::Text(text)])
}

fn truncate(value: &str, length: usize) -> String {
    let count = value.chars().count();
    if count <= length {
        return value.to_owned();
    }
    let omission = "...";
    let keep = length.saturating_sub(omission.chars().count());
    value.chars().take(keep).chain(omission.chars()).collect()
}
