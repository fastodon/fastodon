use axum::extract::{ConnectInfo, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};

use crate::app::controllers::application_controller::{Guards, Web};
use crate::app::controllers::settings::base_controller::{
    begin_page, finish_error, finish_page, finish_redirect,
};
use crate::app::presenters::export_summary::ExportSummary;
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::page;
use crate::app::views::settings::exports::show::{self as show_view, BackupEntry, Row, Show};
use crate::app::views::views_i18n::t;
use crate::error::{AppError, AppResult};
use crate::models::backup::Backup;
use crate::AppState;

pub const EXPORT_PATH: &str = "/settings/export";

const GUARDS: Guards = Guards {
    check_self_destruct: false,
    require_functional: false,
    update_user_sign_in: true,
    store_referrer: false,
};

pub fn routes() -> Router<AppState> {
    Router::new().route(EXPORT_PATH, get(show).post(create))
}

fn human_size(value: i64, locale: &str) -> String {
    crate::vendor::number_helper::number_to_human_size_for_locale(value, locale)
        .unwrap_or_else(|| value.to_string())
}

pub async fn show(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers, GUARDS).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let rendered = render_show(&state, &mut web).await;
    finish_page(&mut web, rendered)
}

pub async fn create(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers, GUARDS).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let Some(current) = web.current.clone() else {
        return finish_error(&mut web, AppError::Internal("missing user".to_owned()));
    };

    let mut redis = state.redis.clone();
    let guard = format!("backup:{}", current.user.id);
    let token = crate::vendor::secure_random::hex(16);
    let outcome = crate::models::concerns::lockable::with_redis_lock(
        &mut redis,
        &guard,
        crate::models::concerns::lockable::DEFAULT_AUTORELEASE,
        true,
        token,
        || async {
            if !can_create(&state, current.user.id).await? {
                return Err(AppError::NotPermitted);
            }
            Backup::create(state.writing(), current.user.id).await
        },
    )
    .await;

    let backup = match outcome {
        Ok(Some(Ok(backup))) => backup,
        Ok(Some(Err(error))) => return finish_error(&mut web, error),
        Ok(None) => return finish_error(&mut web, AppError::Internal("backup lock".to_owned())),
        Err(error) => return finish_error(&mut web, AppError::Internal(error.to_string())),
    };

    if let Err(error) = crate::app::workers::perform_async(
        &mut redis,
        crate::app::workers::backup(),
        vec![serde_json::json!(backup.id)],
    )
    .await
    {
        return finish_error(&mut web, error.into());
    }

    finish_redirect(&mut web, EXPORT_PATH)
}

async fn can_create(state: &AppState, user_id: i64) -> AppResult<bool> {
    let cutoff = chrono::Utc::now() - chrono::Duration::days(crate::policies::backup::MIN_AGE_DAYS);
    let recent: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM backups WHERE user_id = $1 AND created_at >= $2)",
    )
    .bind(user_id)
    .bind(cutoff.naive_utc())
    .fetch_one(state.reading())
    .await?;
    Ok(crate::policies::backup::create(true, recent))
}

async fn render_show(state: &AppState, web: &mut Web) -> AppResult<page::Rendered> {
    let current = web
        .current
        .clone()
        .ok_or_else(|| AppError::Internal("missing user".to_owned()))?;
    let locale = web.locale();

    let summary = ExportSummary::load(state.reading(), current.user.account_id).await?;
    let csv = t(&locale, "exports.csv");
    let json = t(&locale, "exports.json");

    let link = |label: &str, path: &str| {
        crate::app::helpers::admin_helpers::filter_helper::table_link_to(
            &state.web.assets,
            "download",
            label,
            path,
            &[],
        )
    };

    let links = [
        link(csv, "/settings/exports/follows.csv"),
        link(csv, "/settings/exports/lists.csv"),
        link(csv, "/settings/exports/mutes.csv"),
        link(csv, "/settings/exports/blocks.csv"),
        link(csv, "/settings/exports/domain_blocks.csv"),
        link(csv, "/settings/exports/bookmarks.csv"),
        link(json, "/settings/exports/custom_filters.json"),
    ];

    let storage = human_size(summary.total_storage(), &locale);
    let rows = vec![
        Row {
            label_key: "exports.storage",
            value: storage,
            link: "",
        },
        Row {
            label_key: "accounts.posts_tab_heading",
            value: show_view::delimited(summary.total_statuses(), &locale),
            link: "",
        },
        Row {
            label_key: "admin.accounts.follows",
            value: show_view::delimited(summary.total_follows(), &locale),
            link: &links[0],
        },
        Row {
            label_key: "exports.lists",
            value: show_view::delimited(summary.total_lists(), &locale),
            link: &links[1],
        },
        Row {
            label_key: "admin.accounts.followers",
            value: show_view::delimited(summary.total_followers(), &locale),
            link: "",
        },
        Row {
            label_key: "exports.mutes",
            value: show_view::delimited(summary.total_mutes(), &locale),
            link: &links[2],
        },
        Row {
            label_key: "exports.blocks",
            value: show_view::delimited(summary.total_blocks(), &locale),
            link: &links[3],
        },
        Row {
            label_key: "exports.domain_blocks",
            value: show_view::delimited(summary.total_domain_blocks(), &locale),
            link: &links[4],
        },
        Row {
            label_key: "exports.bookmarks",
            value: show_view::delimited(summary.total_bookmarks(), &locale),
            link: &links[5],
        },
        Row {
            label_key: "exports.custom_filters",
            value: show_view::delimited(summary.total_custom_filters(), &locale),
            link: &links[6],
        },
    ];

    let request_link = if can_create(state, current.user.id).await? {
        crate::vendor::action_view::link_to(
            Some(&crate::vendor::action_view::Content::text(t(
                &locale,
                "exports.archive_takeout.request",
            ))),
            EXPORT_PATH,
            &[
                (
                    "class".to_owned(),
                    crate::vendor::action_view::AttrValue::str("button"),
                ),
                (
                    "method".to_owned(),
                    crate::vendor::action_view::AttrValue::str("post"),
                ),
            ],
        )
    } else {
        String::new()
    };

    let records = Backup::for_user(state.reading(), current.user.id).await?;
    let mut prepared = Vec::with_capacity(records.len());
    for backup in &records {
        let size = backup.dump_file_size.map(|size| human_size(size, &locale));
        let download = match size {
            Some(_) => crate::app::helpers::admin_helpers::filter_helper::table_link_to(
                &state.web.assets,
                "download",
                t(&locale, "exports.archive_takeout.download"),
                &web.routes.download_backup_url(backup.id),
                &[],
            ),
            None => String::new(),
        };
        prepared.push((backup, download));
    }
    let backups: Vec<BackupEntry<'_>> = prepared
        .iter()
        .map(|(backup, download)| BackupEntry {
            created_at: backup.created_at,
            size: backup.dump_file_size.map(|size| human_size(size, &locale)),
            download_link: download,
        })
        .collect();

    let body = show_view::render(&Show {
        locale: &locale,
        rows: &rows,
        request_link: &request_link,
        backups: &backups,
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
            current_path: EXPORT_PATH.to_owned(),
        },
    )
    .await
}
