use axum::extract::{ConnectInfo, State};
use axum::http::HeaderMap;
use axum::response::Response;
use axum::routing::get;
use axum::{Extension, Router};

use crate::app::controllers::application_controller::{halt, Guards, Web};
use crate::app::controllers::settings::base_controller::{
    begin_page, finish_error, finish_page, finish_redirect,
};
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::page;
use crate::app::views::settings::statuses_cleanup as show_view;
use crate::app::views::views_i18n::t;
use crate::error::{AppError, AppResult};
use crate::models::account_statuses_cleanup_policy::{
    CleanupPolicy, CleanupPolicyChanges, CleanupPolicyRow,
};
use crate::vendor::action_controller::Parameters;
use crate::AppState;

pub const PATH: &str = "/statuses_cleanup";

pub fn routes() -> Router<AppState> {
    Router::new().route(PATH, get(show).put(update).patch(update))
}

async fn policy(
    state: &AppState,
    account_id: i64,
) -> AppResult<(Option<CleanupPolicyRow>, CleanupPolicy)> {
    let row = CleanupPolicyRow::for_account(state.reading(), account_id)
        .await?
        .into_iter()
        .next();
    Ok((
        row.clone(),
        row.map(|row| row.decision())
            .unwrap_or_else(|| CleanupPolicy {
                account_id,
                enabled: false,
                ..CleanupPolicy::default()
            }),
    ))
}

pub async fn show(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
) -> Response {
    let mut web = crate::or_respond!(begin_page(&state, peer, &headers, Guards::default()).await);
    let rendered = render_show(&state, &mut web, None, None).await;
    finish_page(&mut web, rendered)
}

pub async fn update(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    request: axum::extract::Request,
) -> Response {
    let params = match Parameters::from_request(request).await {
        Ok(params) => params,
        Err(error) => return halt(&state, error, None),
    };
    let mut web = crate::or_respond!(begin_page(&state, peer, &headers, Guards::default()).await);
    let result = async {
        let current = web.current_user()?.clone();
        let (existing, _) = policy(&state, current.user.account_id).await?;
        params.require("account_statuses_cleanup_policy")?;
        let value = |name: &str| params.dig_string(&["account_statuses_cleanup_policy", name]);
        let boolean = |name: &str| {
            value(name).map(|raw| crate::vendor::active_model::truthy(Some(raw.as_str())))
        };
        let integer = |name: &str| {
            value(name).and_then(|raw| {
                (!raw.trim().is_empty()).then(|| crate::vendor::ruby_coerce::to_i(&raw) as i32)
            })
        };
        let changes = CleanupPolicyChanges {
            enabled: boolean("enabled"),
            keep_direct: boolean("keep_direct"),
            keep_media: boolean("keep_media"),
            keep_pinned: boolean("keep_pinned"),
            keep_polls: boolean("keep_polls"),
            keep_self_bookmark: boolean("keep_self_bookmark"),
            keep_self_fav: boolean("keep_self_fav"),
            min_favs: Some(integer("min_favs")),
            min_reblogs: Some(integer("min_reblogs")),
            min_status_age: value("min_status_age")
                .map(|raw| crate::vendor::ruby_coerce::to_i(&raw) as i32),
        };
        let mut submitted = existing
            .as_ref()
            .map(CleanupPolicyRow::decision)
            .unwrap_or_else(|| CleanupPolicy {
                account_id: current.user.account_id,
                enabled: false,
                ..CleanupPolicy::default()
            });
        submitted.apply(&changes);
        let mut redis = state.redis.clone();
        let result = match existing {
            Some(row) => row.update(state.writing(), &mut redis, changes).await,
            None => CleanupPolicyRow::create(state.writing(), &mut redis, submitted.clone()).await,
        };
        Ok(match result {
            Ok(_) => {
                let locale = web.locale();
                web.flash.set(
                    "notice",
                    serde_json::Value::String(t(&locale, "generic.changes_saved_msg").to_owned()),
                );
                finish_redirect(&mut web, PATH)
            }
            Err(AppError::RecordInvalid(errors)) => {
                let rendered = render_show(&state, &mut web, Some(&submitted), Some(&errors)).await;
                finish_page(&mut web, rendered)
            }
            Err(error) => finish_error(&mut web, error),
        })
    }
    .await;
    web.respond(result)
}

async fn render_show(
    state: &AppState,
    web: &mut Web,
    submitted: Option<&CleanupPolicy>,
    errors: Option<&crate::app::lib::validation_error_formatter::ValidationError>,
) -> AppResult<page::Rendered> {
    let current = web.current_user()?.clone();
    let locale = web.locale();
    let policy = match submitted {
        Some(policy) => policy.clone(),
        None => policy(state, current.user.account_id).await?.1,
    };
    let token = web.csrf_token();
    let errors_on = |attribute: &str| {
        errors.map_or_else(Vec::new, |errors| errors.messages_for(attribute, &locale))
    };
    let min_status_age_errors = errors_on("min_status_age");
    let min_favs_errors = errors_on("min_favs");
    let min_reblogs_errors = errors_on("min_reblogs");
    let body = show_view::render(&show_view::Show {
        locale: &locale,
        token: Some(&token),
        policy: &policy,
        min_status_age_errors: &min_status_age_errors,
        min_favs_errors: &min_favs_errors,
        min_reblogs_errors: &min_reblogs_errors,
    });
    let title = format!(
        "{}\n",
        crate::vendor::action_view::escape_once_html(t(&locale, "settings.statuses_cleanup"))
    );
    let actions = format!(
        "<button class=\"button\" form=\"edit_policy\" type=\"submit\">{}</button>\n",
        crate::vendor::action_view::escape_once_html(t(&locale, "generic.save_changes"))
    );
    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: &title,
            heading: None,
            heading_actions: Some(&actions),
            body: &body,
            current_path: PATH.to_owned(),
        },
    )
    .await
}
