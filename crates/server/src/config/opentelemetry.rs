use opentelemetry::trace::TracerProvider as _;
use opentelemetry::KeyValue;
use opentelemetry_sdk::trace::SdkTracerProvider;
use opentelemetry_sdk::Resource;

pub struct Telemetry {
    provider: SdkTracerProvider,
}

impl Telemetry {
    pub fn tracer(&self) -> opentelemetry_sdk::trace::SdkTracer {
        self.provider.tracer("mastodon")
    }
}

impl Drop for Telemetry {
    fn drop(&mut self) {
        let _ = self.provider.shutdown();
    }
}

pub fn enabled(env: &super::Env) -> bool {
    env.keys().any(|name| {
        name.find("OTEL_")
            .is_some_and(|start| name[start + 5..].find("_ENDPOINT").is_some())
    })
}

pub fn build(
    env: &super::Env,
    program: &str,
) -> Result<Telemetry, opentelemetry_otlp::ExporterBuildError> {
    use opentelemetry_otlp::WithExportConfig as _;

    // The Ruby exporter (opentelemetry-exporter-otlp) speaks only http/protobuf and does not
    // read OTEL_EXPORTER_OTLP_PROTOCOL, so neither does this one.
    let exporter = opentelemetry_otlp::SpanExporter::builder()
        .with_http()
        .with_protocol(opentelemetry_otlp::Protocol::HttpBinary)
        .build()?;
    let prefix = super::env::fetch(env, "OTEL_SERVICE_NAME_PREFIX", "mastodon");
    let separator = super::env::fetch(env, "OTEL_SERVICE_NAME_SEPARATOR", "/");
    let service_name = format!("{prefix}{separator}{program}");
    let version = crate::support::mastodon::version::to_s_from_env(env);
    let mut attributes = vec![KeyValue::new("service.version", version)];
    if let Some(commit) = crate::support::mastodon::version::source_commit(env) {
        attributes.push(KeyValue::new("vcs.repository.ref.revision", commit));
        attributes.push(KeyValue::new(
            "vcs.repository.url.full",
            crate::support::mastodon::version::source_base_url_from_env(env),
        ));
    }
    let resource = Resource::builder()
        .with_service_name(service_name)
        .with_attributes(attributes)
        .build();
    let provider = SdkTracerProvider::builder()
        .with_resource(resource)
        .with_batch_exporter(exporter)
        .build();
    opentelemetry::global::set_text_map_propagator(
        opentelemetry::propagation::TextMapCompositePropagator::new(vec![
            Box::new(opentelemetry_sdk::propagation::TraceContextPropagator::new()),
            Box::new(opentelemetry_sdk::propagation::BaggagePropagator::new()),
        ]),
    );
    opentelemetry::global::set_tracer_provider(provider.clone());
    Ok(Telemetry { provider })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoint_variable_detection_matches_the_initializer() {
        let mut env = crate::config::Env::new();
        assert!(!enabled(&env));
        env.insert(
            "OTEL_EXPORTER_OTLP_TRACES_ENDPOINT".to_owned(),
            String::new(),
        );
        assert!(enabled(&env));
        env.clear();
        env.insert("XOTEL_A_ENDPOINT_SUFFIX".to_owned(), String::new());
        assert!(enabled(&env));
        env.clear();
        env.insert("OTEL_ENDPOINT".to_owned(), String::new());
        assert!(!enabled(&env));
        env.insert("OTEL__ENDPOINT".to_owned(), String::new());
        assert!(enabled(&env));
    }
}
