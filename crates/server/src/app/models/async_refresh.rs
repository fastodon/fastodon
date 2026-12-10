use crate::vendor::ruby_string::is_blank;
use redis::aio::ConnectionManager;
use redis::AsyncCommands;

use crate::error::AppResult;
use crate::vendor::message_verifier::{self, MessageVerifier};
use crate::vendor::ruby_json::Node;

pub const NEW_REFRESH_EXPIRATION_SECONDS: i64 = 24 * 60 * 60;
pub const FINISHED_REFRESH_EXPIRATION_SECONDS: i64 = 60 * 60;
pub const VERIFIER_NAME: &str = "async_refreshes";
pub const RUNNING: &str = "running";
pub const FINISHED: &str = "finished";

pub fn verifier(secret_key_base: &str) -> MessageVerifier {
    MessageVerifier::for_rails(secret_key_base, VERIFIER_NAME)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AsyncRefresh {
    redis_key: String,
    status: Option<String>,
    result_count: Option<i64>,
}

impl AsyncRefresh {
    pub async fn new(redis: &mut ConnectionManager, redis_key: &str) -> AppResult<Self> {
        let mut refresh = Self {
            redis_key: redis_key.to_owned(),
            status: None,
            result_count: None,
        };
        refresh.fetch_data_from_redis(redis).await?;
        Ok(refresh)
    }

    pub async fn find(
        redis: &mut ConnectionManager,
        verifier: &MessageVerifier,
        id: &str,
    ) -> AppResult<Option<Self>> {
        let redis_key = match verifier.verify(id) {
            Ok(Node::Str(key)) => key,
            Ok(_) => return Ok(None),
            Err(message_verifier::Error::InvalidSignature) => return Ok(None),
            Err(error) => {
                return Err(crate::error::AppError::Internal(error.to_string()));
            }
        };

        if !Self::exists(redis, &redis_key).await? {
            return Ok(None);
        }
        Self::new(redis, &redis_key).await.map(Some)
    }

    pub async fn create(
        redis: &mut ConnectionManager,
        redis_key: &str,
        count_results: bool,
    ) -> AppResult<Self> {
        let mut fields: Vec<(&str, String)> = vec![(STATUS_FIELD, RUNNING.to_owned())];
        if count_results {
            fields.push((RESULT_COUNT_FIELD, "0".to_owned()));
        }
        let _: () = redis.hset_multiple(redis_key, &fields).await?;
        let _: () = redis
            .expire(redis_key, NEW_REFRESH_EXPIRATION_SECONDS)
            .await?;
        Self::new(redis, redis_key).await
    }

    pub async fn exists(redis: &mut ConnectionManager, redis_key: &str) -> AppResult<bool> {
        Ok(redis.exists(redis_key).await?)
    }

    pub fn redis_key(&self) -> &str {
        &self.redis_key
    }

    pub fn id(&self, verifier: &MessageVerifier) -> String {
        verifier.generate_string(&self.redis_key)
    }

    pub fn status(&self) -> Option<&str> {
        self.status.as_deref()
    }

    pub fn result_count(&self) -> Option<i64> {
        self.result_count
    }

    pub fn is_running(&self) -> bool {
        self.status.as_deref() == Some(RUNNING)
    }

    pub fn is_finished(&self) -> bool {
        self.status.as_deref() == Some(FINISHED)
    }

    pub async fn finish(&mut self, redis: &mut ConnectionManager) -> AppResult<()> {
        let _: () = redis.hset(&self.redis_key, STATUS_FIELD, FINISHED).await?;
        let _: () = redis
            .expire(&self.redis_key, FINISHED_REFRESH_EXPIRATION_SECONDS)
            .await?;
        self.status = Some(FINISHED.to_owned());
        Ok(())
    }

    pub async fn increment_result_count(
        &mut self,
        redis: &mut ConnectionManager,
        by: i64,
    ) -> AppResult<()> {
        let _: i64 = redis.hincr(&self.redis_key, RESULT_COUNT_FIELD, by).await?;
        self.fetch_data_from_redis(redis).await
    }

    pub async fn reload(&mut self, redis: &mut ConnectionManager) -> AppResult<()> {
        self.fetch_data_from_redis(redis).await
    }

    pub fn to_json(&self, verifier: &MessageVerifier) -> String {
        let payload = Node::Object(vec![(
            "async_refresh".to_owned(),
            Node::Object(vec![
                ("id".to_owned(), Node::Str(self.id(verifier))),
                (
                    "status".to_owned(),
                    match &self.status {
                        Some(status) => Node::Str(status.clone()),
                        None => Node::Null,
                    },
                ),
                (
                    "result_count".to_owned(),
                    match self.result_count {
                        Some(count) => Node::Int(count.to_string()),
                        None => Node::Null,
                    },
                ),
            ]),
        )]);
        crate::vendor::active_support_json::encode_node(&payload)
            .expect("the payload is always generatable")
    }

    async fn fetch_data_from_redis(&mut self, redis: &mut ConnectionManager) -> AppResult<()> {
        let (status, result_count): (Option<String>, Option<String>) = redis::pipe()
            .hget(&self.redis_key, STATUS_FIELD)
            .hget(&self.redis_key, RESULT_COUNT_FIELD)
            .query_async(redis)
            .await?;

        self.status = status;
        self.result_count = result_count
            .filter(|value| !is_blank(value))
            .map(|value| crate::vendor::ruby_coerce::to_i(&value));
        Ok(())
    }
}

const STATUS_FIELD: &str = "status";
const RESULT_COUNT_FIELD: &str = "result_count";

#[cfg(test)]
mod tests {
    use super::*;

    fn refresh(status: Option<&str>, result_count: Option<i64>) -> AsyncRefresh {
        AsyncRefresh {
            redis_key: "wrapstodon:1:2025".to_owned(),
            status: status.map(str::to_owned),
            result_count,
        }
    }

    #[test]
    fn the_status_predicates_are_exact_string_matches() {
        assert!(refresh(Some("running"), None).is_running());
        assert!(!refresh(Some("running"), None).is_finished());
        assert!(refresh(Some("finished"), None).is_finished());
        assert!(!refresh(Some("finished"), None).is_running());
        assert!(!refresh(None, None).is_running());
        assert!(!refresh(None, None).is_finished());
        assert!(!refresh(Some("Running"), None).is_running());
    }

    #[test]
    fn the_json_body_carries_nulls_for_a_missing_status_and_count() {
        let verifier = verifier(&"0123456789abcdef".repeat(8));
        let json = refresh(None, None).to_json(&verifier);
        assert!(json.contains("\"status\":null"), "{json}");
        assert!(json.contains("\"result_count\":null"), "{json}");

        let counted = refresh(Some("running"), Some(0)).to_json(&verifier);
        assert!(counted.contains("\"status\":\"running\""), "{counted}");
        assert!(counted.contains("\"result_count\":0"), "{counted}");
    }

    #[test]
    fn the_id_is_the_signed_redis_key_and_round_trips() {
        let verifier = verifier(&"0123456789abcdef".repeat(8));
        let subject = refresh(Some("running"), None);
        let id = subject.id(&verifier);
        assert_eq!(
            verifier.verify(&id),
            Ok(Node::Str("wrapstodon:1:2025".to_owned()))
        );
    }
}
