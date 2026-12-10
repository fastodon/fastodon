//! `Admin::ServerCheck::SoftwareVersionRunner`.

use serde_json::Value;

use super::result::CheckResult;
use super::runner::Context;
use crate::models::admin_server_check::Severity;
use crate::models::software_update::{SoftwareUpdate, UpdateType};

pub async fn run(context: &Context<'_>) -> Result<CheckResult, String> {
    let config = context.config;
    let mut severity = Severity::Warning;

    if !SoftwareUpdate::check_enabled(&config.software_update_url) {
        return Ok(CheckResult::ok().severity(severity));
    }

    let updates = SoftwareUpdate::pending_to_a(
        context.pool,
        &config.software_update_url,
        &config.runtime_version,
    )
    .await
    .map_err(|error| error.to_string())?;
    if updates.is_empty() {
        return Ok(CheckResult::ok().severity(severity));
    }

    let reason = if updates.iter().any(|update| update.urgent) {
        severity = Severity::Critical;
        "urgent"
    } else if updates
        .iter()
        .any(|update| UpdateType::from_i32(update.kind) == Some(UpdateType::Patch))
    {
        "patch"
    } else {
        "regular"
    };

    Ok(CheckResult::pending()
        .data([("reason", Value::String(reason.to_owned()))])
        .severity(severity))
}
