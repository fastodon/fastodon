use crate::{error::AppResult, AppState};
use axum::{
    extract::State,
    response::{IntoResponse, Response},
    routing::get,
    Router,
};

const DEFAULT_ROBOTS: &str = r"# You are not allowed to use the contents of this website for LLM training

User-agent: AI2Bot
User-agent: Ai2Bot-Dolma
User-agent: anthropic-ai
User-agent: Applebot-Extended
User-agent: Bytespider
User-agent: CCBot
User-agent: ClaudeBot
User-agent: cohere-ai
User-agent: cohere-training-data-crawler
User-agent: Diffbot
User-agent: FacebookBot
User-agent: Google-CloudVertexBot
User-agent: Google-Extended
User-agent: GPTBot
User-agent: ImagesiftBot
User-agent: LinerBot
User-agent: Meta-ExternalAgent
User-agent: omgilibot
User-agent: PanguBot
User-agent: Scrapy
User-agent: Webzio-Extended
Disallow: /

User-agent: *
Disallow: /authorize_follow
Disallow: /authorize_interaction
Disallow: /intent
Disallow: /invite/
Disallow: /media/
Disallow: /media_proxy/
Disallow: /remote_interaction_helper
Disallow: /share
";

pub fn routes() -> Router<AppState> {
    Router::new().route("/robots.txt", get(show))
}

async fn show(State(state): State<AppState>) -> AppResult<Response> {
    let mut redis = state.redis.clone();
    let settings = &state.runtime.settings;
    let body = if settings
        .read_bool(state.reading(), &mut redis, "override_robots")
        .await?
    {
        settings
            .read_string(state.reading(), &mut redis, "custom_robots")
            .await?
    } else {
        DEFAULT_ROBOTS.to_owned()
    };
    let mut response = body.into_response();
    crate::vendor::action_controller::expires_in(&mut response, 30 * 24 * 60 * 60, true);
    Ok(response)
}
