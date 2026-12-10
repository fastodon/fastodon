use crate::vendor::stoplight::Light;

pub const STOPLIGHT_COOL_OFF_TIME: i64 = 5 * 60;

pub const STOPLIGHT_THRESHOLD: f64 = 10.0;

pub const NAME: &str = "search:elasticsearch";

pub const TRACKED_ERRORS: [&str; 4] = [
    "Faraday::ConnectionFailed",
    "Errno::ENETUNREACH",
    "OpenSSL::SSL::SSLError",
    "Elastic::Transport::Transport::Error",
];

pub fn elastic_stoplight_wrapper() -> Light {
    let mut light = Light::new(NAME, STOPLIGHT_COOL_OFF_TIME, STOPLIGHT_THRESHOLD);
    light.error_tracking_policy = crate::vendor::stoplight::ErrorTrackingPolicy {
        tracked: TRACKED_ERRORS
            .iter()
            .map(|name| (*name).to_owned())
            .collect(),
        skipped: Vec::new(),
    };
    light
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_four_upstream_errors_open_the_circuit() {
        let policy = elastic_stoplight_wrapper().error_tracking_policy;

        assert!(policy.track("Faraday::ConnectionFailed"));
        assert!(policy.track("Elastic::Transport::Transport::Error"));
        assert!(!policy.track("Parslet::ParseFailed"));
        assert!(!policy.track("RuntimeError"));
    }
}
