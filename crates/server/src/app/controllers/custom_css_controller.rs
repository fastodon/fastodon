use crate::vendor::ruby_string::is_blank;
use axum::extract::State;
use axum::http::header::CONTENT_TYPE;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;

use crate::error::AppResult;
use crate::vendor::action_controller;
use crate::AppState;

pub const CONTENT_TYPE_VALUE: &str = "text/css; charset=utf-8";

pub const EXPIRES_IN: i64 = 30 * 24 * 60 * 60;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/custom.css", get(show))
        .route("/css/{id}", get(show))
}

pub fn body(styles: &str) -> String {
    if is_blank(styles) {
        String::new()
    } else {
        format!("{styles}\n\n")
    }
}

async fn show(State(state): State<AppState>) -> AppResult<Response> {
    let mut redis = state.redis.clone();
    let styles = state
        .runtime
        .settings
        .read_string(state.reading(), &mut redis, "custom_css")
        .await?;

    let mut response = ([(CONTENT_TYPE, CONTENT_TYPE_VALUE)], body(&styles)).into_response();
    action_controller::expires_in(&mut response, EXPIRES_IN, true);
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_blank_setting_renders_nothing_at_all() {
        assert_eq!(body(""), "");
        assert_eq!(body("   "), "");
    }

    #[test]
    fn the_styles_keep_the_erb_trailing_blank_line() {
        assert_eq!(body("body { color: red; }"), "body { color: red; }\n\n");
    }
}
