use sqlx::PgPool;

use crate::app::lib::activitypub_tag_manager::{Target, Uris};
use crate::app::lib::request::Environment;
use crate::app::services::verify_link_service;
use crate::error::{AppError, AppResult};
use crate::models::account;

pub async fn perform(
    pool: &PgPool,
    uris: &Uris,
    account_id: i64,
    now: chrono::NaiveDateTime,
    date: &str,
    environment: &Environment,
) -> AppResult<()> {
    let mut row = match account::find(pool, account_id).await {
        Ok(row) => row,
        Err(AppError::NotFound) => return Ok(()),
        Err(error) => return Err(error),
    };

    let Some(link_back) = uris.url_for(&Target::Account(
        crate::app::lib::inline_renderer::account_ref(&row),
    )) else {
        return Ok(());
    };

    let mut entries = match row.fields.clone() {
        Some(serde_json::Value::Array(entries)) => entries,
        _ => return Ok(()),
    };

    let local = row.is_local();
    let mut changed = false;
    for entry in &mut entries {
        let serde_json::Value::Object(map) = entry else {
            continue;
        };
        let Some(mut field) = field_from(map, local) else {
            continue;
        };
        if !field.requires_verification() {
            continue;
        }
        if verify_link_service::call(&mut field, &link_back, now, date, environment).await {
            field.mark_verified_in(map, now);
            changed = true;
        }
    }

    if !changed {
        return Ok(());
    }

    row.fields = Some(serde_json::Value::Array(entries));
    account::update_full(pool, &mut row).await
}

fn field_from(
    map: &serde_json::Map<String, serde_json::Value>,
    local: bool,
) -> Option<crate::models::account_field::Field> {
    let name = map.get("name")?.as_str()?.to_owned();
    let value = map.get("value")?.as_str()?.to_owned();
    let verified_at = match map.get("verified_at") {
        None | Some(serde_json::Value::Null) => None,
        Some(value) => Some(value.as_str()?.to_owned()),
    };
    crate::models::account_field::Field::try_from_attributes(
        local,
        &name,
        &value,
        verified_at.as_deref(),
    )
}
