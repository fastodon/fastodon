use crate::config::env::{self, RailsEnv};
use crate::error::AppResult;
use crate::AppState;

pub const CAPTCHA_DIRECTIVES: [&str; 4] = ["connect_src", "frame_src", "script_src", "style_src"];

pub const CAPTCHA_SOURCES: [&str; 2] = ["https://*.hcaptcha.com", "https://hcaptcha.com"];

pub const API_SERVER_URL: &str = "https://hcaptcha.com/1/api.js";

pub const VERIFY_URL: &str = "https://hcaptcha.com/siteverify";

pub const RESPONSE_LIMIT: usize = 32_767;

pub const DEFAULT_TIMEOUT: u64 = 3;

pub const RESPONSE_PARAM: &str = "h-captcha-response";

pub const VERIFICATION_FAILED: &str = "hCaptcha verification failed, please try again.";

pub const UNREACHABLE: &str =
    "Oops, we failed to validate your hCaptcha response. Please try again.";

pub fn secret_key(state: &AppState) -> Option<&str> {
    env::presence(&state.env, "HCAPTCHA_SECRET_KEY")
}

pub fn site_key(state: &AppState) -> Option<&str> {
    env::presence(&state.env, "HCAPTCHA_SITE_KEY")
}

pub fn captcha_available(state: &AppState) -> bool {
    crate::app::helpers::admin_helpers::settings_helper::captcha_available(
        env::get(&state.env, "HCAPTCHA_SECRET_KEY"),
        env::get(&state.env, "HCAPTCHA_SITE_KEY"),
    )
}

pub async fn captcha_enabled(state: &AppState) -> AppResult<bool> {
    if !captcha_available(state) {
        return Ok(false);
    }
    let mut redis = state.redis.clone();
    state
        .runtime
        .settings
        .read_bool(state.reading(), &mut redis, "captcha_enabled")
        .await
}

pub async fn captcha_required(state: &AppState, user_bypass: bool) -> AppResult<bool> {
    Ok(captcha_enabled(state).await? && !user_bypass)
}

pub fn skip_verification(state: &AppState) -> bool {
    matches!(state.rails_env(), RailsEnv::Test)
}

pub fn invalid_response(response: &str) -> bool {
    response.is_empty() || response.len() > RESPONSE_LIMIT
}

pub enum Verification {
    Verified,
    Failed(&'static str),
}

pub async fn verify(state: &AppState, response: &str, remote_ip: &str) -> Verification {
    if skip_verification(state) {
        return Verification::Verified;
    }
    if invalid_response(response) {
        return Verification::Failed(VERIFICATION_FAILED);
    }
    let Some(secret) = secret_key(state) else {
        return Verification::Failed(VERIFICATION_FAILED);
    };

    let query = crate::config::routes::to_query(&[
        ("secret", Some(secret.to_owned())),
        ("response", Some(response.to_owned())),
        ("remoteip", Some(remote_ip.to_owned())),
    ]);
    let url = format!("{VERIFY_URL}?{query}");

    let outcome = tokio::task::spawn_blocking(move || {
        let endpoint = crate::support::paperclip::storage::http::Endpoint::parse(&url)?;
        crate::support::paperclip::storage::http::perform(
            "GET",
            &endpoint,
            &[],
            &[],
            crate::support::paperclip::storage::http::Timeouts {
                open_seconds: DEFAULT_TIMEOUT,
                read_seconds: DEFAULT_TIMEOUT,
            },
        )
    })
    .await;

    let response = match outcome {
        Ok(Ok(response)) => response,
        Ok(Err(_)) | Err(_) => return Verification::Failed(UNREACHABLE),
    };

    let parsed: serde_json::Value = match serde_json::from_slice(&response.body) {
        Ok(parsed) => parsed,
        Err(_) => return Verification::Failed(UNREACHABLE),
    };

    let success = match parsed.get("success") {
        Some(serde_json::Value::Bool(flag)) => *flag,
        Some(serde_json::Value::String(text)) => text == "true",
        _ => false,
    };

    if success {
        Verification::Verified
    } else {
        Verification::Failed(VERIFICATION_FAILED)
    }
}

pub fn render_captcha(site_key: &str) -> String {
    format!(
        "<script src=\"{API_SERVER_URL}\" async defer></script>\
         <div data-theme=\"dark\" data-sitekey=\"{site_key}\" class=\"h-captcha \" ></div>"
    )
}

pub fn extend_policy(policy: &mut crate::config::content_security_policy::Policy) {
    for directive in CAPTCHA_DIRECTIVES {
        let name = directive.replace('_', "-");
        let Some(current) = policy.get(&name) else {
            continue;
        };
        let mut values = current.clone();
        for source in CAPTCHA_SOURCES {
            if !values.iter().any(|value| value == source)
                && !values.iter().any(|value| value == "https:")
            {
                values.push(source.to_owned());
            }
        }
        let borrowed: Vec<&str> = values.iter().map(String::as_str).collect();
        policy.set(&name, &borrowed);
    }
}
