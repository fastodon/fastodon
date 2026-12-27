use crate::vendor::ruby_string::is_blank;
use axum::extract::{ConnectInfo, State};
use axum::http::HeaderMap;
use axum::response::Response;
use axum::routing::get;
use axum::{Extension, Router};

use crate::app::controllers::application_controller::{halt, Web};
use crate::app::controllers::settings::base_controller::{
    begin_page, finish_error, finish_page, finish_redirect, require_not_suspended,
};
use crate::app::controllers::settings::migrations_controller::{
    acct_message, challenge_failed, resolve_target, GUARDS, MIGRATION_PATH, NEW_REDIRECT_PATH,
    REDIRECT_PATH,
};
use crate::app::views::admin_page;
use crate::app::views::page;
use crate::app::views::settings::migration::redirects::new::{self as new_view, New};
use crate::app::views::shared::error_messages;
use crate::app::views::views_i18n::{t, t_with};
use crate::error::AppResult;
use crate::models::form::redirect;
use crate::vendor::action_controller::Parameters;
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(NEW_REDIRECT_PATH, get(new))
        .route(REDIRECT_PATH, axum::routing::post(create).delete(destroy))
}

pub async fn new(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
) -> Response {
    let mut web = crate::or_respond!(begin_page(&state, peer, &headers, GUARDS).await);
    let result = async {
        require_not_suspended(&state, &web).await?;
        render_new(&state, &mut web, None, 0, &[], &[]).await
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
    let mut web = crate::or_respond!(begin_page(&state, peer, &headers, GUARDS).await);
    let result = async {
        require_not_suspended(&state, &web).await?;
        params.require("form_redirect")?;
        let field = |name: &str| params.dig_string(&["form_redirect", name]);
        let acct = redirect::normalize_acct(&field("acct").unwrap_or_default());
        let password = field("current_password");
        let username = field("current_username").map(|value| redirect::normalize_acct(&value));
        Ok(
            match save(
                &state,
                &mut web,
                &acct,
                password.as_deref(),
                username.as_deref(),
            )
            .await
            {
                Ok(Ok(target_acct)) => {
                    let locale = web.locale();
                    web.flash.set(
                        "notice",
                        serde_json::Value::String(t_with(
                            &locale,
                            "migrations.redirected_msg",
                            &[("acct", &target_acct)],
                        )),
                    );
                    finish_redirect(&mut web, MIGRATION_PATH)
                }
                Ok(Err((total, acct_errors, challenge_errors))) => {
                    let rendered = render_new(
                        &state,
                        &mut web,
                        Some(&acct),
                        total,
                        &acct_errors,
                        &challenge_errors,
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

pub async fn destroy(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
) -> Response {
    let mut web = crate::or_respond!(begin_page(&state, peer, &headers, GUARDS).await);
    let result = async {
        require_not_suspended(&state, &web).await?;
        let current = web.current_user()?.clone();

        let moved: Option<i64> =
            sqlx::query_scalar("SELECT moved_to_account_id FROM accounts WHERE id = $1")
                .bind(current.user.account_id)
                .fetch_one(state.reading())
                .await?;

        if moved.is_some() {
            sqlx::query(
                "UPDATE accounts SET moved_to_account_id = NULL, \
                 updated_at = (now() AT TIME ZONE 'UTC') WHERE id = $1",
            )
            .bind(current.user.account_id)
            .execute(state.writing())
            .await?;
            let mut redis = state.redis.clone();
            crate::models::account::updated(&mut redis, current.user.account_id, true).await?;
            crate::app::workers::perform_async(
                &mut redis,
                crate::app::workers::activitypub_update_distribution(),
                vec![serde_json::json!(current.user.account_id)],
            )
            .await?;
        }

        let locale = web.locale();
        web.flash.set(
            "notice",
            serde_json::Value::String(t(&locale, "migrations.cancelled_msg").to_owned()),
        );
        Ok(finish_redirect(&mut web, MIGRATION_PATH))
    }
    .await;
    web.respond(result)
}

type SaveErrors = (usize, Vec<String>, Vec<String>);

async fn save(
    state: &AppState,
    web: &mut Web,
    acct: &str,
    password: Option<&str>,
    username: Option<&str>,
) -> AppResult<Result<String, SaveErrors>> {
    let current = web.current_user()?.clone();
    let locale = web.locale();

    if challenge_failed(state, web, password, username).await? {
        let encrypted = &current.user.encrypted_password;
        let error = if is_blank(encrypted) {
            redirect::Error::CurrentUsernameInvalid
        } else {
            redirect::Error::CurrentPasswordInvalid
        };
        return Ok(Err((
            1,
            Vec::new(),
            vec![error.message(&acct_message("blank"), &acct_message("invalid"))],
        )));
    }

    let account = crate::models::account::find(state.reading(), current.user.account_id).await?;
    let target_id = resolve_target(state, acct).await?;

    let errors = redirect::validate(
        acct,
        account.id,
        account.moved_to_account_id,
        target_id,
        &redirect::Messages {
            not_found: t(&locale, "migrations.errors.not_found"),
            already_moved: t(&locale, "migrations.errors.already_moved"),
            move_to_self: t(&locale, "migrations.errors.move_to_self"),
        },
    );

    if !errors.is_empty() {
        let acct_errors = errors
            .iter()
            .filter(|error| error.attribute() == "acct")
            .map(|error| error.message(&acct_message("blank"), &acct_message("invalid")))
            .collect();
        return Ok(Err((errors.len(), acct_errors, Vec::new())));
    }

    let target_id = target_id.expect("validated target");
    sqlx::query(
        "UPDATE accounts SET moved_to_account_id = $2, \
         updated_at = (now() AT TIME ZONE 'UTC') WHERE id = $1",
    )
    .bind(account.id)
    .bind(target_id)
    .execute(state.writing())
    .await?;

    let mut redis = state.redis.clone();
    crate::models::account::updated(&mut redis, account.id, true).await?;
    crate::app::workers::perform_async(
        &mut redis,
        crate::app::workers::activitypub_update_distribution(),
        vec![serde_json::json!(account.id)],
    )
    .await?;

    let target = crate::models::account::find(state.reading(), target_id).await?;
    Ok(Ok(target.pretty_acct()))
}

async fn render_new(
    state: &AppState,
    web: &mut Web,
    acct: Option<&str>,
    error_count: usize,
    acct_errors: &[String],
    challenge_errors: &[String],
) -> AppResult<page::Rendered> {
    let current = web.current_user()?.clone();
    let locale = web.locale();
    let encrypted = &current.user.encrypted_password;

    let token = web.csrf_token();
    let messages = error_messages::render(&locale, error_count, &[]);
    let body = new_view::render(&New {
        locale: &locale,
        url: REDIRECT_PATH,
        authenticity_token: Some(&token),
        error_messages: &messages,
        with_password: !is_blank(encrypted),
        acct,
        acct_errors,
        challenge_errors,
    });
    let title = new_view::page_title(&locale);

    admin_page::render_plain(state, web, &locale, &title, &body, NEW_REDIRECT_PATH).await
}
