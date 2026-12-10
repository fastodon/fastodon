pub fn filter(env: &super::Env, rails_env: super::env::RailsEnv) -> tracing_subscriber::EnvFilter {
    if let Ok(filter) = tracing_subscriber::EnvFilter::try_from_default_env() {
        return filter;
    }
    rails_filter(env, rails_env)
}

pub fn init(
    env: &super::Env,
    rails_env: super::env::RailsEnv,
    program: &str,
) -> Result<Option<super::opentelemetry::Telemetry>, opentelemetry_otlp::ExporterBuildError> {
    use tracing_subscriber::layer::SubscriberExt;
    use tracing_subscriber::util::SubscriberInitExt;

    let filter = filter(env, rails_env);
    if super::opentelemetry::enabled(env) {
        let telemetry = super::opentelemetry::build(env, program)?;
        tracing_subscriber::registry()
            .with(filter)
            .with(tracing_subscriber::fmt::layer())
            .with(tracing_opentelemetry::layer().with_tracer(telemetry.tracer()))
            .init();
        Ok(Some(telemetry))
    } else {
        tracing_subscriber::registry()
            .with(filter)
            .with(tracing_subscriber::fmt::layer())
            .init();
        Ok(None)
    }
}

fn rails_filter(
    env: &super::Env,
    rails_env: super::env::RailsEnv,
) -> tracing_subscriber::EnvFilter {
    let default = if rails_env.is_production() {
        "info"
    } else {
        "debug"
    };
    let level = match super::env::fetch(env, "RAILS_LOG_LEVEL", default) {
        "fatal" => "error",
        "unknown" => "off",
        value => value,
    };
    tracing_subscriber::EnvFilter::try_new(level).unwrap_or_else(|_| default.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rails_log_level_is_the_fallback_for_rust_log() {
        let mut env = crate::config::Env::new();
        assert_eq!(
            rails_filter(&env, crate::config::env::RailsEnv::Test).to_string(),
            "debug"
        );
        assert_eq!(
            rails_filter(&env, crate::config::env::RailsEnv::Production).to_string(),
            "info"
        );
        env.insert("RAILS_LOG_LEVEL".to_owned(), "warn".to_owned());
        assert_eq!(
            rails_filter(&env, crate::config::env::RailsEnv::Production).to_string(),
            "warn"
        );
        env.insert("RAILS_LOG_LEVEL".to_owned(), "fatal".to_owned());
        assert_eq!(
            rails_filter(&env, crate::config::env::RailsEnv::Production).to_string(),
            "error"
        );
    }
}
