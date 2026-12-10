use crate::vendor::ruby_string::is_blank;
use axum::extract::{ConnectInfo, Path, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};

use crate::app::controllers::application_controller::Web;
use crate::app::controllers::disputes::base_controller::{begin, finish_html, finish_page};
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::disputes::strikes::card::{self as card_view, Card, Media, StatusEntry};
use crate::app::views::disputes::strikes::index::{self as index_view, Index};
use crate::app::views::disputes::strikes::show::{
    self as show_view, Appeal as AppealView, HeadingActions, Show,
};
use crate::app::views::page;
use crate::error::{AppError, AppResult};
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/disputes/strikes", get(index))
        .route("/disputes/strikes/{id}", get(show))
}

pub async fn index(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
) -> Response {
    let mut web = match begin(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let rendered = render_index(&state, &mut web, DISPUTES_STRIKES_PATH).await;
    finish_page(&mut web, rendered)
}

pub async fn show(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let mut web = match begin(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let id = match id.parse::<i64>() {
        Ok(id) => id,
        Err(_) => return web.halt(AppError::NotFound),
    };
    let rendered = render_show(&state, &mut web, id, None, &[], DISPUTES_STRIKES_PATH).await;
    finish_page(&mut web, rendered)
}

pub async fn admin_index(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
) -> Response {
    let mut web = match begin(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let rendered = render_index(&state, &mut web, "/admin/disputes/strikes").await;
    finish_page(&mut web, rendered)
}

pub async fn admin_show(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let mut web = match begin(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let id = match id.parse::<i64>() {
        Ok(id) => id,
        Err(_) => return web.halt(AppError::NotFound),
    };
    let rendered = render_show(&state, &mut web, id, None, &[], "/admin/disputes/strikes").await;
    finish_page(&mut web, rendered)
}

pub async fn render_show_with_errors(
    state: &AppState,
    web: &mut Web,
    id: i64,
    text: &str,
    errors: &[String],
) -> Response {
    match render_show(state, web, id, Some(text), errors, DISPUTES_STRIKES_PATH).await {
        Ok(rendered) => {
            let mut response = finish_html(web, rendered);
            *response.status_mut() = axum::http::StatusCode::UNPROCESSABLE_ENTITY;
            response
        }
        Err(error) => web.halt(error),
    }
}

async fn render_index(
    state: &AppState,
    web: &mut Web,
    current_path: &str,
) -> AppResult<page::Rendered> {
    let current = web
        .current
        .clone()
        .ok_or_else(|| AppError::Internal("missing user".to_owned()))?;
    let locale = web.locale();
    let hosts = state.hosts();

    let strikes = crate::models::account_warning::AccountWarning::latest(
        state.reading(),
        current.user.account_id,
    )
    .await?;

    let mut warnings = Vec::with_capacity(strikes.len());
    for strike in &strikes {
        warnings.push(
            crate::app::views::account_status::warning_entry(state, web, &locale, strike).await?,
        );
    }

    let body = index_view::render(&Index {
        locale: &locale,
        domain: &hosts.local_domain,
        warnings: &warnings,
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
            current_path: current_path.to_owned(),
        },
    )
    .await
}

pub const DISPUTES_STRIKES_PATH: &str = "/disputes/strikes";

async fn render_show(
    state: &AppState,
    web: &mut Web,
    id: i64,
    submitted_text: Option<&str>,
    appeal_errors: &[String],
    current_path: &str,
) -> AppResult<page::Rendered> {
    let current = web
        .current
        .clone()
        .ok_or_else(|| AppError::Internal("missing user".to_owned()))?;
    let locale = web.locale();
    let hosts = state.hosts();

    let strike = crate::models::account_warning::AccountWarning::find(state.reading(), id)
        .await?
        .ok_or(AppError::NotFound)?;

    let now = chrono::Utc::now().timestamp();
    let record = crate::policies::Record {
        target_account_id: strike.target_account_id,
        appeal_eligible: strike.is_appeal_eligible(now),
        ..crate::policies::Record::default()
    };
    if !crate::policies::account_warning::show(&current.actor(), &record) {
        return Err(AppError::NotPermitted);
    }

    let appeal_id: Option<i64> =
        sqlx::query_scalar("SELECT id FROM appeals WHERE account_warning_id = $1")
            .bind(strike.id)
            .fetch_optional(state.reading())
            .await?;
    let appeal = match appeal_id {
        Some(appeal_id) => crate::models::appeal::Appeal::find(state.reading(), appeal_id).await?,
        None => None,
    };
    let can_appeal = crate::policies::account_warning::appeal(&current.actor(), &record);

    let card = strike_card(state, &locale, &strike, &hosts.local_domain).await?;
    let avatar_url = match &appeal {
        Some(appeal) => crate::models::account::find(state.reading(), appeal.account_id)
            .await?
            .avatar_original_url(&state.runtime.renderer.paperclip),
        None => String::new(),
    };

    let target_username: String = match strike.target_account_id {
        Some(target_id) => {
            sqlx::query_scalar("SELECT username FROM accounts WHERE id = $1")
                .bind(target_id)
                .fetch_one(state.reading())
                .await?
        }
        None => String::new(),
    };
    let target_link = match strike.target_account_id {
        Some(target_id) => account_link(state, &current, target_id).await?,
        None => String::new(),
    };

    let report = match strike.report_id {
        Some(report_id) if crate::policies::report::show(&current.actor()) => {
            Some((report_id, web.routes.admin_report_path(report_id)))
        }
        _ => None,
    };

    // `- if (@appeal.approved? || @appeal.rejected?) && can?(:show, @appeal)`: the approving
    // moderator if approved, else the rejecting one.
    let handler_id = appeal
        .as_ref()
        .filter(|appeal| {
            (appeal.is_approved() || appeal.is_rejected())
                && crate::policies::appeal::show(&current.actor())
        })
        .map(|appeal| {
            if appeal.is_approved() {
                appeal.approved_by_account_id
            } else {
                appeal.rejected_by_account_id
            }
        });
    let handled_by = match handler_id {
        Some(Some(account_id)) => {
            let username: Option<String> =
                sqlx::query_scalar("SELECT username FROM accounts WHERE id = $1")
                    .bind(account_id)
                    .fetch_optional(state.reading())
                    .await?;
            Some((
                username,
                crate::config::Routes::admin_account_path(account_id),
            ))
        }
        // `admin_account_path(nil)` raises: the moderator's account was deleted.
        Some(None) => {
            return Err(AppError::Internal(
                "missing required key :id for admin_account_path".to_owned(),
            ))
        }
        None => None,
    };

    let appeal_author = match &appeal {
        Some(appeal) => Some((
            account_link(state, &current, appeal.account_id).await?,
            crate::models::account::find(state.reading(), appeal.account_id).await?,
            crate::app::lib::text_formatter::simple_format(
                &crate::vendor::action_view::escape_once_html(&appeal.text),
            ),
        )),
        None => None,
    };

    let appeal_view = match (&appeal, &appeal_author) {
        (Some(appeal), Some((account_link, account, formatted))) => AppealView {
            persisted: true,
            rejected: appeal.rejected_at.is_some(),
            handled_by: handled_by
                .as_ref()
                .map(|(username, url)| (username.as_deref(), url.as_str())),
            created_at: appeal.created_at,
            text: &appeal.text,
            formatted_text: formatted,
            account_username: &account.username,
            account_link,
            avatar_url: &avatar_url,
        },
        _ => AppealView {
            persisted: false,
            rejected: false,
            handled_by: None,
            created_at: strike.created_at,
            text: submitted_text.unwrap_or_default(),
            formatted_text: "",
            account_username: "",
            account_link: "",
            avatar_url: "",
        },
    };

    let token = web.csrf_token();
    let view = Show {
        locale: &locale,
        action: strike
            .action()
            .map(crate::models::account_warning::Action::name)
            .unwrap_or_default(),
        overruled: strike.overruled_at.is_some(),
        created_at: strike.created_at,
        card: &card,
        target_username: &target_username,
        target_link: &target_link,
        report: report.as_ref().map(|(id, url)| (*id, url.as_str())),
        appeal: &appeal_view,
        can_appeal,
        appeal_url: &appeal_path(strike.id),
        authenticity_token: Some(&token),
        assets: &state.web.assets,
        appeal_errors,
    };

    // `can?(:approve, @appeal)` and `can?(:reject, @appeal)`: only while it is pending.
    let pending = |appeal: &&crate::models::appeal::Appeal| crate::policies::Record {
        pending: appeal.is_pending(),
        ..crate::policies::Record::default()
    };
    let approve_url = appeal
        .as_ref()
        .filter(|appeal| crate::policies::appeal::approve(&current.actor(), &pending(appeal)))
        .map(|appeal| approve_path(appeal.id));
    let reject_url = appeal
        .as_ref()
        .filter(|appeal| crate::policies::appeal::reject(&current.actor(), &pending(appeal)))
        .map(|appeal| reject_path(appeal.id));
    let actions = HeadingActions {
        approve_url: approve_url.as_deref(),
        reject_url: reject_url.as_deref(),
    };

    let body = show_view::render(&view);
    let title = show_view::page_title(&view);
    let heading = show_view::heading_actions(&view, &actions);

    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: &title,
            heading: None,
            heading_actions: (!heading.is_empty()).then_some(&heading),
            body: &body,
            current_path: format!("{current_path}/{id}"),
        },
    )
    .await
}

pub fn appeal_path(strike_id: i64) -> String {
    format!("/disputes/strikes/{strike_id}/appeal")
}

pub fn approve_path(appeal_id: i64) -> String {
    format!("/admin/disputes/appeals/{appeal_id}/approve")
}

pub fn reject_path(appeal_id: i64) -> String {
    format!("/admin/disputes/appeals/{appeal_id}/reject")
}

async fn account_link(
    state: &AppState,
    current: &crate::app::controllers::application_controller::CurrentUser,
    account_id: i64,
) -> AppResult<String> {
    let account = crate::models::account::find(state.reading(), account_id).await?;
    if crate::policies::account::show(&current.actor()) {
        return Ok(crate::config::Routes::admin_account_path(account_id));
    }
    Ok(state
        .runtime
        .renderer
        .ctx
        .uris
        .url_for(&crate::app::lib::activitypub_tag_manager::Target::Account(
            crate::app::lib::inline_renderer::account_ref(&account),
        ))
        .unwrap_or_default())
}

pub async fn strike_card(
    state: &AppState,
    locale: &str,
    strike: &crate::models::account_warning::AccountWarning,
    domain: &str,
) -> AppResult<String> {
    let renderer = &state.runtime.renderer;
    let mut redis = state.redis.clone();

    let linkified = if is_blank(&strike.text) {
        String::new()
    } else {
        let context = crate::app::lib::formatting_context::PreloadedContext::load(
            state.reading(),
            &renderer.ctx.routes,
            &renderer.tag_manager,
            &strike.text,
        )
        .await?;
        crate::app::helpers::formatting_helper::linkify(
            &strike.text,
            crate::app::lib::text_formatter::Options::default(),
            &context,
        )
        .into_string()
    };

    let (report_category, rules) = match strike.report_id {
        Some(report_id) => {
            let row: Option<(String, Option<Vec<String>>)> =
                sqlx::query_as("SELECT category, rule_ids FROM reports WHERE id = $1")
                    .bind(report_id)
                    .fetch_optional(state.reading())
                    .await?;
            match row {
                Some((category, rule_ids)) if category != "other" => {
                    let ids: Vec<i64> = rule_ids
                        .unwrap_or_default()
                        .iter()
                        .filter_map(|id| id.parse().ok())
                        .collect();
                    let rules: Vec<String> = if ids.is_empty() {
                        Vec::new()
                    } else {
                        sqlx::query_scalar("SELECT text FROM rules WHERE id = ANY($1) ORDER BY id")
                            .bind(&ids)
                            .fetch_all(state.reading())
                            .await?
                    };
                    (Some(category), rules)
                }
                _ => (None, Vec::new()),
            }
        }
        None => (None, Vec::new()),
    };

    let status_ids: Vec<String> = strike.status_ids.clone().unwrap_or_default();
    let mut entries = Vec::with_capacity(status_ids.len());
    for id in &status_ids {
        let numeric: Option<i64> = id.parse().ok();
        let status = match numeric {
            Some(numeric) => {
                crate::models::status::StatusRow::find_by_id(state.reading(), numeric).await?
            }
            None => None,
        };
        match status {
            Some(status) => {
                let preview =
                    crate::app::helpers::admin_helpers::trends::statuses_helper::one_line_preview(
                        state.reading(),
                        &mut redis,
                        renderer,
                        &status,
                        false,
                    )
                    .await?;
                let media: Vec<(String, String)> = sqlx::query_as(
                    "SELECT COALESCE(description, ''), COALESCE(file_file_name, '') \
                     FROM media_attachments WHERE status_id = $1 ORDER BY id",
                )
                .bind(status.id)
                .fetch_all(state.reading())
                .await?;
                let author =
                    crate::models::account::find(state.reading(), status.account_id).await?;
                let url = renderer
                    .ctx
                    .uris
                    .url_for(&crate::app::lib::activitypub_tag_manager::Target::Status(
                        crate::app::lib::inline_renderer::status_ref(&status, &author, None),
                    ))
                    .unwrap_or_default();
                let application = match status.application_id {
                    Some(app_id) => {
                        sqlx::query_scalar("SELECT name FROM oauth_applications WHERE id = $1")
                            .bind(app_id)
                            .fetch_optional(state.reading())
                            .await?
                    }
                    None => None,
                };
                entries.push(RawEntry {
                    id: id.clone(),
                    present: true,
                    preview,
                    media,
                    url,
                    created_at: status.created_at,
                    application,
                });
            }
            None => entries.push(RawEntry {
                id: id.clone(),
                present: false,
                preview: String::new(),
                media: Vec::new(),
                url: String::new(),
                created_at: strike.created_at,
                application: None,
            }),
        }
    }

    let media_views: Vec<Vec<Media<'_>>> = entries
        .iter()
        .map(|entry| {
            entry
                .media
                .iter()
                .map(|(description, file_name)| Media {
                    description,
                    file_name,
                })
                .collect()
        })
        .collect();

    let statuses: Vec<StatusEntry<'_>> = entries
        .iter()
        .zip(media_views.iter())
        .map(|(entry, media)| StatusEntry {
            id: entry.id.clone(),
            present: entry.present,
            preview: &entry.preview,
            media,
            url: &entry.url,
            created_at: entry.created_at,
            application: entry.application.as_deref(),
        })
        .collect();

    Ok(card_view::render(&Card {
        locale,
        domain,
        action: strike
            .action()
            .map(crate::models::account_warning::Action::name)
            .unwrap_or_default(),
        text: &strike.text,
        linkified_text: &linkified,
        report_category: report_category.as_deref(),
        rules: &rules,
        statuses: &statuses,
        assets: &state.web.assets,
    }))
}

struct RawEntry {
    id: String,
    present: bool,
    preview: String,
    media: Vec<(String, String)>,
    url: String,
    created_at: chrono::NaiveDateTime,
    application: Option<String>,
}
