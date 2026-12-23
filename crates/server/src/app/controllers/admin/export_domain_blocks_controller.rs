use axum::extract::{ConnectInfo, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Router};
use serde_json::Value;

use crate::app::controllers::admin::base_controller::authorize;
use crate::app::controllers::admin::base_controller::{
    begin_page, finish_error, finish_page, finish_response,
};
use crate::app::controllers::application_controller::Web;
use crate::app::controllers::concerns::admin::export_controller_concern::{
    accepts_csv, import_params, send_export_file,
};
use crate::app::views::admin::export_domain_allows::new::New;
use crate::app::views::admin::export_domain_blocks::domain_block::{
    self as item_view, DomainBlock as DomainBlockItem,
};
use crate::app::views::admin::export_domain_blocks::import::{self as import_view, Import};
use crate::app::views::admin::export_domain_blocks::new as new_view;
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::page;
use crate::app::views::views_i18n::{t, t_with};
use crate::error::{AppError, AppResult};
use crate::models::admin_import::{self as import, Field};
use crate::models::domain_block::{self, Severity};
use crate::models::instance::Instance;
use crate::vendor::action_controller::Parameters;
use crate::AppState;

pub const NEW_PATH: &str = "/admin/export_domain_blocks/new";

pub const IMPORT_PATH: &str = "/admin/export_domain_blocks/import";

pub const BATCH_DOMAIN_BLOCKS_PATH: &str = "/admin/domain_blocks/batch";

pub const INSTANCES_PATH: &str = "/admin/instances";

pub const EXPORT_FILENAME: &str = "domain_blocks.csv";

pub const EXPORT_HEADERS: [&str; 6] = [
    "#domain",
    "#severity",
    "#reject_media",
    "#reject_reports",
    "#public_comment",
    "#obfuscate",
];

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/admin/export_domain_blocks/new", get(new))
        .route("/admin/export_domain_blocks/export", get(export))
        .route("/admin/export_domain_blocks/export.csv", get(export))
        .route("/admin/export_domain_blocks/import", post(import_action))
}

pub async fn new(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        authorize(&web, crate::policies::domain_block::create)?;
        render_new(&state, &mut web).await
    }
    .await;
    finish_page(&mut web, result)
}

pub async fn export(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    env: crate::support::action_dispatch::request::RequestEnv,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        authorize(&web, crate::policies::instance::index)?;
        if !accepts_csv(&env) {
            return Err(AppError::Status(406));
        }
        let blocks = sqlx::query_as::<_, (String, Option<i32>, bool, bool, Option<String>, bool)>(
            "SELECT domain, severity, reject_media, reject_reports, public_comment, obfuscate \
             FROM domain_blocks WHERE severity IN (0,1) OR reject_media = TRUE ORDER BY id ASC",
        )
        .fetch_all(state.reading())
        .await?;

        let mut rows: Vec<Vec<Option<String>>> = vec![EXPORT_HEADERS
            .iter()
            .map(|header| Some((*header).to_owned()))
            .collect()];
        for (domain, severity, reject_media, reject_reports, public_comment, obfuscate) in blocks {
            rows.push(vec![
                Some(domain),
                Some(
                    Severity::from_i32(severity.unwrap_or(0))
                        .unwrap_or(Severity::Silence)
                        .name()
                        .to_owned(),
                ),
                Some(reject_media.to_string()),
                Some(reject_reports.to_string()),
                public_comment,
                Some(obfuscate.to_string()),
            ]);
        }
        let response = send_export_file(crate::vendor::ruby_csv::generate(&rows), EXPORT_FILENAME);
        Ok(web.finish(response))
    }
    .await;
    finish_response(&mut web, result)
}

struct Preview {
    domain: String,
    severity: Severity,
    reject_media: bool,
    reject_reports: bool,
    obfuscate: bool,
    public_comment: Option<String>,
}

pub async fn import_action(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    request: axum::extract::Request,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    if let Err(error) = authorize(&web, crate::policies::domain_block::create) {
        return finish_error(&mut web, error);
    }
    let params = match Parameters::from_request(request).await {
        Ok(params) => params,
        Err(error) => return finish_error(&mut web, error),
    };
    let locale = web.locale();

    let file = match import_params(&params) {
        Ok(file) => file,
        Err(_) => {
            web.flash.set_now(
                "alert",
                Value::String(t(&locale, "admin.export_domain_blocks.no_file").to_owned()),
            );
            let rendered = render_new(&state, &mut web).await;
            return finish_page(&mut web, rendered);
        }
    };

    let filename = file
        .map(|file| file.original_filename.clone())
        .unwrap_or_default();
    let source = match file {
        Some(file) => match file.read().await {
            Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
            Err(error) => return finish_error(&mut web, AppError::Internal(error.to_string())),
        },
        None => String::new(),
    };

    if !import::validate(Some(&source)).is_empty() {
        let rendered = render_new(&state, &mut web).await;
        return finish_page(&mut web, rendered);
    }

    let now = chrono::Utc::now().naive_utc();
    let global_private_comment = t_with(
        &locale,
        "admin.export_domain_blocks.import.private_comment_template",
        &[
            ("source", &filename),
            (
                "date",
                &crate::vendor::ruby_datetime::localized_datetime(now, &locale),
            ),
        ],
    );

    let rows = match import::csv_rows(&source) {
        Ok(rows) => rows,
        Err(_) => {
            let rendered = render_new(&state, &mut web).await;
            return finish_page(&mut web, rendered);
        }
    };

    let mut previews: Vec<Preview> = Vec::new();
    let mut alert: Option<String> = None;
    for row in rows {
        let text = |name: &str| {
            row.iter().find_map(|(header, field)| {
                if header.as_deref() != Some(name) {
                    return None;
                }
                match field {
                    Field::Text(value) | Field::Symbol(value) => value.clone(),
                    Field::Boolean(value) => value.map(|value| value.to_string()),
                }
            })
        };
        let flag = |name: &str| {
            row.iter()
                .find_map(|(header, field)| {
                    if header.as_deref() != Some(name) {
                        return None;
                    }
                    match field {
                        Field::Boolean(value) => *value,
                        _ => None,
                    }
                })
                .unwrap_or(false)
        };

        let Some(domain) = text("#domain") else {
            continue;
        };
        let domain = crate::vendor::ruby_string::strip(&domain).to_owned();

        match domain_block::rule_for_db(state.reading(), Some(&domain)).await {
            Ok(Some(_)) => continue,
            Ok(None) => {}
            Err(error) => return finish_error(&mut web, error),
        }

        let severity_name = text("#severity").unwrap_or_else(|| "suspend".to_owned());
        let Some(severity) = Severity::from_name(&severity_name) else {
            alert = Some(t_with(
                &locale,
                "admin.export_domain_blocks.invalid_domain_block",
                &[(
                    "error",
                    &format!("'{severity_name}' is not a valid severity"),
                )],
            ));
            continue;
        };

        if let Err(message) = validate_domain(&domain) {
            alert = Some(t_with(
                &locale,
                "admin.export_domain_blocks.invalid_domain_block",
                &[("error", &message)],
            ));
            continue;
        }

        previews.push(Preview {
            domain,
            severity,
            reject_media: flag("#reject_media"),
            reject_reports: flag("#reject_reports"),
            obfuscate: flag("#obfuscate"),
            public_comment: text("#public_comment"),
        });
    }

    let domains: Vec<String> = previews.iter().map(|row| row.domain.clone()).collect();
    let warning_domains: Vec<String> =
        match Instance::with_domain_follows(state.reading(), &domains).await {
            Ok(instances) => instances
                .into_iter()
                .map(|instance| instance.domain)
                .collect(),
            Err(error) => return finish_error(&mut web, error),
        };

    if let Some(message) = alert {
        web.flash.set_now("alert", Value::String(message));
    }

    let rendered = render_import(
        &state,
        &mut web,
        &previews,
        &warning_domains,
        &global_private_comment,
    )
    .await;
    finish_page(&mut web, rendered)
}

fn domain_message(kind: &str) -> String {
    crate::app::lib::validation_error_formatter::Entry::new(
        crate::models::domain_block::MODEL_NAME,
        "domain",
        kind,
    )
    .full_message(&crate::app::lib::validation_error_formatter::current_locale())
}

fn validate_domain(domain: &str) -> Result<(), String> {
    let normalized = crate::vendor::addressable_host::normalize_domain(Some(domain))
        .map_err(|_| domain_message("invalid"))?
        .unwrap_or_default();
    if normalized.is_empty() {
        return Err(domain_message("blank"));
    }
    if !crate::validators::domain_validator::is_compliant(&normalized) {
        return Err(domain_message("invalid"));
    }
    Ok(())
}

async fn render_new(state: &AppState, web: &mut Web) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let token = web.csrf_token();
    let body = new_view::render(&New {
        locale: &locale,
        url: IMPORT_PATH,
        authenticity_token: Some(&token),
    });
    let title = new_view::page_title(&locale);

    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: &title,
            heading: None,
            heading_actions: None,
            body: &body,
            current_path: INSTANCES_PATH.to_owned(),
        },
    )
    .await
}

async fn render_import(
    state: &AppState,
    web: &mut Web,
    previews: &[Preview],
    warning_domains: &[String],
    global_private_comment: &str,
) -> AppResult<page::Rendered> {
    let locale = web.locale();

    let items: Vec<String> = previews
        .iter()
        .enumerate()
        .map(|(index, preview)| {
            let block = domain_block::DomainBlock {
                domain: preview.domain.clone(),
                severity: preview.severity,
                reject_media: preview.reject_media,
                reject_reports: preview.reject_reports,
                obfuscate: preview.obfuscate,
            };
            let policies = crate::app::helpers::admin_helpers::content_policies_helper::policy_list(
                block.policies().iter().map(|policy| policy.name()),
                |key| t(&locale, key).to_owned(),
            );
            item_view::render(&DomainBlockItem {
                locale: &locale,
                index,
                domain: &preview.domain,
                severity: preview.severity.name(),
                reject_media: preview.reject_media,
                reject_reports: preview.reject_reports,
                obfuscate: preview.obfuscate,
                private_comment: Some(global_private_comment),
                public_comment: preview.public_comment.as_deref(),
                policies: &policies,
                existing_relationships: warning_domains.contains(&preview.domain),
                assets: &state.web.assets,
            })
        })
        .collect();

    let nothing_here = crate::app::helpers::statuses_helper::nothing_here(
        Some("nothing-here--under-tabs"),
        t(&locale, "accounts.nothing_here"),
    );

    let token = web.csrf_token();
    let body = import_view::render(&Import {
        locale: &locale,
        batch_path: BATCH_DOMAIN_BLOCKS_PATH,
        authenticity_token: Some(&token),
        global_private_comment: Some(global_private_comment),
        assets: &state.web.assets,
        items: &items,
        nothing_here: &nothing_here,
    });
    let title = import_view::page_title(&locale);

    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: &title,
            heading: None,
            heading_actions: None,
            body: &body,
            current_path: INSTANCES_PATH.to_owned(),
        },
    )
    .await
}
