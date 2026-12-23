use crate::vendor::ruby_string::is_blank;
use axum::extract::{ConnectInfo, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};

use crate::app::controllers::application_controller::{halt, Guards, Web};
use crate::app::controllers::settings::base_controller::{
    begin_page, finish_error, finish_page, finish_redirect, require_not_suspended,
};
use crate::app::services::activitypub_context;
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::page;
use crate::app::views::settings::migrations::show::{self as show_view, PastMigration, Show};
use crate::app::views::shared::error_messages;
use crate::app::views::views_i18n::{t, t_with};
use crate::error::{AppError, AppResult};
use crate::models::account_migration::{self, AccountMigration};
use crate::models::concerns::attachmentable::Storage;
use crate::vendor::action_controller::{self, Parameters};
use crate::AppState;

pub const MIGRATION_PATH: &str = "/settings/migration";

pub const REDIRECT_PATH: &str = "/settings/migration/redirect";

pub const NEW_REDIRECT_PATH: &str = "/settings/migration/redirect/new";

pub const ALIASES_PATH: &str = "/settings/aliases";

pub fn acct_message(kind: &str) -> String {
    crate::app::lib::validation_error_formatter::Entry::new("account_migration", "acct", kind)
        .message(&crate::app::lib::validation_error_formatter::current_locale())
}

pub const GUARDS: Guards = Guards {
    check_self_destruct: true,
    require_functional: false,
    update_user_sign_in: true,
    store_referrer: false,
};

pub fn routes() -> Router<AppState> {
    Router::new().route(MIGRATION_PATH, get(show).post(create))
}

pub async fn show(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    axum::extract::RawQuery(raw): axum::extract::RawQuery,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers, GUARDS).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        require_not_suspended(&state, &web).await?;
        let query = Parameters::query_strings(raw.as_deref())?;
        render_show(
            &state,
            &mut web,
            "",
            0,
            &[],
            &[],
            &[],
            query.get("autoplay").map(String::as_str),
        )
        .await
    }
    .await;
    finish_page(&mut web, result)
}

pub async fn create(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    request: axum::extract::Request,
) -> Response {
    let params = match Parameters::from_request(request).await {
        Ok(params) => params,
        Err(error) => return halt(&state, error, None),
    };
    let mut web = match begin_page(&state, peer, &headers, GUARDS).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        require_not_suspended(&state, &web).await?;
        params.require("account_migration")?;
        let field = |name: &str| {
            params
                .dig(&["account_migration", name])
                .and_then(action_controller::to_param_string)
        };
        let acct = account_migration::normalize_acct(&field("acct").unwrap_or_default());
        let current_password = field("current_password");
        let current_username =
            field("current_username").map(|value| account_migration::normalize_acct(&value));
        Ok(
            match save(
                &state,
                &mut web,
                &acct,
                current_password.as_deref(),
                current_username.as_deref(),
            )
            .await
            {
                Ok(Ok(target_acct)) => {
                    let locale = web.locale();
                    web.flash.set(
                        "notice",
                        serde_json::Value::String(t_with(
                            &locale,
                            "migrations.moved_msg",
                            &[("acct", &target_acct)],
                        )),
                    );
                    finish_redirect(&mut web, MIGRATION_PATH)
                }
                Ok(Err((total, base_errors, acct_errors, challenge_errors))) => {
                    let autoplay = params.string("autoplay");
                    let rendered = render_show(
                        &state,
                        &mut web,
                        &acct,
                        total,
                        &base_errors,
                        &acct_errors,
                        &challenge_errors,
                        autoplay.as_deref(),
                    )
                    .await;
                    finish_page(&mut web, rendered)
                }
                Err(error) => finish_error(&mut web, error),
            },
        )
    }
    .await;
    web.respond(result)
}

pub async fn resolve_target(state: &AppState, acct: &str) -> AppResult<Option<i64>> {
    if is_blank(acct) {
        return Ok(None);
    }
    let runtime = state.runtime.clone();
    let now = chrono::Utc::now();
    let date = activitypub_context::http_date(now);
    let loader = runtime.loader(&date);
    let mut redis = state.redis.clone();
    let mut context = runtime.context(state.writing(), &mut redis, &loader, &date, now);
    let store = runtime.storage_backend()?;
    let storage = Storage {
        options: &runtime.renderer.paperclip,
        store: &store,
    };

    let outcome = crate::app::services::resolve_account_service::call(
        &mut context,
        &storage,
        acct,
        &crate::app::services::resolve_account_service::Options {
            skip_cache: true,
            ..Default::default()
        },
    )
    .await?;

    Ok(match outcome {
        Ok(Some(account)) => account.id.into(),
        _ => None,
    })
}

pub async fn challenge_failed(
    state: &AppState,
    web: &Web,
    password: Option<&str>,
    username: Option<&str>,
) -> AppResult<bool> {
    let current = web
        .current
        .as_ref()
        .ok_or_else(|| AppError::Internal("missing user".to_owned()))?;
    let encrypted: String =
        sqlx::query_scalar("SELECT encrypted_password FROM users WHERE id = $1")
            .bind(current.user.id)
            .fetch_one(state.reading())
            .await?;
    if is_blank(&encrypted) {
        let account_username: String =
            sqlx::query_scalar("SELECT username FROM accounts WHERE id = $1")
                .bind(current.user.account_id)
                .fetch_one(state.reading())
                .await?;
        return Ok(Some(account_username.as_str()) != username);
    }
    Ok(
        !crate::vendor::devise::compare_detached(&encrypted, password.unwrap_or_default(), None)
            .await,
    )
}

pub async fn account_uri(state: &AppState, account: &crate::models::account::AccountRow) -> String {
    state
        .runtime
        .renderer
        .ctx
        .uris
        .uri_for(&crate::app::lib::activitypub_tag_manager::Target::Account(
            crate::app::lib::inline_renderer::account_ref(account),
        ))
        .unwrap_or_default()
}

/// The error count, then the base, acct and challenge messages.
type SaveErrors = (usize, Vec<String>, Vec<String>, Vec<String>);

async fn save(
    state: &AppState,
    web: &mut Web,
    acct: &str,
    password: Option<&str>,
    username: Option<&str>,
) -> AppResult<Result<String, SaveErrors>> {
    let current = web
        .current
        .clone()
        .ok_or_else(|| AppError::Internal("missing user".to_owned()))?;
    let locale = web.locale();

    if challenge_failed(state, web, password, username).await? {
        let encrypted: String =
            sqlx::query_scalar("SELECT encrypted_password FROM users WHERE id = $1")
                .bind(current.user.id)
                .fetch_one(state.reading())
                .await?;
        let error = if is_blank(&encrypted) {
            account_migration::Error::CurrentUsernameInvalid
        } else {
            account_migration::Error::CurrentPasswordInvalid
        };
        return Ok(Err((
            1,
            Vec::new(),
            Vec::new(),
            vec![error.message(&acct_message("blank"), &acct_message("invalid"))],
        )));
    }

    let account = crate::models::account::find(state.reading(), current.user.account_id).await?;
    let uri = account_uri(state, &account).await;
    let target_id = resolve_target(state, acct).await?;
    let target = match target_id {
        Some(id) => {
            let target = crate::models::account::find(state.reading(), id).await?;
            Some((id, target.also_known_as.clone().unwrap_or_default()))
        }
        None => None,
    };
    let on_cooldown =
        AccountMigration::within_cooldown(state.reading(), account.id, chrono::Utc::now())
            .await?
            .is_some();

    let target_view = target
        .as_ref()
        .map(|(id, known)| account_migration::Target {
            id: *id,
            also_known_as: known,
        });

    let errors = account_migration::validate(
        acct,
        account.id,
        &uri,
        account.moved_to_account_id,
        target_view.as_ref(),
        on_cooldown,
        &account_migration::Messages {
            not_found: t(&locale, "migrations.errors.not_found"),
            missing_also_known_as: t(&locale, "migrations.errors.missing_also_known_as"),
            already_moved: t(&locale, "migrations.errors.already_moved"),
            move_to_self: t(&locale, "migrations.errors.move_to_self"),
            on_cooldown: t(&locale, "migrations.errors.on_cooldown"),
        },
    );

    if !errors.is_empty() {
        let messages = |attribute| {
            errors
                .iter()
                .filter(|error| error.attribute() == attribute)
                .map(|error| error.message(&acct_message("blank"), &acct_message("invalid")))
                .collect()
        };
        return Ok(Err((
            errors.len(),
            messages("base"),
            messages("acct"),
            Vec::new(),
        )));
    }

    let (target_id, _) = target.expect("validated target");
    let mut redis = state.redis.clone();
    let followers_count: i64 =
        sqlx::query_scalar("SELECT followers_count FROM account_stats WHERE account_id = $1")
            .bind(account.id)
            .fetch_optional(state.reading())
            .await?
            .unwrap_or(0);

    let guard = format!("account_migration:{}", account.id);
    let token = crate::vendor::secure_random::hex(16);
    let migration = crate::models::concerns::lockable::with_redis_lock(
        &mut redis,
        &guard,
        crate::models::concerns::lockable::DEFAULT_AUTORELEASE,
        true,
        token,
        || async {
            AccountMigration::create(
                state.writing(),
                account.id,
                acct,
                target_id,
                followers_count,
            )
            .await
        },
    )
    .await
    .map_err(|error| AppError::Internal(error.to_string()))?
    .ok_or_else(|| AppError::Internal("account migration lock".to_owned()))??;

    crate::app::services::move_service::call(
        state.writing(),
        &mut redis,
        &crate::app::services::move_service::Migration {
            id: migration.id,
            account_id: account.id,
            target_account_id: target_id,
        },
    )
    .await?;

    let target = crate::models::account::find(state.reading(), target_id).await?;
    Ok(Ok(target.pretty_acct()))
}

async fn render_show(
    state: &AppState,
    web: &mut Web,
    acct: &str,
    error_count: usize,
    base_errors: &[String],
    acct_errors: &[String],
    challenge_errors: &[String],
    autoplay_param: Option<&str>,
) -> AppResult<page::Rendered> {
    let current = web
        .current
        .clone()
        .ok_or_else(|| AppError::Internal("missing user".to_owned()))?;
    let locale = web.locale();
    let account = crate::models::account::find(state.reading(), current.user.account_id).await?;

    let moved = match account.moved_to_account_id {
        Some(id) => Some(crate::models::account::find(state.reading(), id).await?),
        None => None,
    };
    let moved_card = match &moved {
        Some(target) => {
            let autoplay = crate::app::helpers::statuses_helper::viewer_autoplay(
                state.reading(),
                Some(current.user.id),
                &locale,
                autoplay_param,
            )
            .await?
            .preferred;
            Some(crate::app::views::account_card::render(state, target.id, false, autoplay).await?)
        }
        None => None,
    };
    let moved_pretty_acct = moved
        .as_ref()
        .map(crate::models::account::AccountRow::pretty_acct)
        .unwrap_or_default();

    let cooldown =
        AccountMigration::within_cooldown(state.reading(), account.id, chrono::Utc::now()).await?;
    let cooldown_days = cooldown
        .as_ref()
        .map(|record| record.remaining_cooldown_days(chrono::Utc::now()));

    let records = AccountMigration::all_for_account(state.reading(), account.id).await?;
    let mut rows = Vec::with_capacity(records.len());
    for record in &records {
        let link = match record.target_account_id {
            Some(id) => {
                let target = crate::models::account::find(state.reading(), id).await?;
                crate::app::helpers::settings_helper::compact_account_link_to(
                    Some(&target),
                    &state.runtime.renderer.paperclip,
                    &state.runtime.renderer.ctx.uris,
                )
            }
            None => None,
        };
        rows.push((record, link));
    }
    let past: Vec<PastMigration<'_>> = rows
        .iter()
        .map(|(record, link)| PastMigration {
            acct: &record.acct,
            followers_count: record.followers_count,
            created_at: record.created_at,
            target_link: link.as_deref(),
        })
        .collect();

    let encrypted: String =
        sqlx::query_scalar("SELECT encrypted_password FROM users WHERE id = $1")
            .bind(current.user.id)
            .fetch_one(state.reading())
            .await?;

    let token = web.csrf_token();
    let messages = error_messages::render(&locale, error_count, base_errors);
    let body = show_view::render(&Show {
        locale: &locale,
        url: MIGRATION_PATH,
        authenticity_token: Some(&token),
        error_messages: &messages,
        moved_card: moved_card.as_deref(),
        moved_pretty_acct: &moved_pretty_acct,
        cancel_path: REDIRECT_PATH,
        new_redirect_path: NEW_REDIRECT_PATH,
        aliases_path: ALIASES_PATH,
        cooldown_days,
        with_password: !is_blank(&encrypted),
        acct,
        acct_errors,
        challenge_errors,
        past: &past,
    });
    let title = show_view::page_title(&locale);

    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: &title,
            heading: None,
            heading_actions: None,
            body: &body,
            current_path: MIGRATION_PATH.to_owned(),
        },
    )
    .await
}
