use chrono::{DateTime, Utc};

pub mod color {
    pub const GREEN: &str = "green";
    pub const YELLOW: &str = "yellow";
    pub const RED: &str = "red";
}

pub mod state {
    pub const UNLOCKED: &str = "unlocked";
    pub const LOCKED_GREEN: &str = "locked_green";
    pub const LOCKED_RED: &str = "locked_red";
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Color {
    Green,
    Yellow,
    Red,
}

impl Color {
    pub fn name(self) -> &'static str {
        match self {
            Self::Green => color::GREEN,
            Self::Yellow => color::YELLOW,
            Self::Red => color::RED,
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            color::GREEN => Some(Self::Green),
            color::YELLOW => Some(Self::Yellow),
            color::RED => Some(Self::Red),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Unlocked,
    LockedGreen,
    LockedRed,
}

impl State {
    pub fn name(self) -> &'static str {
        match self {
            Self::Unlocked => state::UNLOCKED,
            Self::LockedGreen => state::LOCKED_GREEN,
            Self::LockedRed => state::LOCKED_RED,
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            state::UNLOCKED => Some(Self::Unlocked),
            state::LOCKED_GREEN => Some(Self::LockedGreen),
            state::LOCKED_RED => Some(Self::LockedRed),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub error_class: String,
    pub error_message: String,
    pub time: DateTime<Utc>,
}

impl Failure {
    pub fn from_error(error_class: &str, error_message: &str, time: DateTime<Utc>) -> Self {
        Self {
            error_class: error_class.to_owned(),
            error_message: error_message.to_owned(),
            time,
        }
    }

    pub fn occurred_at(&self) -> DateTime<Utc> {
        self.time
    }
}

/// An error `Light#run` can count: Ruby's `error.class.name` and `error.message`.
pub trait TrackedError {
    fn error_class(&self) -> &str;
    fn error_message(&self) -> String;
}

impl TrackedError for Failure {
    fn error_class(&self) -> &str {
        &self.error_class
    }

    fn error_message(&self) -> String {
        self.error_message.clone()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StateSnapshot {
    pub breached_at: Option<DateTime<Utc>>,
    pub locked_state: State,
    pub recovery_scheduled_after: Option<DateTime<Utc>>,
    pub recovery_started_at: Option<DateTime<Utc>>,
    pub time: DateTime<Utc>,
}

impl StateSnapshot {
    pub fn color(&self) -> Color {
        if self.locked_state == State::LockedGreen {
            Color::Green
        } else if self.locked_state == State::LockedRed {
            Color::Red
        } else if self
            .recovery_scheduled_after
            .is_some_and(|scheduled| scheduled < self.time)
            || self.recovery_started_at.is_some()
        {
            Color::Yellow
        } else if self.breached_at.is_some() {
            Color::Red
        } else {
            Color::Green
        }
    }

    pub fn is_recovery_started(&self) -> bool {
        self.recovery_started_at
            .is_some_and(|started| started <= self.time)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RedLight {
    pub light_name: String,
    pub cool_off_time: i64,
    pub retry_after: Option<DateTime<Utc>>,
}

impl std::fmt::Display for RedLight {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.light_name)
    }
}

impl std::error::Error for RedLight {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MetricsSnapshot {
    pub successes: Option<i64>,
    pub errors: Option<i64>,
    pub consecutive_errors: i64,
    pub consecutive_successes: i64,
    pub last_error: Option<Failure>,
    pub last_success_at: Option<DateTime<Utc>>,
}

impl MetricsSnapshot {
    pub fn requests(&self) -> Option<i64> {
        match (self.successes, self.errors) {
            (Some(successes), Some(errors)) => Some(successes + errors),
            _ => None,
        }
    }

    pub fn error_rate(&self) -> Option<f64> {
        let requests = self.requests()?;
        if requests == 0 {
            Some(0.0)
        } else {
            let errors = self.errors.unwrap_or_default();
            Some(errors as f64 / requests as f64)
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TrafficControl {
    ConsecutiveErrors,
    ErrorRate { min_requests: i64 },
}

impl TrafficControl {
    pub fn stop_traffic(&self, threshold: f64, metrics: &MetricsSnapshot) -> bool {
        match self {
            Self::ConsecutiveErrors => metrics.consecutive_errors >= threshold as i64,
            Self::ErrorRate { min_requests } => {
                let (Some(error_rate), Some(requests)) = (metrics.error_rate(), metrics.requests())
                else {
                    panic!("accepts only windowed metrics");
                };
                requests >= *min_requests && error_rate >= threshold
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrafficRecovery;

impl TrafficRecovery {
    pub fn determine_color(recovery_threshold: i64, metrics: &MetricsSnapshot) -> Color {
        if metrics.consecutive_errors > 0 {
            Color::Red
        } else if metrics.consecutive_successes >= recovery_threshold {
            Color::Green
        } else {
            Color::Yellow
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct ErrorTrackingPolicy {
    pub tracked: Vec<String>,
    pub skipped: Vec<String>,
}

impl ErrorTrackingPolicy {
    pub fn track(&self, error_class: &str) -> bool {
        !self.skipped.iter().any(|matcher| matcher == error_class)
            && self.tracked.iter().any(|matcher| matcher == error_class)
    }
}

pub const TRANSITION_TO_GREEN: &str = include_str!("stoplight/transition_to_green.lua");
pub const TRANSITION_TO_YELLOW: &str = include_str!("stoplight/transition_to_yellow.lua");
pub const TRANSITION_TO_RED: &str = include_str!("stoplight/transition_to_red.lua");

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeySpace {
    pub system_id: String,
    pub light_id: String,
}

impl KeySpace {
    pub fn hash_name(name: &str) -> String {
        let digest = openssl::hash::hash(openssl::hash::MessageDigest::sha256(), name.as_bytes())
            .expect("SHA-256 is available");
        crate::vendor::hex::lower(&digest)[..12].to_owned()
    }

    pub fn build(system_name: &str, light_name: &str) -> Self {
        Self {
            system_id: Self::hash_name(system_name),
            light_id: Self::hash_name(light_name),
        }
    }

    pub fn key(&self, pieces: &[&str]) -> String {
        let mut out = format!("stoplight:v5:{}:{{{}}}", self.system_id, self.light_id);
        for piece in pieces {
            out.push(':');
            out.push_str(piece);
        }
        out
    }

    pub fn state_key(&self) -> String {
        self.key(&["state"])
    }
}

pub struct StateStore<'a> {
    pub key_space: &'a KeySpace,
    pub cool_off_time: i64,
}

impl StateStore<'_> {
    pub async fn set_state(
        &self,
        redis: &mut redis::aio::ConnectionManager,
        state: State,
    ) -> Result<State, redis::RedisError> {
        let _: () = redis::AsyncCommands::hset(
            redis,
            self.key_space.state_key(),
            "locked_state",
            state.name(),
        )
        .await?;
        Ok(state)
    }

    pub async fn clear(
        &self,
        redis: &mut redis::aio::ConnectionManager,
    ) -> Result<(), redis::RedisError> {
        let _: i64 = redis::AsyncCommands::del(redis, self.key_space.state_key()).await?;
        Ok(())
    }

    pub async fn state_snapshot(
        &self,
        redis: &mut redis::aio::ConnectionManager,
        now: DateTime<Utc>,
    ) -> Result<StateSnapshot, redis::RedisError> {
        let fields: Vec<Option<String>> = redis::cmd("HMGET")
            .arg(self.key_space.state_key())
            .arg("breached_at")
            .arg("locked_state")
            .arg("recovery_scheduled_after")
            .arg("recovery_started_at")
            .query_async(redis)
            .await?;

        let at = |index: usize| -> Option<DateTime<Utc>> {
            fields
                .get(index)
                .and_then(|value| value.as_deref())
                .map(|raw| float_time(crate::vendor::ruby_coerce::to_f(raw)))
        };

        Ok(StateSnapshot {
            breached_at: at(0),
            locked_state: fields
                .get(1)
                .and_then(|value| value.as_deref())
                .and_then(State::from_name)
                .unwrap_or(State::Unlocked),
            recovery_scheduled_after: at(2),
            recovery_started_at: at(3),
            time: now,
        })
    }

    pub async fn transition_to_color(
        &self,
        redis: &mut redis::aio::ConnectionManager,
        color: Color,
        now: DateTime<Utc>,
    ) -> Result<bool, redis::RedisError> {
        let current = time_float(now);
        let state_key = self.key_space.state_key();

        let changed: i64 = match color {
            Color::Green => {
                crate::vendor::redis_script!(TRANSITION_TO_GREEN)
                    .key(&state_key)
                    .arg(current)
                    .invoke_async(redis)
                    .await?
            }
            Color::Yellow => {
                crate::vendor::redis_script!(TRANSITION_TO_YELLOW)
                    .key(&state_key)
                    .arg(current)
                    .invoke_async(redis)
                    .await?
            }
            Color::Red => {
                crate::vendor::redis_script!(TRANSITION_TO_RED)
                    .key(&state_key)
                    .arg(current)
                    .arg(current + self.cool_off_time as f64)
                    .invoke_async(redis)
                    .await?
            }
        };

        Ok(changed == 1)
    }
}

pub fn time_float(time: DateTime<Utc>) -> f64 {
    time.timestamp() as f64 + f64::from(time.timestamp_subsec_nanos()) / 1_000_000_000.0
}

pub fn float_time(seconds: f64) -> DateTime<Utc> {
    let whole = seconds.trunc() as i64;
    let nanos = ((seconds - seconds.trunc()) * 1_000_000_000.0).round() as u32;
    DateTime::from_timestamp(whole, nanos)
        .unwrap_or_else(|| DateTime::from_timestamp(0, 0).expect("epoch"))
}

pub const RELEASE_LOCK: &str = include_str!("stoplight/release_lock.lua");
pub const RECORD_SUCCESS: &str = include_str!("stoplight/record_success.lua");
pub const RECORD_FAILURE: &str = include_str!("stoplight/record_failure.lua");

pub const METRICS_TTL_SECONDS: i64 = 86_400 * 7;

pub fn serialize_exception(error_class: &str, error_message: &str, timestamp: f64) -> String {
    let node = crate::vendor::ruby_json::node_from_value(&serde_json::json!({
        "error": { "class": error_class, "message": error_message },
        "time": timestamp,
    }));
    crate::vendor::ruby_json::generate(&node).unwrap_or_default()
}

pub fn deserialize_failure(failure_json: Option<&str>) -> Option<Failure> {
    let object: serde_json::Value = serde_json::from_str(failure_json?).ok()?;
    let error = object.get("error")?;
    Some(Failure {
        error_class: error.get("class")?.as_str()?.to_owned(),
        error_message: error.get("message")?.as_str()?.to_owned(),
        time: float_time(object.get("time")?.as_f64()?),
    })
}

pub struct RecoveryLockStore<'a> {
    pub key_space: &'a KeySpace,
    pub cool_off_time: i64,
}

impl RecoveryLockStore<'_> {
    pub fn lock_key(&self) -> String {
        self.key_space.key(&["locks", "recovery"])
    }

    pub fn lock_timeout_milliseconds(&self) -> i64 {
        self.cool_off_time * 1_000
    }

    pub async fn acquire_lock(
        &self,
        redis: &mut redis::aio::ConnectionManager,
    ) -> Result<Option<String>, redis::RedisError> {
        let token = crate::vendor::secure_random::uuid();
        let acquired: Option<String> = redis::cmd("SET")
            .arg(self.lock_key())
            .arg(&token)
            .arg("NX")
            .arg("PX")
            .arg(self.lock_timeout_milliseconds())
            .query_async(redis)
            .await?;
        Ok(acquired.map(|_| token))
    }

    pub async fn release_lock(
        &self,
        redis: &mut redis::aio::ConnectionManager,
        token: &str,
    ) -> Result<(), redis::RedisError> {
        let _: Option<i64> = crate::vendor::redis_script!(RELEASE_LOCK)
            .key(self.lock_key())
            .arg(token)
            .invoke_async(redis)
            .await?;
        Ok(())
    }
}

pub struct MetricsStore<'a> {
    pub field: &'static str,
    pub key_space: &'a KeySpace,
}

impl MetricsStore<'_> {
    pub fn metrics_key(&self) -> String {
        self.key_space.key(&[self.field])
    }

    pub async fn metrics_snapshot(
        &self,
        redis: &mut redis::aio::ConnectionManager,
    ) -> Result<MetricsSnapshot, redis::RedisError> {
        let fields: Vec<Option<String>> = redis::cmd("HMGET")
            .arg(self.metrics_key())
            .arg("last_success_at")
            .arg("last_error_json")
            .arg("consecutive_errors")
            .arg("consecutive_successes")
            .query_async(redis)
            .await?;

        let field = |index: usize| fields.get(index).and_then(|value| value.as_deref());

        Ok(MetricsSnapshot {
            successes: None,
            errors: None,
            consecutive_errors: field(2).map_or(0, crate::vendor::ruby_coerce::to_i),
            consecutive_successes: field(3).map_or(0, crate::vendor::ruby_coerce::to_i),
            last_error: deserialize_failure(field(1)),
            last_success_at: field(0).map(|raw| float_time(crate::vendor::ruby_coerce::to_f(raw))),
        })
    }

    pub async fn record_success(
        &self,
        redis: &mut redis::aio::ConnectionManager,
        now: DateTime<Utc>,
    ) -> Result<(), redis::RedisError> {
        let _: Option<i64> = crate::vendor::redis_script!(RECORD_SUCCESS)
            .key(self.metrics_key())
            .arg(time_float(now))
            .arg(METRICS_TTL_SECONDS)
            .invoke_async(redis)
            .await?;
        Ok(())
    }

    pub async fn record_failure(
        &self,
        redis: &mut redis::aio::ConnectionManager,
        error_class: &str,
        error_message: &str,
        now: DateTime<Utc>,
    ) -> Result<(), redis::RedisError> {
        let timestamp = time_float(now);
        let _: Option<i64> = crate::vendor::redis_script!(RECORD_FAILURE)
            .key(self.metrics_key())
            .arg(timestamp)
            .arg(serialize_exception(error_class, error_message, timestamp))
            .arg(METRICS_TTL_SECONDS)
            .invoke_async(redis)
            .await?;
        Ok(())
    }

    pub async fn clear(
        &self,
        redis: &mut redis::aio::ConnectionManager,
    ) -> Result<(), redis::RedisError> {
        let _: i64 = redis::cmd("HDEL")
            .arg(self.metrics_key())
            .arg("last_success_at")
            .arg("last_error_json")
            .arg("consecutive_errors")
            .arg("consecutive_successes")
            .query_async(redis)
            .await?;
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notification {
    pub name: String,
    pub from_color: Color,
    pub to_color: Color,
    pub error: Option<Failure>,
}

pub struct Light {
    pub name: String,
    pub key_space: KeySpace,
    pub cool_off_time: i64,
    pub threshold: f64,
    pub recovery_threshold: i64,
    pub traffic_control: TrafficControl,
    pub error_tracking_policy: ErrorTrackingPolicy,
}

pub struct Outcome<T> {
    pub value: Result<T, Failure>,
    pub notifications: Vec<Notification>,
}

impl Light {
    pub fn new(name: impl Into<String>, cool_off_time: i64, threshold: f64) -> Self {
        let name = name.into();
        Self {
            key_space: KeySpace::build("default", &name),
            name,
            cool_off_time,
            threshold,
            recovery_threshold: 1,
            traffic_control: TrafficControl::ConsecutiveErrors,
            error_tracking_policy: ErrorTrackingPolicy {
                tracked: vec!["StandardError".to_owned()],
                skipped: Vec::new(),
            },
        }
    }

    pub fn state_store_for_test(&self) -> StateStore<'_> {
        self.state_store()
    }

    pub fn state_store(&self) -> StateStore<'_> {
        StateStore {
            key_space: &self.key_space,
            cool_off_time: self.cool_off_time,
        }
    }

    fn metrics_store(&self) -> MetricsStore<'_> {
        MetricsStore {
            key_space: &self.key_space,
            field: "metrics",
        }
    }

    fn recovery_lock_store(&self) -> RecoveryLockStore<'_> {
        RecoveryLockStore {
            key_space: &self.key_space,
            cool_off_time: self.cool_off_time,
        }
    }

    pub async fn color(
        &self,
        redis: &mut redis::aio::ConnectionManager,
        now: DateTime<Utc>,
    ) -> Result<Color, redis::RedisError> {
        Ok(self.state_store().state_snapshot(redis, now).await?.color())
    }

    pub async fn record_request_failure(
        &self,
        redis: &mut redis::aio::ConnectionManager,
        failure: &Failure,
        now: DateTime<Utc>,
    ) -> Result<Vec<Notification>, redis::RedisError> {
        let metrics = self.metrics_store();
        metrics
            .record_failure(redis, &failure.error_class, &failure.error_message, now)
            .await?;
        let snapshot = metrics.metrics_snapshot(redis).await?;

        if !self.traffic_control.stop_traffic(self.threshold, &snapshot) {
            return Ok(Vec::new());
        }
        if !self
            .state_store()
            .transition_to_color(redis, Color::Red, now)
            .await?
        {
            return Ok(Vec::new());
        }
        Ok(vec![Notification {
            name: self.name.clone(),
            from_color: Color::Green,
            to_color: Color::Red,
            error: Some(failure.clone()),
        }])
    }

    pub async fn record_request_success(
        &self,
        redis: &mut redis::aio::ConnectionManager,
        now: DateTime<Utc>,
    ) -> Result<(), redis::RedisError> {
        self.metrics_store().record_success(redis, now).await
    }

    async fn recover(
        &self,
        redis: &mut redis::aio::ConnectionManager,
        now: DateTime<Utc>,
    ) -> Result<Vec<Notification>, redis::RedisError> {
        let metrics = self.recovery_metrics_store();
        let snapshot = metrics.metrics_snapshot(redis).await?;
        let to_color = TrafficRecovery::determine_color(self.recovery_threshold, &snapshot);

        if to_color == Color::Yellow {
            return Ok(Vec::new());
        }

        self.state_store()
            .transition_to_color(redis, to_color, now)
            .await?;
        metrics.clear(redis).await?;

        Ok(vec![Notification {
            name: self.name.clone(),
            from_color: Color::Yellow,
            to_color,
            error: None,
        }])
    }

    pub async fn enter_recovery(
        &self,
        redis: &mut redis::aio::ConnectionManager,
        snapshot: &StateSnapshot,
        now: DateTime<Utc>,
    ) -> Result<Vec<Notification>, redis::RedisError> {
        if snapshot.is_recovery_started() {
            return Ok(Vec::new());
        }
        self.state_store()
            .transition_to_color(redis, Color::Yellow, now)
            .await?;
        self.metrics_store().clear(redis).await?;
        Ok(vec![Notification {
            name: self.name.clone(),
            from_color: Color::Red,
            to_color: Color::Yellow,
            error: None,
        }])
    }

    pub fn red_light_error(&self, snapshot: &StateSnapshot) -> RedLight {
        RedLight {
            light_name: self.name.clone(),
            cool_off_time: self.cool_off_time,
            retry_after: snapshot.recovery_scheduled_after,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunOutcome<T, E = Failure> {
    Value(T),
    Blocked(RedLight),
    Failed(E),
}

impl Light {
    fn recovery_metrics_store(&self) -> MetricsStore<'_> {
        MetricsStore {
            key_space: &self.key_space,
            field: "recovery_metrics",
        }
    }

    pub async fn run<T, E, F, Fut>(
        &self,
        redis: &mut redis::aio::ConnectionManager,
        now: DateTime<Utc>,
        code: F,
    ) -> Result<(RunOutcome<T, E>, Vec<Notification>), redis::RedisError>
    where
        E: TrackedError,
        F: FnOnce() -> Fut,
        Fut: std::future::Future<Output = Result<T, E>>,
    {
        let snapshot = self.state_store().state_snapshot(redis, now).await?;

        match snapshot.color() {
            Color::Red => Ok((RunOutcome::Blocked(self.red_light_error(&snapshot)), vec![])),
            Color::Green => self.run_green(redis, now, code).await,
            Color::Yellow => {
                let lock = self.recovery_lock_store();
                let Some(token) = lock.acquire_lock(redis).await? else {
                    return Ok((RunOutcome::Blocked(self.red_light_error(&snapshot)), vec![]));
                };
                let outcome = self.run_yellow(redis, now, &snapshot, code).await;
                lock.release_lock(redis, &token).await?;
                outcome
            }
        }
    }

    async fn run_green<T, E, F, Fut>(
        &self,
        redis: &mut redis::aio::ConnectionManager,
        now: DateTime<Utc>,
        code: F,
    ) -> Result<(RunOutcome<T, E>, Vec<Notification>), redis::RedisError>
    where
        E: TrackedError,
        F: FnOnce() -> Fut,
        Fut: std::future::Future<Output = Result<T, E>>,
    {
        match code().await {
            Ok(value) => {
                self.record_request_success(redis, now).await?;
                Ok((RunOutcome::Value(value), vec![]))
            }
            Err(error) => {
                if self.error_tracking_policy.track(error.error_class()) {
                    let failure =
                        Failure::from_error(error.error_class(), &error.error_message(), now);
                    let notifications = self.record_request_failure(redis, &failure, now).await?;
                    Ok((RunOutcome::Failed(error), notifications))
                } else {
                    self.record_request_success(redis, now).await?;
                    Ok((RunOutcome::Failed(error), vec![]))
                }
            }
        }
    }

    async fn run_yellow<T, E, F, Fut>(
        &self,
        redis: &mut redis::aio::ConnectionManager,
        now: DateTime<Utc>,
        snapshot: &StateSnapshot,
        code: F,
    ) -> Result<(RunOutcome<T, E>, Vec<Notification>), redis::RedisError>
    where
        E: TrackedError,
        F: FnOnce() -> Fut,
        Fut: std::future::Future<Output = Result<T, E>>,
    {
        let mut notifications = self.enter_recovery(redis, snapshot, now).await?;
        let probes = self.recovery_metrics_store();

        let outcome = match code().await {
            Ok(value) => {
                probes.record_success(redis, now).await?;
                RunOutcome::Value(value)
            }
            Err(error) => {
                if self.error_tracking_policy.track(error.error_class()) {
                    probes
                        .record_failure(redis, error.error_class(), &error.error_message(), now)
                        .await?;
                } else {
                    probes.record_success(redis, now).await?;
                }
                RunOutcome::Failed(error)
            }
        };

        notifications.extend(self.recover(redis, now).await?);
        Ok((outcome, notifications))
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    fn at(seconds: i64) -> DateTime<Utc> {
        DateTime::from_timestamp(1_700_000_000 + seconds, 0).expect("timestamp")
    }

    fn snapshot() -> StateSnapshot {
        StateSnapshot {
            breached_at: None,
            locked_state: State::Unlocked,
            recovery_scheduled_after: None,
            recovery_started_at: None,
            time: at(100),
        }
    }

    #[test]
    fn the_names_are_the_wire_strings_the_data_store_holds() {
        assert_eq!(Color::Green.name(), "green");
        assert_eq!(Color::Yellow.name(), "yellow");
        assert_eq!(Color::Red.name(), "red");
        assert_eq!(Color::from_name("red"), Some(Color::Red));
        assert_eq!(Color::from_name("blue"), None);

        assert_eq!(State::Unlocked.name(), "unlocked");
        assert_eq!(State::LockedGreen.name(), "locked_green");
        assert_eq!(State::LockedRed.name(), "locked_red");
        assert_eq!(State::from_name("locked_red"), Some(State::LockedRed));
        assert_eq!(State::from_name("nonesuch"), None);
    }

    #[test]
    fn a_locked_state_wins_over_every_other_signal() {
        let locked_green = StateSnapshot {
            locked_state: State::LockedGreen,
            breached_at: Some(at(0)),
            recovery_scheduled_after: Some(at(0)),
            ..snapshot()
        };
        assert_eq!(locked_green.color(), Color::Green);

        let locked_red = StateSnapshot {
            locked_state: State::LockedRed,
            recovery_started_at: Some(at(0)),
            ..snapshot()
        };
        assert_eq!(locked_red.color(), Color::Red);
    }

    #[test]
    fn an_unlocked_light_is_green_until_it_breaches_and_yellow_once_recovery_is_due() {
        assert_eq!(snapshot().color(), Color::Green);

        let breached = StateSnapshot {
            breached_at: Some(at(0)),
            ..snapshot()
        };
        assert_eq!(breached.color(), Color::Red);

        let cooling = StateSnapshot {
            breached_at: Some(at(0)),
            recovery_scheduled_after: Some(at(200)),
            ..snapshot()
        };
        assert_eq!(
            cooling.color(),
            Color::Red,
            "a recovery scheduled in the future keeps the light red"
        );

        let due = StateSnapshot {
            breached_at: Some(at(0)),
            recovery_scheduled_after: Some(at(99)),
            ..snapshot()
        };
        assert_eq!(due.color(), Color::Yellow);

        let exactly_now = StateSnapshot {
            breached_at: Some(at(0)),
            recovery_scheduled_after: Some(at(100)),
            ..snapshot()
        };
        assert_eq!(
            exactly_now.color(),
            Color::Red,
            "the comparison is strict, so the light turns yellow only after the cool-off"
        );

        let started = StateSnapshot {
            breached_at: Some(at(0)),
            recovery_started_at: Some(at(500)),
            ..snapshot()
        };
        assert_eq!(
            started.color(),
            Color::Yellow,
            "an explicitly started recovery is yellow regardless of its time"
        );
    }

    #[test]
    fn recovery_counts_as_started_only_once_its_time_has_come() {
        assert!(!snapshot().is_recovery_started());
        assert!(
            StateSnapshot {
                recovery_started_at: Some(at(100)),
                ..snapshot()
            }
            .is_recovery_started(),
            "the comparison is inclusive here, unlike the colour check"
        );
        assert!(!StateSnapshot {
            recovery_started_at: Some(at(101)),
            ..snapshot()
        }
        .is_recovery_started());
    }

    #[test]
    fn a_failure_remembers_the_class_message_and_time() {
        let failure = Failure::from_error("Errno::ECONNREFUSED", "Connection refused", at(5));
        assert_eq!(failure.error_class, "Errno::ECONNREFUSED");
        assert_eq!(failure.error_message, "Connection refused");
        assert_eq!(failure.occurred_at(), at(5));
        assert_eq!(
            failure,
            Failure::from_error("Errno::ECONNREFUSED", "Connection refused", at(5))
        );
    }

    #[test]
    fn a_red_light_error_reports_its_light_name() {
        let error = RedLight {
            light_name: "https://example.com/inbox".to_owned(),
            cool_off_time: 60,
            retry_after: Some(at(160)),
        };
        assert_eq!(error.to_string(), "https://example.com/inbox");
    }

    fn metrics(consecutive_errors: i64, consecutive_successes: i64) -> MetricsSnapshot {
        MetricsSnapshot {
            successes: None,
            errors: None,
            consecutive_errors,
            consecutive_successes,
            last_error: None,
            last_success_at: None,
        }
    }

    #[test]
    fn windowed_metrics_report_a_rate_and_unwindowed_ones_report_nothing() {
        assert_eq!(metrics(0, 0).requests(), None);
        assert_eq!(metrics(0, 0).error_rate(), None);

        let windowed = MetricsSnapshot {
            successes: Some(3),
            errors: Some(1),
            ..metrics(0, 0)
        };
        assert_eq!(windowed.requests(), Some(4));
        assert_eq!(windowed.error_rate(), Some(0.25));

        let empty = MetricsSnapshot {
            successes: Some(0),
            errors: Some(0),
            ..metrics(0, 0)
        };
        assert_eq!(empty.error_rate(), Some(0.0));
    }

    #[test]
    fn consecutive_errors_stops_traffic_at_the_threshold() {
        let control = TrafficControl::ConsecutiveErrors;
        assert!(!control.stop_traffic(3.0, &metrics(2, 0)));
        assert!(control.stop_traffic(3.0, &metrics(3, 0)));
        assert!(control.stop_traffic(3.0, &metrics(4, 0)));
    }

    #[test]
    fn the_error_rate_needs_both_a_minimum_volume_and_the_rate() {
        let control = TrafficControl::ErrorRate { min_requests: 5 };
        let few = MetricsSnapshot {
            successes: Some(0),
            errors: Some(4),
            ..metrics(0, 0)
        };
        assert!(
            !control.stop_traffic(0.5, &few),
            "under the minimum request count the rate is ignored"
        );

        let enough = MetricsSnapshot {
            successes: Some(2),
            errors: Some(3),
            ..metrics(0, 0)
        };
        assert!(control.stop_traffic(0.5, &enough));
        assert!(!control.stop_traffic(0.7, &enough));
    }

    #[test]
    fn any_failure_during_recovery_returns_the_light_to_red() {
        assert_eq!(
            TrafficRecovery::determine_color(2, &metrics(1, 5)),
            Color::Red,
            "a single error outranks any number of successes"
        );
        assert_eq!(
            TrafficRecovery::determine_color(2, &metrics(0, 2)),
            Color::Green
        );
        assert_eq!(
            TrafficRecovery::determine_color(2, &metrics(0, 1)),
            Color::Yellow
        );
    }

    #[test]
    fn an_error_is_tracked_only_when_listed_and_not_skipped() {
        let policy = ErrorTrackingPolicy {
            tracked: vec!["StandardError".to_owned(), "IOError".to_owned()],
            skipped: vec!["IOError".to_owned()],
        };
        assert!(policy.track("StandardError"));
        assert!(!policy.track("IOError"), "skipped wins over tracked");
        assert!(!policy.track("NoMethodError"));
    }

    #[test]
    fn the_key_space_is_the_hash_slot_tagged_namespace_the_gem_builds() {
        let key_space = KeySpace::build("main", "payments");
        assert_eq!(key_space.system_id.len(), 12);
        assert_eq!(key_space.light_id.len(), 12);
        assert_eq!(
            KeySpace::hash_name("stripe-api"),
            "cfe6861fa39e",
            "the id is the first 12 hex chars of the SHA-256 of the name"
        );
        assert_eq!(
            KeySpace::hash_name("payments"),
            "df384ae97c77",
            "matching the gem's own documented example"
        );

        let documented = KeySpace {
            system_id: KeySpace::hash_name("payments"),
            light_id: KeySpace::hash_name("stripe-api"),
        };
        assert_eq!(
            documented.key(&["locks", "recovery"]),
            "stoplight:v5:df384ae97c77:{cfe6861fa39e}:locks:recovery",
            "the light id is brace-wrapped so a cluster keeps one light on one slot"
        );
        assert_eq!(
            documented.state_key(),
            "stoplight:v5:df384ae97c77:{cfe6861fa39e}:state"
        );
    }

    #[test]
    fn the_transition_scripts_are_the_gems_own_bytes() {
        assert!(TRANSITION_TO_GREEN.contains("HSETNX"));
        assert!(TRANSITION_TO_GREEN.contains("'recovered_at'"));
        assert!(TRANSITION_TO_YELLOW.contains("'recovery_started_at'"));
        assert!(
            TRANSITION_TO_RED.contains("HSET")
                && TRANSITION_TO_RED.contains("recovery_scheduled_after"),
            "red re-arms the cool-off on every call, not only the first"
        );
    }

    #[test]
    fn redis_float_timestamps_round_trip() {
        let stamp = DateTime::from_timestamp(1_700_000_000, 500_000_000).expect("timestamp");
        assert_eq!(time_float(stamp), 1_700_000_000.5);
        assert_eq!(float_time(1_700_000_000.5), stamp);
        assert_eq!(
            float_time(1_700_000_000.0),
            DateTime::from_timestamp(1_700_000_000, 0).expect("timestamp")
        );
    }

    #[test]
    fn a_failure_round_trips_through_the_stored_json() {
        let json =
            serialize_exception("Errno::ECONNREFUSED", "Connection refused", 1_700_000_000.5);
        assert_eq!(
            json,
            r#"{"error":{"class":"Errno::ECONNREFUSED","message":"Connection refused"},"time":1700000000.5}"#
        );
        assert_eq!(
            deserialize_failure(Some(&json)),
            Some(Failure {
                error_class: "Errno::ECONNREFUSED".to_owned(),
                error_message: "Connection refused".to_owned(),
                time: at(0) + chrono::Duration::milliseconds(500),
            })
        );
        assert_eq!(deserialize_failure(None), None);
        assert_eq!(deserialize_failure(Some("not json")), None);
    }

    #[test]
    fn the_store_keys_and_lock_timeout_follow_the_key_space() {
        let key_space = KeySpace::build("main", "payments");
        let metrics = MetricsStore {
            key_space: &key_space,
            field: "metrics",
        };
        let lock = RecoveryLockStore {
            key_space: &key_space,
            cool_off_time: 60,
        };
        assert_eq!(metrics.metrics_key(), key_space.key(&["metrics"]));
        assert_eq!(lock.lock_key(), key_space.key(&["locks", "recovery"]));
        assert_eq!(
            lock.lock_timeout_milliseconds(),
            60_000,
            "the lock TTL is the cool-off expressed in milliseconds"
        );
        assert_eq!(METRICS_TTL_SECONDS, 604_800);
    }

    #[test]
    fn the_metrics_scripts_are_the_gems_own_bytes() {
        assert!(RECORD_SUCCESS.contains("'consecutive_errors', 0"));
        assert!(RECORD_FAILURE.contains("'consecutive_successes', 0"));
        assert!(
            RECORD_FAILURE.contains("not prev_failure_ts or failure_ts > prev_failure_ts"),
            "an out-of-order write still bumps the counters but never rewinds last_error_at"
        );
        assert!(
            RELEASE_LOCK.contains(r#"redis.call("get", lock_key) == token"#),
            "only the token holder may release the lock"
        );
    }
}
