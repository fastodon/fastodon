use crate::vendor::ruby_string::is_blank;
use chrono::{DateTime, Utc};
use redis::aio::ConnectionManager;
use sqlx::PgPool;

use crate::app::lib::ostatus::tag_manager::OStatusTagManager;
use crate::app::lib::tag_manager::TagManager;
use crate::config::MastodonConfig;
use crate::vendor::json_ld::context::DocumentLoader;

pub struct Context<'a> {
    pub pool: &'a PgPool,
    pub redis: &'a mut ConnectionManager,
    pub tag_manager: &'a TagManager,
    pub ostatus: &'a OStatusTagManager,
    pub routes: &'a crate::config::Routes,
    pub uris: &'a crate::app::lib::activitypub_tag_manager::Uris,
    pub ap_ctx: &'a crate::app::serializers::ap_serializer::Ctx,
    pub config: &'a MastodonConfig,
    pub environment: &'a crate::app::lib::request::Environment,
    pub loader: &'a dyn DocumentLoader,
    pub s3_permissions: &'a str,
    pub ffprobe_binary: &'a std::path::Path,
    pub binaries: &'a crate::models::media_attachment::Binaries,
    pub date: &'a str,
    pub now: DateTime<Utc>,
}

impl Context<'_> {
    /// The draft-signature signer for an account's requests (the instance actor's when `None`),
    /// from its keypair.
    pub async fn signer_for(
        &self,
        account_id: Option<i64>,
    ) -> crate::error::AppResult<Option<crate::app::lib::request::RequestSigner>> {
        let account = match account_id {
            Some(account_id) => crate::models::account::find(self.pool, account_id).await?,
            None => crate::models::account::representative(self.pool).await?,
        };
        let stored =
            crate::models::keypair::local_signing_key(self.pool, account.id, self.now.naive_utc())
                .await?;
        let environment = crate::config::env::process();
        let encryption = crate::vendor::active_record_encryption::Config::from_env(environment);
        let (private_key, key_id) = match stored {
            Some(keypair) => {
                let private_key = match encryption.as_ref() {
                    Some(encryption) => keypair.private_key(encryption).ok().flatten(),
                    None => keypair.encrypted_private_key.clone(),
                };
                let account_uri = self
                    .uris
                    .uri_for(&crate::app::lib::activitypub_tag_manager::Target::Account(
                        crate::app::lib::inline_renderer::account_ref(&account),
                    ))
                    .unwrap_or_else(|| account.uri.clone());
                (private_key, keypair.full_uri(&account_uri))
            }
            None => (
                account.private_key.clone(),
                crate::models::keypair::account_key_uri(self.uris, &account),
            ),
        };
        let Some(private_key) = private_key.filter(|key| !is_blank(key)) else {
            return Ok(None);
        };
        Ok(
            crate::app::lib::http_signature_draft::HttpSignatureDraft::from_pem(
                private_key.as_bytes(),
                key_id,
            )
            .ok()
            .map(crate::app::lib::http_signature_draft::HttpSignatureDraft::into_request_signer),
        )
    }
}

pub struct Runtime {
    pub renderer: crate::app::lib::inline_renderer::Renderer,
    pub config: MastodonConfig,
    pub environment: crate::app::lib::request::Environment,
    pub context_cache: std::sync::Arc<crate::config::context_cache::RedisContextCache>,
    pub s3_permissions: String,
    pub ffprobe_binary: std::path::PathBuf,
    pub binaries: crate::models::media_attachment::Binaries,
    pub paperclip_client: crate::config::paperclip::Client,
    pub settings: Settings,
    pub authorized_fetch_env: Option<String>,
    pub self_destruct: bool,
}

pub struct Settings {
    pub defaults: crate::vendor::psych::Value,
    pub prefix: String,
}

impl Settings {
    pub fn resolve(env: &crate::config::Env, rails_env: crate::config::RailsEnv) -> Self {
        let defaults = crate::models::setting::defaults_from_env(env, rails_env)
            .unwrap_or(crate::vendor::psych::Value::Null);
        let prefix = crate::models::setting::cache_prefix_by_startup(&defaults);
        Self { defaults, prefix }
    }

    pub async fn read(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
        var: &str,
    ) -> crate::error::AppResult<crate::vendor::psych::Value> {
        crate::models::setting::read(pool, redis, &self.prefix, &self.defaults, var).await
    }

    pub async fn read_string(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
        var: &str,
    ) -> crate::error::AppResult<String> {
        Ok(self
            .read(pool, redis, var)
            .await?
            .as_str()
            .unwrap_or("")
            .to_owned())
    }

    pub async fn read_min_age(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
    ) -> crate::error::AppResult<Option<i64>> {
        Ok(crate::models::setting::min_age(
            &self.read(pool, redis, "min_age").await?,
        ))
    }

    pub async fn read_bool(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
        var: &str,
    ) -> crate::error::AppResult<bool> {
        Ok(self
            .read(pool, redis, var)
            .await?
            .as_bool()
            .unwrap_or(false))
    }
}

impl Runtime {
    /// The actor verifier that the ActivityPub services resolve signed objects with.
    pub fn verifier<'a>(
        &'a self,
        pool: &'a PgPool,
        loader: &'a dyn DocumentLoader,
        now: DateTime<Utc>,
    ) -> crate::app::services::activitypub_process_activity_service::DatabaseActorVerifier<'a> {
        crate::app::services::activitypub_process_activity_service::DatabaseActorVerifier {
            pool,
            uris: &self.renderer.ctx.uris,
            tag_manager: &self.renderer.tag_manager,
            ostatus: &self.renderer.ctx.ostatus,
            loader,
            now,
        }
    }

    pub fn resolve(
        env: &crate::config::Env,
        rails_env: crate::config::RailsEnv,
        environment: crate::app::lib::request::Environment,
    ) -> Self {
        let renderer = crate::app::lib::inline_renderer::Renderer::resolve(env, rails_env);
        let config = MastodonConfig::resolve(env, rails_env);
        let self_destruct = crate::app::helpers::self_destruct_helper::self_destruct(
            config.self_destruct_value.as_deref(),
            &renderer.tag_manager.local_domain,
            crate::config::env::get(env, "SECRET_KEY_BASE").unwrap_or_default(),
        )
        .unwrap_or(false);
        Self {
            renderer,
            config,
            environment,
            context_cache: std::sync::Arc::new(
                crate::config::context_cache::RedisContextCache::from_process(),
            ),
            s3_permissions: crate::config::env::fetch(env, "S3_PERMISSION", "public-read")
                .to_owned(),
            ffprobe_binary: crate::config::ffmpeg::FfmpegConfig::resolve(env)
                .ffprobe_binary
                .into(),
            binaries: crate::models::media_attachment::Binaries::resolve(env),
            paperclip_client: crate::config::paperclip::resolve_client(env),
            settings: Settings::resolve(env, rails_env),
            authorized_fetch_env: crate::config::env::get(env, "AUTHORIZED_FETCH")
                .map(str::to_owned),
            self_destruct,
        }
    }

    /// `AuthorizedFetchHelper#authorized_fetch_mode`.
    pub async fn authorized_fetch(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
    ) -> crate::error::AppResult<crate::app::helpers::authorized_fetch_helper::Mode> {
        let setting = self.settings.read(pool, redis, "authorized_fetch").await?;
        Ok(crate::app::helpers::authorized_fetch_helper::Mode::resolve(
            self.authorized_fetch_env.as_deref(),
            &setting,
        ))
    }

    /// `authorized_fetch_mode?`.
    pub async fn authorized_fetch_mode(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
    ) -> crate::error::AppResult<bool> {
        let mode = self.authorized_fetch(pool, redis).await?;
        Ok(
            crate::app::helpers::authorized_fetch_helper::authorized_fetch_mode(
                mode,
                self.config.limited_federation_mode,
            ),
        )
    }

    /// `actors_require_signature?`.
    pub async fn actors_require_signature(
        &self,
        pool: &PgPool,
        redis: &mut ConnectionManager,
    ) -> crate::error::AppResult<bool> {
        let mode = self.authorized_fetch(pool, redis).await?;
        Ok(
            crate::app::helpers::authorized_fetch_helper::actors_require_signature(
                mode,
                self.config.limited_federation_mode,
            ),
        )
    }

    pub fn storage_backend(
        &self,
    ) -> Result<
        crate::support::paperclip::storage::Backend,
        crate::support::paperclip::storage::Error,
    > {
        crate::support::paperclip::storage::Backend::new(&self.paperclip_client)
    }

    /// The attachment storage over `store`, with this runtime's Paperclip options.
    pub fn storage<'a>(
        &'a self,
        store: &'a crate::support::paperclip::storage::Backend,
    ) -> crate::models::concerns::attachmentable::Storage<'a> {
        crate::models::concerns::attachmentable::Storage {
            options: &self.renderer.paperclip,
            store,
        }
    }

    pub fn loader(&self, date: &str) -> crate::app::helpers::json_ld_helper::RemoteContextLoader {
        crate::app::helpers::json_ld_helper::RemoteContextLoader {
            date: date.to_owned(),
            environment: self.environment.clone(),
            body_limit: crate::app::lib::request::DEFAULT_BODY_LIMIT,
            cache: self.context_cache.clone(),
        }
    }

    pub fn context<'a>(
        &'a self,
        pool: &'a PgPool,
        redis: &'a mut ConnectionManager,
        loader: &'a dyn DocumentLoader,
        date: &'a str,
        now: DateTime<Utc>,
    ) -> Context<'a> {
        Context {
            pool,
            redis,
            tag_manager: &self.renderer.tag_manager,
            ostatus: &self.renderer.ctx.ostatus,
            routes: &self.renderer.ctx.routes,
            uris: &self.renderer.ctx.uris,
            ap_ctx: &self.renderer.ctx,
            config: &self.config,
            environment: &self.environment,
            loader,
            s3_permissions: &self.s3_permissions,
            ffprobe_binary: &self.ffprobe_binary,
            binaries: &self.binaries,
            date,
            now,
        }
    }
}

pub fn http_date(now: DateTime<Utc>) -> String {
    httpdate::fmt_http_date(std::time::SystemTime::from(now))
}

/// A linked-data signature's `created`: `Time.now.utc.iso8601`, as `xsd:dateTime` requires. The
/// HTTP `Date` header's format is not one, and the signer refuses it.
pub fn signature_created(now: DateTime<Utc>) -> String {
    now.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}
