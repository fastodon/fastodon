//! `config/initializers/stoplight.rb`: the lights' shared Redis data store, and the
//! `storage:object` light. The other lights it registers are built where they run
//! (`api/v1/donation_campaigns_controller.rs`, `services/concerns/search_stoplight.rs`).

use redis::aio::ConnectionManager;
use tokio::sync::OnceCell;

use crate::vendor::stoplight::Light;

pub const STORAGE_OBJECT: &str = "storage:object";

pub const STORAGE_OBJECT_COOL_OFF_TIME: i64 = 30;

pub const STORAGE_OBJECT_THRESHOLD: f64 = 10.0;

/// The AWS SDK's transport failure, the one error `storage:object` counts.
pub const NETWORKING_ERROR: &str = "Seahorse::Client::NetworkingError";

/// `config.data_store = Stoplight::DataStore::Redis.new(RedisConnection.new.connection)`,
/// connected on first use. `None` while Redis cannot be reached: Stoplight's fail-safe
/// data store then lets the guarded code run.
pub async fn data_store() -> Option<ConnectionManager> {
    static DATA_STORE: OnceCell<ConnectionManager> = OnceCell::const_new();
    DATA_STORE
        .get_or_try_init(crate::config::redis::connect)
        .await
        .ok()
        .cloned()
}

/// `Stoplight.register('storage:object', cool_off_time: 30, threshold: 10,
/// tracked_errors: [Seahorse::Client::NetworkingError])`
pub fn storage_object() -> Light {
    let mut light = Light::new(
        STORAGE_OBJECT,
        STORAGE_OBJECT_COOL_OFF_TIME,
        STORAGE_OBJECT_THRESHOLD,
    );
    light.error_tracking_policy.tracked = vec![NETWORKING_ERROR.to_owned()];
    light
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn storage_object_counts_only_networking_errors() {
        let light = storage_object();

        assert_eq!(light.name, "storage:object");
        assert_eq!(light.cool_off_time, 30);
        assert_eq!(light.threshold, 10.0);
        assert!(light.error_tracking_policy.track(NETWORKING_ERROR));
        assert!(!light.error_tracking_policy.track("StandardError"));
    }
}
