//! `Admin::ServerCheck::Runner` and the runner list (`Admin::ServerCheck::RUNNERS`), with
//! `Admin::ServerCheck::NoopRunner` for a key no runner claims.

use sqlx::PgPool;

use super::result::CheckResult;
use super::{
    database_schema_runner, elastic_search_runner, media_privacy_runner, rules_runner,
    sidekiq_process_runner, software_version_runner,
};
use crate::app::lib::inline_renderer::Renderer;
use crate::app::lib::request::Environment;
use crate::config::chewy::Elasticsearch;
use crate::config::{Env, Hosts, MastodonConfig, RailsEnv, Routes};
use crate::models::concerns::attachmentable::Storage;
use crate::models::media_attachment::Binaries;
use crate::models::user_role::Privilege;
use crate::policies::Actor;
use crate::support::version::GemVersion;

/// What the runners read from the environment.
#[derive(Debug, Clone)]
pub struct Config {
    pub software_update_url: String,
    pub runtime_version: GemVersion,
    pub elasticsearch: Elasticsearch,
    /// `ENV.fetch('ES_PRESET', 'single_node_cluster')`.
    pub es_preset: String,
    pub renderer: Renderer,
    pub routes: Routes,
    pub rails_env: RailsEnv,
    pub request_environment: Environment,
    pub worker_redis: crate::support::redis_configuration::Config,
    /// `Paperclip::Attachment.default_options.dig(:s3_options, :endpoint)`.
    pub s3_endpoint: Option<String>,
}

impl Config {
    pub fn resolve(env: &Env, request_environment: Environment) -> Self {
        let rails_env = RailsEnv::from_env(env);
        let mastodon = MastodonConfig::resolve(env, rails_env);
        let hosts = Hosts::resolve(env, rails_env);
        let renderer = Renderer::resolve(env, rails_env);
        let s3_endpoint = renderer
            .ctx
            .assets
            .use_s3
            .then(|| crate::config::env::get(env, "S3_ENDPOINT").map(str::to_owned))
            .flatten();
        Self {
            software_update_url: mastodon.software_update_url,
            runtime_version: crate::support::version::gem_version_from_env(env),
            elasticsearch: Elasticsearch::resolve(env, rails_env),
            es_preset: crate::config::env::fetch(env, "ES_PRESET", "single_node_cluster")
                .to_owned(),
            renderer,
            routes: Routes::from_hosts(&hosts),
            rails_env,
            request_environment,
            worker_redis: crate::support::redis_configuration::Config::sidekiq_in(
                env,
                rails_env.is_test(),
            ),
            s3_endpoint,
        }
    }
}

/// What a runner needs to run.
pub struct Context<'a> {
    pub pool: &'a PgPool,
    /// The media storage, or why it could not be opened.
    pub storage: Result<Storage<'a>, String>,
    pub binaries: &'a Binaries,
    pub config: &'a Config,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Runner {
    SoftwareVersion,
    MediaPrivacy,
    DatabaseSchema,
    SidekiqProcess,
    Rules,
    ElasticSearch,
    Noop,
}

/// `Admin::ServerCheck::RUNNERS`.
pub const RUNNERS: [Runner; 6] = [
    Runner::SoftwareVersion,
    Runner::MediaPrivacy,
    Runner::DatabaseSchema,
    Runner::SidekiqProcess,
    Runner::Rules,
    Runner::ElasticSearch,
];

impl Runner {
    /// `RUNNERS.find { |r| r.key == key }&.new || NoopRunner.new`.
    pub fn for_key(key: &str) -> Self {
        RUNNERS
            .into_iter()
            .find(|runner| runner.key() == key)
            .unwrap_or(Runner::Noop)
    }

    /// `name.demodulize.underscore.gsub(/_runner$/, '')`.
    pub fn key(self) -> &'static str {
        match self {
            Runner::SoftwareVersion => "software_version",
            Runner::MediaPrivacy => "media_privacy",
            Runner::DatabaseSchema => "database_schema",
            Runner::SidekiqProcess => "sidekiq_process",
            Runner::Rules => "rules",
            Runner::ElasticSearch => "elastic_search",
            Runner::Noop => "noop",
        }
    }

    /// Whether the runner runs in the background (`async?`); the others run on display.
    pub fn is_async(self) -> bool {
        !matches!(self, Runner::SidekiqProcess | Runner::Noop)
    }

    pub fn is_sync(self) -> bool {
        !self.is_async()
    }

    /// `authorized?(user)`.
    pub fn authorized(self, actor: &Actor<'_>) -> bool {
        let can = |privilege| actor.role.has(privilege, actor.everyone_permissions);
        match self {
            Runner::Rules => can(Privilege::ManageRules),
            Runner::Noop => false,
            _ => can(Privilege::ViewDevops),
        }
    }

    /// `run`. An `Err` is an exception, which `Admin::ServerCheck#run` records as an error.
    pub async fn run(self, context: &Context<'_>) -> Result<CheckResult, String> {
        match self {
            Runner::SoftwareVersion => software_version_runner::run(context).await,
            Runner::MediaPrivacy => Ok(media_privacy_runner::run(context).await),
            Runner::DatabaseSchema => database_schema_runner::run(context).await,
            Runner::SidekiqProcess => sidekiq_process_runner::run(context).await,
            Runner::Rules => rules_runner::run(context).await,
            Runner::ElasticSearch => elastic_search_runner::run(context).await,
            Runner::Noop => Ok(CheckResult::pending()),
        }
    }
}
