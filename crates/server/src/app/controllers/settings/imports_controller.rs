use axum::extract::{ConnectInfo, Path, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};
use serde_json::Value;

use crate::app::controllers::application_controller::{halt, Guards, Web};
use crate::app::controllers::concerns::settings::export_controller_concern;
use crate::app::controllers::settings::base_controller::{
    begin_page, finish_error, finish_page, finish_redirect,
};
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::page;
use crate::app::views::settings::imports::index::{self as index_view, Index, Recent};
use crate::app::views::settings::imports::show::{self as show_view, Show};
use crate::app::views::views_i18n::t;
use crate::error::{AppError, AppResult};
use crate::models::bulk_import::{BulkImport, ImportType, State as ImportState};
use crate::models::form::import::{self as form_import, Messages, Upload};
use crate::vendor::action_controller::{self, Parameters};
use crate::AppState;

pub const IMPORTS_PATH: &str = "/settings/imports";

pub const RECENT_IMPORTS_LIMIT: i64 = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureFormat {
    Csv,
    Json,
}

pub fn import_path(id: i64) -> String {
    format!("/settings/imports/{id}")
}

pub fn confirm_path(id: i64) -> String {
    format!("/settings/imports/{id}/confirm")
}

pub fn failures_path(id: i64, format: &str) -> String {
    format!("/settings/imports/{id}/failures.{format}")
}

pub fn failure_filename(import_type: ImportType) -> &'static str {
    match import_type {
        ImportType::Following => "following_accounts_failures.csv",
        ImportType::Blocking => "blocked_accounts_failures.csv",
        ImportType::Muting => "muted_accounts_failures.csv",
        ImportType::DomainBlocking => "blocked_domains_failures.csv",
        ImportType::Bookmarks => "bookmarks_failures.csv",
        ImportType::Lists => "lists_failures.csv",
        ImportType::CustomFilters => "custom_filters_failures.json",
    }
}

pub fn failure_headers(import_type: ImportType) -> Option<&'static [&'static str]> {
    match import_type {
        ImportType::Following => Some(&[
            "Account address",
            "Show boosts",
            "Notify on new posts",
            "Languages",
        ]),
        ImportType::Muting => Some(&["Account address", "Hide notifications"]),
        _ => None,
    }
}

pub fn failure_format(
    env: &crate::support::action_dispatch::request::RequestEnv,
) -> AppResult<FailureFormat> {
    let csv = crate::support::action_dispatch::mime::by_extension("csv")
        .cloned()
        .expect("csv is registered");
    crate::support::action_dispatch::mime::respond_to(
        &env.mime_negotiation(),
        &[csv, crate::support::action_dispatch::mime::json()],
    )
    .and_then(|format| match format.symbol.as_deref() {
        Some("csv") => Some(FailureFormat::Csv),
        Some("json") => Some(FailureFormat::Json),
        _ => None,
    })
    .ok_or(AppError::Status(406))
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(IMPORTS_PATH, get(index).post(create))
        .route("/settings/imports/{id}", get(show).delete(destroy))
        .route(
            "/settings/imports/{id}/confirm",
            axum::routing::post(confirm),
        )
        .route("/settings/imports/{id}/failures", get(failures))
        .route("/settings/imports/{id}/failures.csv", get(failures))
        .route("/settings/imports/{id}/failures.json", get(failures))
}

pub async fn index(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers, Guards::default()).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let rendered = render_index(&state, &mut web, None, false, &[]).await;
    finish_page(&mut web, rendered)
}

pub async fn show(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers, Guards::default()).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let id = id.parse::<i64>().map_err(|_| AppError::NotFound)?;
        let record = unconfirmed_import(&state, &web, id).await?;
        render_show(&state, &mut web, &record).await
    }
    .await;
    finish_page(&mut web, result)
}

pub async fn confirm(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers, Guards::default()).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let id = id.parse::<i64>().map_err(|_| AppError::NotFound)?;
        let record = unconfirmed_import(&state, &web, id).await?;
        record
            .set_state(state.writing(), ImportState::Scheduled)
            .await?;
        let mut redis = state.redis.clone();
        crate::app::workers::perform_async(
            &mut redis,
            crate::app::workers::bulk_import(),
            vec![serde_json::json!(record.id)],
        )
        .await?;
        let locale = web.locale();
        web.flash.set(
            "notice",
            serde_json::Value::String(t(&locale, "imports.success").to_owned()),
        );
        Ok(finish_redirect(&mut web, IMPORTS_PATH))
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
    let mut web = match begin_page(&state, peer, &headers, Guards::default()).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let id = id.parse::<i64>().map_err(|_| AppError::NotFound)?;
        let record = unconfirmed_import(&state, &web, id).await?;
        sqlx::query("DELETE FROM bulk_imports WHERE id = $1")
            .bind(record.id)
            .execute(state.writing())
            .await?;
        Ok(finish_redirect(&mut web, IMPORTS_PATH))
    }
    .await;
    web.respond(result)
}

pub async fn failures(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    env: crate::support::action_dispatch::request::RequestEnv,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers, Guards::default()).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let id = id.parse::<i64>().map_err(|_| AppError::NotFound)?;
        let record = finished_import(&state, &web, id).await?;
        let Some(import_type) = record.import_type() else {
            return Err(AppError::NotFound);
        };
        let format = failure_format(&env)?;

        let rows =
            crate::models::bulk_import_row::BulkImportRow::for_import(state.reading(), record.id)
                .await?;

        let body = if format == FailureFormat::Json {
            let filters: Vec<Value> = rows
                .iter()
                .filter(|_| import_type == ImportType::CustomFilters)
                .filter_map(|row| row.data.clone())
                .collect();
            serde_json::json!({ "custom_filters": filters }).to_string()
        } else {
            let mut table: Vec<Vec<Option<String>>> = Vec::new();
            if let Some(headers) = failure_headers(import_type) {
                table.push(
                    headers
                        .iter()
                        .map(|header| Some((*header).to_owned()))
                        .collect(),
                );
            }
            for row in &rows {
                let data = row.data.clone().unwrap_or(Value::Null);
                let field = |key: &str| data.get(key).and_then(Value::as_str).map(str::to_owned);
                let entry = match import_type {
                    ImportType::Following => vec![
                        field("acct"),
                        Some(
                            data.get("show_reblogs")
                                .and_then(Value::as_bool)
                                .unwrap_or(true)
                                .to_string(),
                        ),
                        Some(
                            data.get("notify")
                                .and_then(Value::as_bool)
                                .unwrap_or(false)
                                .to_string(),
                        ),
                        data.get("languages")
                            .and_then(Value::as_array)
                            .map(|values| {
                                values
                                    .iter()
                                    .filter_map(Value::as_str)
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            }),
                    ],
                    ImportType::Blocking => vec![field("acct")],
                    ImportType::Muting => vec![
                        field("acct"),
                        Some(
                            data.get("hide_notifications")
                                .and_then(Value::as_bool)
                                .unwrap_or(true)
                                .to_string(),
                        ),
                    ],
                    ImportType::DomainBlocking => vec![field("domain")],
                    ImportType::Bookmarks => vec![field("uri")],
                    ImportType::Lists => vec![field("list_name"), field("acct")],
                    ImportType::CustomFilters => continue,
                };
                table.push(entry);
            }
            crate::vendor::ruby_csv::generate(&table)
        };

        let content_type = if format == FailureFormat::Json {
            "application/json"
        } else {
            "text/csv"
        };
        let response =
            export_controller_concern::send_data(body, failure_filename(import_type), content_type);
        Ok(web.finish(response))
    }
    .await;
    web.respond(result)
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
    let mut web = match begin_page(&state, peer, &headers, Guards::default()).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        params.require("form_import")?;
        let field = |name: &str| {
            params
                .dig(&["form_import", name])
                .and_then(action_controller::to_param_string)
        };
        let raw_type = field("type");
        let mode = field("mode");
        let overwrite = form_import::mode_is_overwrite(mode.as_deref());
        Ok(
            match save(&state, &mut web, raw_type.as_deref(), overwrite, &params).await {
                Ok(Ok(bulk_import_id)) => finish_redirect(&mut web, &import_path(bulk_import_id)),
                Ok(Err(errors)) => {
                    let rendered =
                        render_index(&state, &mut web, raw_type.as_deref(), overwrite, &errors)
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

async fn save(
    state: &AppState,
    web: &mut Web,
    raw_type: Option<&str>,
    overwrite: bool,
    params: &Parameters,
) -> AppResult<Result<i64, Vec<String>>> {
    let current = web
        .current
        .clone()
        .ok_or_else(|| AppError::Internal("missing user".to_owned()))?;
    let locale = web.locale();
    let messages = Messages {
        too_large: t(&locale, "imports.errors.too_large"),
        invalid_csv_file: t(&locale, "imports.errors.invalid_csv_file"),
        invalid_json_file: t(&locale, "imports.errors.invalid_json_file"),
        empty: t(&locale, "imports.errors.empty"),
        incompatible_type: t(&locale, "imports.errors.incompatible_type"),
        over_rows_processing_limit: t(&locale, "imports.errors.over_rows_processing_limit"),
        no_data: t(&locale, "imports.errors.no_data"),
        follow_limit_reached: t(&locale, "users.follow_limit_reached"),
    };
    let blank =
        crate::app::lib::validation_error_formatter::Entry::new("form/import", "data", "blank")
            .message(&locale);
    let blank = blank.as_str();

    let Some(import_type) = raw_type.and_then(ImportType::from_name) else {
        return Ok(Err(vec![form_import::Error::TypeBlank.message(blank)]));
    };
    let Some(file) = params.file("form_import[data]") else {
        return Ok(Err(vec![form_import::Error::DataBlank.message(blank)]));
    };
    if let Some(error) = form_import::validate_size(file.size as usize, &messages) {
        return Ok(Err(vec![error.message(blank)]));
    }
    let bytes = file
        .read()
        .await
        .map_err(|error| AppError::Internal(error.to_string()))?;
    let upload = Upload {
        original_filename: &file.original_filename,
        content_type: &file.content_type,
        bytes: &bytes,
    };

    let (rows, likely_mismatched, missing_status, errors) = if form_import::is_json(&upload) {
        if import_type != ImportType::CustomFilters {
            return Ok(Err(vec![messages.incompatible_type.to_owned()]));
        }
        let document: Value = match serde_json::from_slice(upload.bytes) {
            Ok(document) => document,
            Err(error) => {
                return Ok(Err(vec![crate::vendor::i18n::interpolate(
                    messages.invalid_json_file,
                    &[("error", &error.to_string())],
                )]));
            }
        };
        let rows = document
            .get("custom_filters")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let guessed = form_import::guessed_type_json(&document);
        let errors: Vec<_> = form_import::validate_json(rows.len(), &messages)
            .into_iter()
            .collect();
        let missing = missing_statuses(state, &rows).await?;
        (
            rows,
            guessed.is_some_and(|guessed| guessed != import_type),
            missing,
            errors,
        )
    } else {
        let parsed = match form_import::parse_csv(&upload, import_type) {
            Ok(parsed) => parsed,
            Err(form_import::Error::InvalidCsv(message)) => {
                return Ok(Err(vec![crate::vendor::i18n::interpolate(
                    messages.invalid_csv_file,
                    &[("error", &message)],
                )]));
            }
            Err(form_import::Error::Empty(_)) => return Ok(Err(vec![messages.empty.to_owned()])),
            Err(error) => return Ok(Err(vec![error.message(blank)])),
        };
        let stats: (i64, i64) = sqlx::query_as(
            "SELECT COALESCE(following_count, 0), COALESCE(followers_count, 0) \
             FROM account_stats WHERE account_id = $1",
        )
        .bind(current.user.account_id)
        .fetch_optional(state.reading())
        .await?
        .unwrap_or((0, 0));
        let follow_limit = crate::validators::follow_limit::limit_for_account(
            stats.0,
            stats.1,
            crate::validators::follow_limit::DEFAULT_LIMIT,
            crate::validators::follow_limit::DEFAULT_RATIO,
        ) as i64;
        let errors = form_import::validate_csv(
            import_type,
            &parsed.headers,
            parsed.row_count,
            overwrite,
            &form_import::Limits {
                follow_limit,
                following_count: stats.0,
            },
            &messages,
        );
        let guessed = form_import::guessed_type(&parsed.headers, upload.original_filename);
        (
            parsed.rows,
            guessed.is_some_and(|guessed| guessed != import_type),
            false,
            errors,
        )
    };

    if !errors.is_empty() {
        return Ok(Err(errors
            .iter()
            .map(|error| error.message(blank))
            .collect()));
    }

    let bulk_import: BulkImport = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "INSERT INTO bulk_imports \
         (account_id, type, overwrite, state, original_filename, likely_mismatched, \
          missing_status, created_at, updated_at) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, (now() AT TIME ZONE 'UTC'), \
                 (now() AT TIME ZONE 'UTC')) RETURNING {}",
        crate::models::bulk_import::COLUMNS
    )))
    .bind(current.user.account_id)
    .bind(import_type.as_i32())
    .bind(overwrite)
    .bind(ImportState::Unconfirmed.as_i32())
    .bind(upload.original_filename)
    .bind(likely_mismatched)
    .bind(missing_status)
    .fetch_one(state.writing())
    .await?;

    for row in &rows {
        crate::models::bulk_import_row::BulkImportRow::create(state.writing(), bulk_import.id, row)
            .await?;
    }

    sqlx::query(
        "UPDATE bulk_imports SET total_items = $2, updated_at = (now() AT TIME ZONE 'UTC') \
         WHERE id = $1",
    )
    .bind(bulk_import.id)
    .bind(rows.len() as i32)
    .execute(state.writing())
    .await?;

    Ok(Ok(bulk_import.id))
}

async fn missing_statuses(state: &AppState, rows: &[Value]) -> AppResult<bool> {
    let uris: Vec<String> = rows
        .iter()
        .filter_map(|row| row.get("statuses").and_then(Value::as_array))
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect();
    let mut unique = uris.clone();
    unique.sort();
    unique.dedup();
    if unique.is_empty() {
        return Ok(false);
    }
    let found: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM statuses WHERE uri = ANY($1)")
        .bind(&unique)
        .fetch_one(state.reading())
        .await?;
    Ok(unique.len() as i64 != found)
}

async fn owned_import(
    state: &AppState,
    web: &Web,
    id: i64,
    state_filter: ImportState,
) -> AppResult<BulkImport> {
    let current = web
        .current
        .as_ref()
        .ok_or_else(|| AppError::Internal("missing user".to_owned()))?;
    sqlx::query_as::<_, BulkImport>(sqlx::AssertSqlSafe(format!(
        "SELECT {} FROM bulk_imports WHERE id = $1 AND account_id = $2 AND state = $3",
        crate::models::bulk_import::COLUMNS
    )))
    .bind(id)
    .bind(current.user.account_id)
    .bind(state_filter.as_i32())
    .fetch_optional(state.reading())
    .await?
    .ok_or(AppError::NotFound)
}

async fn unconfirmed_import(state: &AppState, web: &Web, id: i64) -> AppResult<BulkImport> {
    owned_import(state, web, id, ImportState::Unconfirmed).await
}

async fn finished_import(state: &AppState, web: &Web, id: i64) -> AppResult<BulkImport> {
    owned_import(state, web, id, ImportState::Finished).await
}

async fn render_show(
    state: &AppState,
    web: &mut Web,
    record: &BulkImport,
) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let import_type = record.import_type().ok_or(AppError::NotFound)?.name();

    let body = show_view::render(&Show {
        locale: &locale,
        import_type,
        likely_mismatched: record.likely_mismatched,
        missing_status: record.missing_status,
        overwrite: record.overwrite,
        original_filename: &record.original_filename,
        total_items: i64::from(record.total_items),
        cancel_path: &import_path(record.id),
        confirm_path: &confirm_path(record.id),
    });
    let title = show_view::page_title(&locale, import_type);

    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: &title,
            heading: None,
            heading_actions: None,
            body: &body,
            current_path: import_path(record.id),
        },
    )
    .await
}

async fn render_index(
    state: &AppState,
    web: &mut Web,
    selected_type: Option<&str>,
    overwrite: bool,
    errors: &[String],
) -> AppResult<page::Rendered> {
    let current = web
        .current
        .clone()
        .ok_or_else(|| AppError::Internal("missing user".to_owned()))?;
    let locale = web.locale();

    let records = sqlx::query_as::<_, BulkImport>(sqlx::AssertSqlSafe(format!(
        "SELECT {} FROM bulk_imports WHERE account_id = $1 ORDER BY id DESC LIMIT $2",
        crate::models::bulk_import::COLUMNS
    )))
    .bind(current.user.account_id)
    .bind(RECENT_IMPORTS_LIMIT)
    .fetch_all(state.reading())
    .await?;

    let mut prepared = Vec::with_capacity(records.len());
    for record in &records {
        let import_type = record.import_type();
        let type_name = import_type
            .map(|import_type| t(&locale, &format!("imports.types.{}", import_type.name())))
            .unwrap_or_default()
            .to_owned();
        let state_name = record
            .state_enum()
            .map(|state| t(&locale, &format!("imports.states.{}", state.name())))
            .unwrap_or_default();
        let state_link = if record.state_enum() == Some(ImportState::Unconfirmed) {
            crate::vendor::action_view::link_to(
                Some(&crate::vendor::action_view::Content::text(state_name)),
                &import_path(record.id),
                &[],
            )
        } else {
            crate::vendor::action_view::escape_once_html(state_name)
        };
        let failures = if record.failure_count() > 0 {
            let format = if import_type == Some(ImportType::CustomFilters) {
                "json"
            } else {
                "csv"
            };
            let label = record.failure_count().to_string();
            if record.state_enum() == Some(ImportState::Finished) {
                crate::vendor::action_view::link_to(
                    Some(&crate::vendor::action_view::Content::text(label)),
                    &failures_path(record.id, format),
                    &[],
                )
            } else {
                crate::vendor::action_view::escape_once_html(&label)
            }
        } else {
            String::new()
        };
        prepared.push((record, type_name, state_link, failures));
    }

    let recent: Vec<Recent<'_>> = prepared
        .iter()
        .map(|(record, type_name, state_link, failures)| Recent {
            dom_id: format!("bulk_import_{}", record.id),
            type_name,
            state_link,
            imported_items: record.imported_items,
            total_items: record.total_items,
            created_at: record.created_at,
            failures,
        })
        .collect();

    let token = web.csrf_token();
    let body = index_view::render(&Index {
        locale: &locale,
        url: IMPORTS_PATH,
        authenticity_token: Some(&token),
        selected_type,
        mode: if overwrite { "overwrite" } else { "merge" },
        data_errors: errors,
        recent: &recent,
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
            current_path: IMPORTS_PATH.to_owned(),
        },
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failure_download_routes_and_formats_match_rails() {
        let _: Router<AppState> = routes();
        let mut env = crate::support::action_dispatch::request::RequestEnv {
            path: "/settings/imports/1/failures".to_owned(),
            ..Default::default()
        };
        assert!(failure_format(&env).is_err());
        env.path = "/settings/imports/1/failures.csv".to_owned();
        assert_eq!(failure_format(&env).unwrap(), FailureFormat::Csv);
        env.path = "/settings/imports/1/failures.json".to_owned();
        assert_eq!(failure_format(&env).unwrap(), FailureFormat::Json);
        env.path = "/settings/imports/1/failures".to_owned();
        env.rack_env
            .insert("HTTP_ACCEPT".to_owned(), "application/jrd+json".to_owned());
        assert_eq!(failure_format(&env).unwrap(), FailureFormat::Json);
        env.rack_env
            .insert("HTTP_ACCEPT".to_owned(), "*/*".to_owned());
        assert_eq!(failure_format(&env).unwrap(), FailureFormat::Csv);
    }
}
