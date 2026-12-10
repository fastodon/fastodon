use crate::vendor::ruby_string::is_blank;
use chrono::Utc;
use openssl::hash::MessageDigest;
use openssl::pkey::PKey;
use openssl::sign::Signer;
use sqlx::PgPool;

use crate::app::lib::request::{Environment, PreparedRequest};
use crate::app::lib::webhooks::payload_renderer::PayloadRenderer;
use crate::error::{AppError, AppResult};
use crate::models::webhook::Webhook;

pub async fn perform(
    pool: &PgPool,
    environment: &Environment,
    webhook_id: i64,
    body: &str,
) -> AppResult<()> {
    let Some(webhook) = Webhook::find(pool, webhook_id).await? else {
        return Ok(());
    };
    let body = match webhook.template.as_deref() {
        Some(template) if !is_blank(template) => PayloadRenderer::new(body)
            .map_err(|error| AppError::Internal(error.to_string()))?
            .render(template),
        _ => body.to_owned(),
    };
    let signature = signature(&webhook.secret, &body)?;
    let date = httpdate::fmt_http_date(Utc::now().into());
    let mut request = PreparedRequest::new(
        "post",
        &webhook.url,
        &date,
        Some(body.into_bytes()),
        environment,
    )
    .map_err(|error| AppError::Internal(format!("{error:?}")))?;
    request
        .allow_local()
        .add_headers("Content-Type", "application/json")
        .add_headers("X-Hub-Signature", &format!("sha256={signature}"));
    let code = crate::app::lib::request::detached(move || {
        request.perform(None).map(|response| response.code)
    })
    .await
    .map_err(|error| AppError::Internal(format!("{error:?}")))?;

    if crate::app::helpers::json_ld_helper::response_successful(code)
        || crate::app::helpers::json_ld_helper::response_error_unsalvageable(code)
    {
        Ok(())
    } else {
        Err(AppError::Internal(format!(
            "unexpected response: HTTP {code}"
        )))
    }
}

pub fn signature(secret: &str, body: &str) -> AppResult<String> {
    let key =
        PKey::hmac(secret.as_bytes()).map_err(|error| AppError::Internal(error.to_string()))?;
    let mut signer = Signer::new(MessageDigest::sha256(), &key)
        .map_err(|error| AppError::Internal(error.to_string()))?;
    signer
        .update(body.as_bytes())
        .map_err(|error| AppError::Internal(error.to_string()))?;
    let bytes = signer
        .sign_to_vec()
        .map_err(|error| AppError::Internal(error.to_string()))?;
    Ok(crate::vendor::hex::lower(&bytes))
}
