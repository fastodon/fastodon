//! `Admin::ServerCheck::ElasticSearchRunner`.

use serde_json::Value;

use super::result::CheckResult;
use super::runner::Context;
use crate::app::chewy::Index;
use crate::models::admin_server_check::Severity;

/// `REQUIRED_VERSION`.
pub const REQUIRED_VERSION: &str = "7.x";

pub async fn run(context: &Context<'_>) -> Result<CheckResult, String> {
    let config = context.config;
    let elasticsearch = &config.elasticsearch;
    if !elasticsearch.enabled {
        return Ok(CheckResult::ok());
    }
    match check(context).await {
        Ok(result) => Ok(result),
        // `rescue Faraday::ConnectionFailed, Elastic::Transport::Transport::Error, ...`
        Err(error) => Ok(CheckResult::error(error.to_string())),
    }
}

async fn check(context: &Context<'_>) -> Result<CheckResult, crate::config::chewy::Error> {
    let config = context.config;
    let elasticsearch = &config.elasticsearch;
    let severity = Severity::Warning;
    let pending =
        |pairs: Vec<(&'static str, Value)>| CheckResult::pending().data(pairs).severity(severity);
    let reason = |reason: &str| ("reason", Value::String(reason.to_owned()));

    // `running_version` rescues a failed `Chewy.client.info` as `nil`.
    let info = elasticsearch.system_info().await.ok();
    let version = |field: &str| {
        info.as_ref()
            .and_then(|info| info.get("version"))
            .and_then(|version| version.get(field))
            .and_then(Value::as_str)
            .filter(|value| !crate::vendor::ruby_string::is_blank(value))
            .map(str::to_owned)
    };
    let Some(running_version) = version("number") else {
        return Ok(pending(vec![
            reason("running_check"),
            ("running_version", Value::String("missing".to_owned())),
        ]));
    };
    let wire_version = version("minimum_wire_compatibility_version");
    if !compatible_version(&running_version, wire_version.as_deref()) {
        return Ok(pending(vec![
            reason("version_check"),
            ("running_version", Value::String(running_version)),
            (
                "required_version",
                Value::String(REQUIRED_VERSION.to_owned()),
            ),
        ]));
    }

    let health = elasticsearch.cluster_health().await?;
    let status = health
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let nodes = health
        .get("number_of_nodes")
        .and_then(Value::as_i64)
        .unwrap_or_default();
    if status == "red" {
        return Ok(pending(vec![reason("cluster_health_red")]));
    }

    let mut mismatched = Vec::new();
    for index in Index::ALL {
        if elasticsearch.index_mapping(index).await?.as_ref() != Some(&index.mappings()) {
            mismatched.push(index.base_name());
        }
    }
    if !mismatched.is_empty() {
        return Ok(pending(vec![
            reason("index_mismatch"),
            ("mismatched_indexes", names(&mismatched)),
            (
                "mismatched_indexes_str",
                Value::String(mismatched.join(" ")),
            ),
        ]));
    }

    let mut specifications = Vec::new();
    for index in Index::ALL {
        if elasticsearch.specification_changed(index).await? {
            specifications.push(index.base_name());
        }
    }
    if !specifications.is_empty() {
        return Ok(pending(vec![
            reason("analysis_index_mismatch"),
            ("mismatched_specifications_indexes", names(&specifications)),
            (
                "mismatched_specifications_indexes_str",
                Value::String(specifications.join(" ")),
            ),
        ]));
    }

    let single_node_preset = config.es_preset == "single_node_cluster";
    if nodes < 2 && !single_node_preset {
        return Ok(pending(vec![reason("preset_single_node")]));
    }
    if single_node_preset
        && elasticsearch
            .specifications_replicas()
            .await?
            .is_some_and(|replicas| replicas > 0)
    {
        return Ok(pending(vec![reason("reset_chewy")]));
    }
    if status == "yellow" {
        return Ok(pending(vec![reason("cluster_health_yellow")]));
    }
    let preset_matches = if single_node_preset {
        nodes == 1
    } else {
        nodes > 1
    };
    if !preset_matches {
        return Ok(pending(vec![reason("preset")]));
    }

    Ok(CheckResult::ok())
}

fn names(names: &[&str]) -> Value {
    Value::Array(
        names
            .iter()
            .map(|name| Value::String((*name).to_owned()))
            .collect(),
    )
}

/// `running_version_ok? || compatible_wire_version_ok?`, comparing `Gem::Version`s against
/// `7.x`; an unparsable version is incompatible.
pub fn compatible_version(running: &str, wire: Option<&str>) -> bool {
    version_major(running).is_some_and(|major| major >= 7)
        || wire.and_then(version_major).is_some_and(|major| major >= 7)
}

fn version_major(version: &str) -> Option<u64> {
    version.split('.').next()?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seven_or_a_compatible_wire_version_is_required() {
        assert!(compatible_version("7.17.0", None));
        assert!(compatible_version("8.12.0", Some("7.17.0")));
        assert!(compatible_version("9.0.0", Some("8.0.0")));
        assert!(compatible_version("6.8.0", Some("7.17.0")));
        assert!(!compatible_version("6.8.0", Some("6.8.0")));
        assert!(!compatible_version("invalid", None));
    }
}
