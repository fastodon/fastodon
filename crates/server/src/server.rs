//! `mastodon server`: web, worker and streaming in one process, or only some of them.
//!
//! Each part keeps its own database pool. The worker runs on its own threads, so a burst of jobs
//! never slows down requests. Streaming answers on the web port when both run. When one part
//! stops, the others stop too, and the process fails if any part failed.

use std::error::Error;

use futures_util::future::LocalBoxFuture;
use futures_util::stream::{FuturesUnordered, StreamExt};
use futures_util::FutureExt;
use tokio::sync::{oneshot, watch};

use crate::config::{self, database::Role, DbConfig, Env, RailsEnv};

#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum Part {
    Web,
    Worker,
    Streaming,
}

/// Runs `parts`, or all of them when it is empty, until a stop signal.
pub fn start(parts: &[Part]) -> Result<(), Box<dyn Error>> {
    let has = |part| parts.is_empty() || parts.contains(&part);
    tokio::runtime::Runtime::new()?.block_on(run(
        has(Part::Web),
        has(Part::Worker),
        has(Part::Streaming),
    ))
}

async fn run(web: bool, worker: bool, streaming: bool) -> Result<(), Box<dyn Error>> {
    let mut env = config::env::process().clone();
    let rails_env = config::env::require_rails_env(&env)?;
    let program = match (web, worker, streaming) {
        (true, false, false) => "web",
        (false, true, false) => "worker",
        (false, false, true) => "streaming",
        _ => "server",
    };
    let _telemetry = config::logging::init(&env, rails_env, program)?;
    if web || worker {
        if let Some(warning) = config::deprecations::validate(&env)? {
            tracing::warn!("{warning}");
        }
        crate::vendor::active_record_encryption::prepare_env(&mut env, rails_env)?;
        config::vapid::prepare_env(&mut env, rails_env)?;
        config::vips::configure()?;
        if config::env::is_true(&env, "SAML_ENABLED") {
            crate::vendor::omniauth::saml_target_params(&env)?;
        }
    }

    // Everything that can fail at boot is opened before any part starts.
    let streaming_env: mastodon_streaming::env::Env = env
        .iter()
        .map(|(key, value)| (key.as_str(), value.as_str()))
        .collect();
    let streaming_state = if streaming {
        let pool = config::database::connect(&streaming_database(&env, rails_env)).await?;
        Some(mastodon_streaming::prepare(&streaming_env, pool).await?)
    } else {
        None
    };
    let web_server = if web {
        Some(crate::prepare_web(env.clone(), rails_env).await?)
    } else {
        None
    };

    let (stop_sender, stop) = watch::channel(false);
    let mut parts: FuturesUnordered<LocalBoxFuture<'_, (Part, Result<(), String>)>> =
        FuturesUnordered::new();

    match (web_server, streaming_state) {
        (Some(web_server), streaming_state) => {
            let mounted = streaming_state.map(mastodon_streaming::app::api_router);
            parts.push(
                crate::serve_web(web_server, mounted, stopped(stop.clone()))
                    .map(|result| (Part::Web, result.map_err(|error| error.to_string())))
                    .boxed_local(),
            );
        }
        (None, Some(state)) => {
            parts.push(
                mastodon_streaming::serve(&streaming_env, state, stopped(stop.clone()))
                    .map(|result| (Part::Streaming, result.map_err(|error| error.to_string())))
                    .boxed_local(),
            );
        }
        (None, None) => {}
    }
    if worker {
        let done = spawn_worker(env, stop.clone())?;
        parts.push(
            async move {
                let result = done
                    .await
                    .unwrap_or_else(|_| Err("the worker thread stopped".to_owned()));
                (Part::Worker, result)
            }
            .boxed_local(),
        );
    }

    let signal = async {
        if web {
            crate::web_shutdown_signal().await;
        } else {
            crate::shutdown_signal().await;
        }
    };
    let mut signal = std::pin::pin!(signal);
    let mut first_error = None;
    loop {
        tokio::select! {
            () = &mut signal, if !*stop_sender.borrow() => {
                stop_sender.send_replace(true);
            }
            next = parts.next() => {
                let Some((part, result)) = next else { break };
                if let Err(error) = result {
                    tracing::error!(?part, %error, "stopped with an error");
                    first_error.get_or_insert(error);
                }
                stop_sender.send_replace(true);
            }
        }
    }
    match first_error {
        Some(error) => Err(error.into()),
        None => Ok(()),
    }
}

/// The worker, on a runtime of its own. Its result arrives when it has stopped.
fn spawn_worker(
    env: Env,
    stop: watch::Receiver<bool>,
) -> std::io::Result<oneshot::Receiver<Result<(), String>>> {
    let (done, result) = oneshot::channel();
    std::thread::Builder::new()
        .name("mastodon-worker".to_owned())
        .spawn(move || {
            let outcome = tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .thread_name("mastodon-worker")
                .build()
                .map_err(|error| error.to_string())
                .and_then(|runtime| {
                    runtime
                        .block_on(crate::app::workers::native_worker::run(&env, stopped(stop)))
                        .map_err(|error| error.to_string())
                });
            let _ = done.send(outcome);
        })?;
    Ok(result)
}

async fn stopped(mut stop: watch::Receiver<bool>) {
    let _ = stop.wait_for(|stop| *stop).await;
}

/// Streaming's pool: the primary database, with `DB_POOL` connections or Mastodon streaming's 10.
fn streaming_database(env: &Env, rails_env: RailsEnv) -> DbConfig {
    let mut database = DbConfig::resolve(env, rails_env, Role::Primary, false);
    // Not the web pool's size, which is per web process.
    database.pool = match config::env::get(env, "DB_POOL") {
        Some(value) if !value.is_empty() => {
            crate::vendor::ruby_coerce::to_i(value).clamp(0, i64::from(u32::MAX)) as u32
        }
        _ => mastodon_streaming::database::DEFAULT_POOL,
    };
    database
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(pairs: &[(&str, &str)]) -> Env {
        pairs
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect()
    }

    #[test]
    fn streaming_pool_is_db_pool_or_ten() {
        let production = RailsEnv::Production;
        assert_eq!(streaming_database(&env(&[]), production).pool, 10);
        assert_eq!(
            streaming_database(&env(&[("DB_POOL", "")]), production).pool,
            10
        );
        assert_eq!(
            streaming_database(&env(&[("MAX_THREADS", "3")]), production).pool,
            10
        );
        assert_eq!(
            streaming_database(&env(&[("DB_POOL", "25")]), production).pool,
            25
        );
    }

    #[tokio::test]
    async fn stopped_waits_for_the_stop() {
        let (sender, stop) = watch::channel(false);
        let mut waiting = std::pin::pin!(stopped(stop));
        assert!(futures_util::poll!(&mut waiting).is_pending());
        sender.send_replace(true);
        waiting.await;
    }
}
