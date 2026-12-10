use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use redis::aio::ConnectionManager;
use serde_json::Value;

use crate::app::helpers::json_ld_helper::blank;

use crate::app::controllers::concerns::localized::LocaleRequest;
use crate::app::lib::request::{Environment, PreparedRequest};
use crate::auth::CurrentUser;
use crate::error::{AppError, AppResult};
use crate::vendor::addressable_uri::{CharClass, Uri};
use crate::vendor::ruby_random::Random;
use crate::vendor::stoplight::{Failure, Light, RunOutcome};
use crate::AppState;

pub const STOPLIGHT_COOL_OFF_TIME: i64 = 60;

pub const STOPLIGHT_FAILURE_THRESHOLD: f64 = 10.0;

pub const NAME: &str = "api:donation_campaigns";

pub const EXPIRES_IN_SECONDS: i64 = 3_600;

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/v1/donation_campaigns", get(index))
}

pub const HTTP_ERROR: &str = "HTTP::Error";

pub const JSON_PARSER_ERROR: &str = "JSON::ParserError";

pub const MASTODON_ERROR: &str = "Mastodon::Error";

pub fn stoplight_wrapper() -> Light {
    let mut light = Light::new(NAME, STOPLIGHT_COOL_OFF_TIME, STOPLIGHT_FAILURE_THRESHOLD);
    light.error_tracking_policy.tracked = vec![
        HTTP_ERROR.to_owned(),
        JSON_PARSER_ERROR.to_owned(),
        MASTODON_ERROR.to_owned(),
    ];
    light
}

pub fn seed(account_id: i64) -> u64 {
    Random::new(account_id as u128).rand_below(100)
}

pub fn request_key(seed: u64, locale: &str) -> String {
    format!("donation_campaign_request:{seed}:{locale}")
}

pub fn campaign_key(campaign: &Value) -> String {
    let id = campaign
        .get("id")
        .map(crate::vendor::json_ld::context::json_to_string)
        .unwrap_or_default();
    let locale = campaign
        .get("locale")
        .map(crate::vendor::json_ld::context::json_to_string)
        .unwrap_or_default();
    format!("{id}:{locale}")
}

pub fn campaign_url(api_url: &str, seed: u64, locale: &str, environment: Option<&str>) -> String {
    let mut pairs: Vec<(&str, String)> = Vec::new();
    if let Some(environment) = environment {
        pairs.push(("environment", environment.to_owned()));
    }
    pairs.push(("locale", locale.to_owned()));
    pairs.push(("platform", "web".to_owned()));
    pairs.push(("seed", seed.to_string()));

    let query = pairs
        .iter()
        .map(|(key, value)| format!("{}={}", encode_unreserved(key), encode_unreserved(value)))
        .collect::<Vec<_>>()
        .join("&");

    match Uri::parse_str(api_url) {
        Ok(mut uri) => {
            uri.set_query(Some(&query));
            uri.to_s()
        }
        Err(_) => api_url.to_owned(),
    }
}

fn encode_unreserved(value: &str) -> String {
    String::from_utf8_lossy(&crate::vendor::addressable_uri::encode_component(
        value.as_bytes(),
        CharClass::Unreserved,
        b"",
    ))
    .into_owned()
}

pub async fn index(
    State(state): State<AppState>,
    user: CurrentUser,
    locale_request: LocaleRequest,
) -> AppResult<Response> {
    user.require_user()?;
    let Some(api_url) = state
        .runtime
        .config
        .donation_campaigns
        .api_url
        .as_deref()
        .filter(|url| !crate::vendor::ruby_string::is_blank(url))
    else {
        return Ok(StatusCode::NO_CONTENT.into_response());
    };

    let locale = locale_request.resolve(&state.env, user.locale.as_deref());
    let seed = seed(user.account_id);
    let mut redis = state.redis.clone();

    if let Some(campaign) = from_cache(&mut redis, seed, &locale).await? {
        return Ok(Json(campaign).into_response());
    }

    let Some(campaign) = fetch_campaign(
        &mut redis,
        api_url,
        seed,
        &locale,
        state
            .runtime
            .config
            .donation_campaigns
            .environment
            .as_deref(),
        &state.request,
    )
    .await?
    else {
        return Ok(StatusCode::NO_CONTENT.into_response());
    };

    save_to_cache(&mut redis, seed, &locale, &campaign).await?;

    Ok(Json(campaign).into_response())
}

async fn from_cache(
    redis: &mut ConnectionManager,
    seed: u64,
    locale: &str,
) -> AppResult<Option<Value>> {
    let Some(key) = crate::config::cache::read_raw(redis, &request_key(seed, locale))
        .await?
        .filter(|key| !crate::vendor::ruby_string::is_blank(key))
    else {
        return Ok(None);
    };

    let Some(campaign) = crate::config::cache::read_raw(redis, &format!("donation_campaign:{key}"))
        .await?
        .filter(|campaign| !crate::vendor::ruby_string::is_blank(campaign))
    else {
        return Ok(None);
    };

    Ok(serde_json::from_str::<Value>(&campaign)
        .ok()
        .filter(|campaign| !blank(campaign)))
}

async fn save_to_cache(
    redis: &mut ConnectionManager,
    seed: u64,
    locale: &str,
    campaign: &Value,
) -> AppResult<()> {
    if blank(campaign) {
        return Ok(());
    }

    let key = campaign_key(campaign);
    crate::config::cache::write_raw_with_expiry(
        redis,
        &request_key(seed, locale),
        &key,
        EXPIRES_IN_SECONDS,
    )
    .await?;
    crate::config::cache::write_raw_with_expiry(
        redis,
        &format!("donation_campaign:{key}"),
        &crate::vendor::active_support_json::encode(campaign),
        EXPIRES_IN_SECONDS,
    )
    .await
}

async fn fetch_campaign(
    redis: &mut ConnectionManager,
    api_url: &str,
    seed: u64,
    locale: &str,
    environment: Option<&str>,
    request_environment: &Environment,
) -> AppResult<Option<Value>> {
    let url = campaign_url(api_url, seed, locale, environment);
    let light = stoplight_wrapper();
    let now = chrono::Utc::now();

    let (outcome, _) = light
        .run(redis, now, || {
            let environment = request_environment.clone();
            crate::app::lib::request::detached(move || perform(&url, &environment))
        })
        .await?;

    match outcome {
        RunOutcome::Value(campaign) => Ok(campaign),
        RunOutcome::Blocked(_) => Err(AppError::TemporaryProblem),
        RunOutcome::Failed(failure) => {
            if failure.error_class == HTTP_ERROR || failure.error_class == JSON_PARSER_ERROR {
                Ok(None)
            } else {
                Err(AppError::Internal(failure.error_message))
            }
        }
    }
}

fn perform(url: &str, environment: &Environment) -> Result<Option<Value>, Failure> {
    let now = chrono::Utc::now();
    let date = httpdate::fmt_http_date(std::time::SystemTime::now());

    let request = PreparedRequest::new("get", url, &date, None, environment)
        .map_err(|error| failure(error, now))?;
    let mut response = request.perform(None).map_err(|error| failure(error, now))?;
    if response.code != 200 {
        return Ok(None);
    }

    let body = response
        .body_with_limit(crate::app::lib::request::DEFAULT_BODY_LIMIT)
        .map_err(|error| failure(error, now))?;

    match serde_json::from_slice::<Value>(&body) {
        Ok(campaign) => Ok(Some(campaign)),
        Err(error) => Err(Failure::from_error(
            JSON_PARSER_ERROR,
            &error.to_string(),
            now,
        )),
    }
}

fn failure(error: crate::app::lib::request::Error, now: chrono::DateTime<chrono::Utc>) -> Failure {
    let class = if error.is_http_error() {
        HTTP_ERROR
    } else {
        MASTODON_ERROR
    };
    Failure::from_error(class, &error.message(), now)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_query_is_sorted_and_unreserved_encoded() {
        assert_eq!(
            campaign_url("https://api.example.com/campaigns?x=1", 42, "pt-BR", None),
            "https://api.example.com/campaigns?locale=pt-BR&platform=web&seed=42"
        );
        assert_eq!(
            campaign_url(
                "https://api.example.com/campaigns",
                7,
                "en",
                Some("stag ing")
            ),
            "https://api.example.com/campaigns?environment=stag%20ing&locale=en&platform=web&seed=7"
        );
    }

    #[test]
    fn the_cache_keys_carry_the_seed_locale_and_campaign_identity() {
        assert_eq!(request_key(3, "fr"), "donation_campaign_request:3:fr");
        assert_eq!(campaign_key(&json!({ "id": 12, "locale": "de" })), "12:de");
        assert_eq!(campaign_key(&json!({})), ":");
    }

    #[test]
    fn the_seed_is_the_ruby_random_draw_for_the_account_id() {
        assert_eq!(seed(109_252_123_456_789_012), 26);
        assert_eq!(seed(42), 51);
    }
}
