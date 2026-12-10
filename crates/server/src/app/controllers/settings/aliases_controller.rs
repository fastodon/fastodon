use crate::vendor::ruby_string::is_blank;
use axum::extract::{ConnectInfo, Path, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};

use crate::app::controllers::application_controller::{halt, Guards, Web};
use crate::app::controllers::settings::base_controller::{
    begin_page, finish_error, finish_page, finish_redirect, require_not_suspended,
};
use crate::app::services::activitypub_context;
use crate::app::services::resolve_account_service;
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::page;
use crate::app::views::settings::aliases::index::{self as index_view, Entry, Index};
use crate::app::views::shared::error_messages;
use crate::app::views::views_i18n::t;
use crate::error::{AppError, AppResult};
use crate::models::account_alias::{self, AccountAlias};
use crate::models::concerns::attachmentable::Storage;
use crate::vendor::action_controller::{self, Parameters};
use crate::AppState;

pub const ALIASES_PATH: &str = "/settings/aliases";

pub fn acct_message(kind: &str) -> String {
    crate::app::lib::validation_error_formatter::Entry::new("account_alias", "acct", kind)
        .message(&crate::app::lib::validation_error_formatter::current_locale())
}

pub fn alias_path(id: i64) -> String {
    format!("/settings/aliases/{id}")
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(ALIASES_PATH, get(index).post(create))
        .route("/settings/aliases/{id}", axum::routing::delete(destroy))
}

const GUARDS: Guards = Guards {
    check_self_destruct: true,
    require_functional: false,
    update_user_sign_in: true,
    store_referrer: false,
};

pub async fn index(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers, GUARDS).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        require_not_suspended(&state, &web).await?;
        render_index(&state, &mut web, "", 0, &[]).await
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
        params.require("account_alias")?;
        let acct = account_alias::normalize_acct(
            &params
                .dig(&["account_alias", "acct"])
                .and_then(action_controller::to_param_string)
                .unwrap_or_default(),
        );
        Ok(match save(&state, &mut web, &acct).await {
            Ok(Ok(())) => {
                let locale = web.locale();
                web.flash.set(
                    "notice",
                    serde_json::Value::String(t(&locale, "aliases.created_msg").to_owned()),
                );
                finish_redirect(&mut web, ALIASES_PATH)
            }
            Ok(Err((total, errors))) => {
                let rendered = render_index(&state, &mut web, &acct, total, &errors).await;
                finish_page(&mut web, rendered)
            }
            Err(error) => finish_error(&mut web, error),
        })
    }
    .await;
    web.respond(result)
}

pub async fn destroy(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers, GUARDS).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let id = id.parse::<i64>().map_err(|_| AppError::NotFound)?;
        let Some(current) = web.current.clone() else {
            return Err(AppError::Internal("missing user".to_owned()));
        };
        let record =
            AccountAlias::find_for_account(state.reading(), current.user.account_id, id).await?;
        record.destroy(state.writing()).await?;
        let locale = web.locale();
        web.flash.set(
            "notice",
            serde_json::Value::String(t(&locale, "aliases.deleted_msg").to_owned()),
        );
        Ok(finish_redirect(&mut web, ALIASES_PATH))
    }
    .await;
    web.respond(result)
}

async fn resolved_uri(state: &AppState, acct: &str) -> AppResult<String> {
    if is_blank(acct) {
        return Ok(String::new());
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

    let outcome = resolve_account_service::call(
        &mut context,
        &storage,
        acct,
        &resolve_account_service::Options::default(),
    )
    .await?;

    let account = match outcome {
        Ok(Some(account)) => account,
        _ => return Ok(String::new()),
    };
    Ok(runtime
        .renderer
        .ctx
        .uris
        .uri_for(&crate::app::lib::activitypub_tag_manager::Target::Account(
            crate::app::lib::inline_renderer::account_ref(&account),
        ))
        .unwrap_or_default())
}

async fn save(
    state: &AppState,
    web: &mut Web,
    acct: &str,
) -> AppResult<Result<(), (usize, Vec<String>)>> {
    let current = web
        .current
        .clone()
        .ok_or_else(|| AppError::Internal("missing user".to_owned()))?;
    let locale = web.locale();

    let uri = resolved_uri(state, acct).await?;
    let own = crate::models::account::find(state.reading(), current.user.account_id).await?;
    let own_uri = state
        .runtime
        .renderer
        .ctx
        .uris
        .uri_for(&crate::app::lib::activitypub_tag_manager::Target::Account(
            crate::app::lib::inline_renderer::account_ref(&own),
        ))
        .unwrap_or_default();
    let taken = AccountAlias::uri_taken(state.reading(), current.user.account_id, &uri).await?;

    let errors = account_alias::validate(
        acct,
        &uri,
        &own_uri,
        taken && !uri.is_empty(),
        t(&locale, "migrations.errors.not_found"),
        t(&locale, "migrations.errors.move_to_self"),
    );
    if !errors.is_empty() {
        let acct_errors = errors
            .iter()
            .filter(|error| error.attribute() == "acct")
            .map(|error| {
                error.message(
                    &acct_message("blank"),
                    &acct_message("invalid"),
                    &acct_message("taken"),
                )
            })
            .collect();
        return Ok(Err((errors.len(), acct_errors)));
    }

    AccountAlias::create(state.writing(), current.user.account_id, acct, &uri).await?;
    let mut redis = state.redis.clone();
    crate::app::workers::perform_async(
        &mut redis,
        crate::app::workers::activitypub_update_distribution(),
        vec![serde_json::json!(current.user.account_id)],
    )
    .await?;
    Ok(Ok(()))
}

async fn render_index(
    state: &AppState,
    web: &mut Web,
    acct: &str,
    error_count: usize,
    acct_errors: &[String],
) -> AppResult<page::Rendered> {
    let current = web
        .current
        .clone()
        .ok_or_else(|| AppError::Internal("missing user".to_owned()))?;
    let locale = web.locale();

    let records = AccountAlias::all_for_account(state.reading(), current.user.account_id).await?;
    let rows: Vec<(String, String)> = records
        .iter()
        .map(|record| {
            (
                record.pretty_acct(),
                crate::app::helpers::admin_helpers::filter_helper::table_link_to(
                    &state.web.assets,
                    "delete",
                    t(&locale, "aliases.remove"),
                    &alias_path(record.id),
                    &[("method", "delete")],
                ),
            )
        })
        .collect();
    let entries: Vec<Entry<'_>> = rows
        .iter()
        .map(|(pretty_acct, delete_link)| Entry {
            pretty_acct,
            delete_link,
        })
        .collect();

    let token = web.csrf_token();
    let messages = error_messages::render(&locale, error_count, &[]);
    let body = index_view::render(&Index {
        locale: &locale,
        url: ALIASES_PATH,
        authenticity_token: Some(&token),
        error_messages: &messages,
        acct,
        acct_errors,
        entries: &entries,
    });
    let title = index_view::page_title(&locale);

    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: &title,
            heading: None,
            heading_actions: None,
            body: &body,
            current_path: ALIASES_PATH.to_owned(),
        },
    )
    .await
}
