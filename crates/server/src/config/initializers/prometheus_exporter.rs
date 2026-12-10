use crate::config::{env, Env};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub enabled: bool,
    pub local: bool,
    pub detailed: bool,
    pub sidekiq_detailed: bool,
    pub local_host: String,
    pub local_port: u16,
    pub remote_host: String,
    pub remote_port: u16,
}

impl Config {
    pub fn resolve(environment: &Env) -> Self {
        Self {
            enabled: env::is_true(environment, "MASTODON_PROMETHEUS_EXPORTER_ENABLED"),
            local: env::is_true(environment, "MASTODON_PROMETHEUS_EXPORTER_LOCAL"),
            detailed: env::is_true(
                environment,
                "MASTODON_PROMETHEUS_EXPORTER_WEB_DETAILED_METRICS",
            ),
            sidekiq_detailed: env::is_true(
                environment,
                "MASTODON_PROMETHEUS_EXPORTER_SIDEKIQ_DETAILED_METRICS",
            ),
            local_host: env::fetch(
                environment,
                "MASTODON_PROMETHEUS_EXPORTER_HOST",
                "localhost",
            )
            .to_owned(),
            local_port: port(environment, "MASTODON_PROMETHEUS_EXPORTER_PORT", 9394),
            remote_host: env::fetch(environment, "PROMETHEUS_EXPORTER_HOST", "localhost")
                .to_owned(),
            remote_port: port(environment, "PROMETHEUS_EXPORTER_PORT", 9394),
        }
    }
}

fn port(environment: &Env, key: &str, default: u16) -> u16 {
    env::get(environment, key)
        .map(|value| value.parse::<u16>().unwrap_or(0))
        .unwrap_or(default)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mastodon_and_exporter_namespaces_resolve_independently() {
        let environment = [
            (
                "MASTODON_PROMETHEUS_EXPORTER_ENABLED".to_owned(),
                "true".to_owned(),
            ),
            (
                "MASTODON_PROMETHEUS_EXPORTER_LOCAL".to_owned(),
                "true".to_owned(),
            ),
            (
                "MASTODON_PROMETHEUS_EXPORTER_WEB_DETAILED_METRICS".to_owned(),
                "true".to_owned(),
            ),
            (
                "MASTODON_PROMETHEUS_EXPORTER_SIDEKIQ_DETAILED_METRICS".to_owned(),
                "true".to_owned(),
            ),
            (
                "MASTODON_PROMETHEUS_EXPORTER_HOST".to_owned(),
                "127.0.0.2".to_owned(),
            ),
            (
                "MASTODON_PROMETHEUS_EXPORTER_PORT".to_owned(),
                "9494".to_owned(),
            ),
            (
                "PROMETHEUS_EXPORTER_HOST".to_owned(),
                "collector".to_owned(),
            ),
            ("PROMETHEUS_EXPORTER_PORT".to_owned(), "9595".to_owned()),
        ]
        .into_iter()
        .collect();
        assert_eq!(
            Config::resolve(&environment),
            Config {
                enabled: true,
                local: true,
                detailed: true,
                sidekiq_detailed: true,
                local_host: "127.0.0.2".to_owned(),
                local_port: 9494,
                remote_host: "collector".to_owned(),
                remote_port: 9595,
            }
        );
    }
}
