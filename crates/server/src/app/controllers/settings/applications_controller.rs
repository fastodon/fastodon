use std::collections::HashMap;

use axum::extract::{ConnectInfo, Path, RawQuery, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};

use crate::app::controllers::application_controller::{halt, Guards, Web};
use crate::app::controllers::settings::base_controller::{
    begin_page, finish_error, finish_page, finish_redirect,
};
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::page;
use crate::app::views::settings::applications::form::Form as FormFields;
use crate::app::views::settings::applications::index::{self as index_view, Entry, Index};
use crate::app::views::settings::applications::new::{self as new_view, New};
use crate::app::views::settings::applications::show::{self as show_view, Show};
use crate::app::views::views_i18n::t;
use crate::error::{AppError, AppResult};
use crate::vendor::action_controller::{self, Parameters};
use crate::vendor::doorkeeper::application::{Application, NewApplication};
use crate::AppState;

pub const APPLICATIONS_PATH: &str = "/settings/applications";

pub const NEW_APPLICATION_PATH: &str = "/settings/applications/new";

pub const NATIVE_REDIRECT_URI: &str = "urn:ietf:wg:oauth:2.0:oob";

pub const PER_PAGE: i64 = 40;

pub fn application_path(id: i64) -> String {
    format!("/settings/applications/{id}")
}

pub fn regenerate_path(id: i64) -> String {
    format!("/settings/applications/{id}/regenerate")
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(APPLICATIONS_PATH, get(index).post(create))
        .route(NEW_APPLICATION_PATH, get(new))
        .route(
            "/settings/applications/{id}",
            get(show).patch(update).put(update).delete(destroy),
        )
        .route(
            "/settings/applications/{id}/regenerate",
            axum::routing::post(regenerate),
        )
}

struct Fields {
    name: Option<String>,
    redirect_uri: Option<String>,
    website: Option<String>,
    scopes: Vec<String>,
}

fn application_params(params: &Parameters) -> Result<Fields, AppError> {
    params.require("doorkeeper_application")?;
    let field = |name: &str| {
        params
            .dig(&["doorkeeper_application", name])
            .and_then(action_controller::to_param_string)
    };
    let scopes = match params.dig(&["doorkeeper_application", "scopes"]) {
        Some(serde_json::Value::Array(items)) => items
            .iter()
            .filter_map(action_controller::to_param_string)
            .filter(|scope| !scope.is_empty())
            .collect(),
        Some(other) => action_controller::to_param_string(other)
            .filter(|scope| !scope.is_empty())
            .map(|scope| vec![scope])
            .unwrap_or_default(),
        None => Vec::new(),
    };
    Ok(Fields {
        name: field("name"),
        redirect_uri: field("redirect_uri"),
        website: field("website"),
        scopes,
    })
}

/// `Doorkeeper.configuration.scopes.group_by { |s| s.split(':').first }`, each group sorted.
pub fn scope_groups() -> Vec<Vec<String>> {
    let mut groups: Vec<(String, Vec<String>)> = Vec::new();
    for scope in crate::vendor::doorkeeper::server_scopes() {
        let key = scope.split(':').next().unwrap_or_default().to_owned();
        match groups.iter_mut().find(|(existing, _)| *existing == key) {
            Some((_, values)) => values.push(scope),
            None => groups.push((key, vec![scope])),
        }
    }
    groups
        .into_iter()
        .map(|(_, mut values)| {
            values.sort();
            values
        })
        .collect()
}

pub async fn index(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    RawQuery(raw): RawQuery,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers, Guards::default()).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let query = Parameters::query_strings(raw.as_deref())?;
        render_index(&state, &mut web, &query).await
    }
    .await;
    finish_page(&mut web, result)
}

pub async fn new(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers, Guards::default()).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let fields = Fields {
        name: None,
        redirect_uri: Some(NATIVE_REDIRECT_URI.to_owned()),
        website: None,
        scopes: vec!["profile".to_owned()],
    };
    let rendered = render_new(&state, &mut web, &fields, &[]).await;
    finish_page(&mut web, rendered)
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
        let Some(current) = web.current.clone() else {
            return Err(AppError::Internal("missing user".to_owned()));
        };
        let fields = application_params(&params)?;

        let outcome = Application::create(
            state.writing(),
            &NewApplication {
                name: fields.name.clone().unwrap_or_default(),
                redirect_uri: fields.redirect_uri.clone().unwrap_or_default(),
                scopes: fields.scopes.join(" "),
                website: fields.website.clone(),
                owner_id: Some(current.user.id),
                owner_type: Some("User".to_owned()),
                confidential: true,
                superapp: false,
            },
        )
        .await;
        Ok(match outcome {
            Ok(_) => {
                let locale = web.locale();
                web.flash.set(
                    "notice",
                    serde_json::Value::String(t(&locale, "applications.created").to_owned()),
                );
                finish_redirect(&mut web, APPLICATIONS_PATH)
            }
            Err(AppError::Validation(message)) => {
                let errors = vec![message];
                let rendered = render_new(&state, &mut web, &fields, &errors).await;
                finish_page(&mut web, rendered)
            }
            Err(error) => finish_error(&mut web, error),
        })
    }
    .await;
    web.respond(result)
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
        let application = owned_application(&state, &web, id).await?;
        let fields = fields_from(&application);
        render_show(&state, &mut web, &application, &fields, &[]).await
    }
    .await;
    finish_page(&mut web, result)
}

pub async fn update(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    request: axum::extract::Request,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers, Guards::default()).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let Some(current) = web.current.clone() else {
            return Err(AppError::Internal("missing user".to_owned()));
        };
        let id = id.parse::<i64>().map_err(|_| AppError::NotFound)?;
        let params = Parameters::from_request(request).await?;
        let application = owned_application(&state, &web, id).await?;
        let fields = application_params(&params)?;

        let scopes = crate::vendor::doorkeeper::scopes_from_array(&fields.scopes).join(" ");
        let candidate = NewApplication {
            name: fields.name.clone().unwrap_or_default(),
            redirect_uri: fields.redirect_uri.clone().unwrap_or_default(),
            scopes: scopes.clone(),
            website: fields.website.clone(),
            owner_id: application.owner_id,
            owner_type: application.owner_type.clone(),
            confidential: application.confidential,
            superapp: application.superapp,
        };
        let errors = crate::vendor::doorkeeper::application::validate(&candidate);
        if !errors.is_empty() {
            let messages = errors
                .iter()
                .map(|error| error.message())
                .collect::<Vec<_>>();
            let rendered = render_show(&state, &mut web, &application, &fields, &messages).await;
            return Ok(finish_page(&mut web, rendered));
        }

        let scopes_changed = scopes != application.scopes;
        sqlx::query(
            "UPDATE oauth_applications SET name = $2, redirect_uri = $3, scopes = $4, website = $5, \
             updated_at = (now() AT TIME ZONE 'UTC') WHERE id = $1",
        )
        .bind(application.id)
        .bind(&candidate.name)
        .bind(&candidate.redirect_uri)
        .bind(&scopes)
        .bind(&candidate.website)
        .execute(state.writing())
        .await?;

        let locale = web.locale();
        if scopes_changed {
            destroy_token(&state, &current, application.id).await?;
            web.flash.set(
                "notice",
                serde_json::Value::String(t(&locale, "applications.token_regenerated").to_owned()),
            );
        } else {
            web.flash.set(
                "notice",
                serde_json::Value::String(t(&locale, "generic.changes_saved_msg").to_owned()),
            );
        }
        Ok(finish_redirect(&mut web, &application_path(application.id)))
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
        let application = owned_application(&state, &web, id).await?;
        sqlx::query("DELETE FROM oauth_applications WHERE id = $1")
            .bind(application.id)
            .execute(state.writing())
            .await?;
        let locale = web.locale();
        web.flash.set(
            "notice",
            serde_json::Value::String(t(&locale, "applications.destroyed").to_owned()),
        );
        Ok(finish_redirect(&mut web, APPLICATIONS_PATH))
    }
    .await;
    web.respond(result)
}

pub async fn regenerate(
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
        let Some(current) = web.current.clone() else {
            return Err(AppError::Internal("missing user".to_owned()));
        };
        let id = id.parse::<i64>().map_err(|_| AppError::NotFound)?;
        let application = owned_application(&state, &web, id).await?;
        destroy_token(&state, &current, application.id).await?;
        let locale = web.locale();
        web.flash.set(
            "notice",
            serde_json::Value::String(t(&locale, "applications.token_regenerated").to_owned()),
        );
        Ok(finish_redirect(&mut web, &application_path(application.id)))
    }
    .await;
    web.respond(result)
}

async fn destroy_token(
    state: &AppState,
    current: &crate::app::controllers::application_controller::CurrentUser,
    application_id: i64,
) -> AppResult<()> {
    let user = crate::models::user::PersistedUser::find(state.reading(), current.user.id).await?;
    if let Some(token_id) = user
        .token_for_app(state.writing(), Some(application_id))
        .await?
    {
        sqlx::query("DELETE FROM oauth_access_tokens WHERE id = $1")
            .bind(token_id)
            .execute(state.writing())
            .await?;
    }
    Ok(())
}

async fn owned_application(state: &AppState, web: &Web, id: i64) -> AppResult<Application> {
    let current = web
        .current
        .as_ref()
        .ok_or_else(|| AppError::Internal("missing user".to_owned()))?;
    let application = Application::find_by_id(state.reading(), id)
        .await?
        .filter(|application| {
            application.owner_id == Some(current.user.id)
                && application.owner_type.as_deref() == Some("User")
        })
        .ok_or(AppError::NotFound)?;
    Ok(application)
}

fn fields_from(application: &Application) -> Fields {
    Fields {
        name: Some(application.name.clone()),
        redirect_uri: Some(application.redirect_uri.clone()),
        website: application.website.clone(),
        scopes: application.scope_list(),
    }
}

fn form_fields<'a>(
    locale: &'a str,
    fields: &'a Fields,
    groups: &'a [Vec<String>],
    errors: &'a [String],
) -> FormFields<'a> {
    FormFields {
        locale,
        name: fields.name.as_deref(),
        website: fields.website.as_deref(),
        redirect_uri: fields.redirect_uri.as_deref(),
        native_redirect_uri: NATIVE_REDIRECT_URI,
        scope_groups: groups,
        selected_scopes: &fields.scopes,
        name_errors: errors,
        redirect_uri_errors: &[],
        scopes_errors: &[],
    }
}

async fn render_index(
    state: &AppState,
    web: &mut Web,
    query: &HashMap<String, String>,
) -> AppResult<page::Rendered> {
    let current = web
        .current
        .clone()
        .ok_or_else(|| AppError::Internal("missing user".to_owned()))?;
    let locale = web.locale();

    let total: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM oauth_applications WHERE owner_id = $1 AND owner_type = 'User'",
    )
    .bind(current.user.id)
    .fetch_one(state.reading())
    .await?;
    let page_number = crate::vendor::kaminari::page_number(query.get("page"));
    let total_pages = crate::vendor::kaminari::total_pages(total, PER_PAGE);
    let offset = crate::vendor::kaminari::offset(page_number, PER_PAGE);

    let records = sqlx::query_as::<_, Application>(sqlx::AssertSqlSafe(format!(
        "SELECT {} FROM oauth_applications WHERE owner_id = $1 AND owner_type = 'User' \
         ORDER BY id DESC LIMIT $2 OFFSET $3",
        crate::vendor::doorkeeper::application::COLUMNS
    )))
    .bind(current.user.id)
    .bind(PER_PAGE)
    .bind(offset)
    .fetch_all(state.reading())
    .await?;

    let mut prepared = Vec::with_capacity(records.len());
    for application in &records {
        let scopes: Vec<(String, String)> = application
            .scopes
            .split_whitespace()
            .map(|scope| {
                (
                    scope.to_owned(),
                    crate::app::views::settings::applications::form::scope_description(
                        &locale, scope,
                    ),
                )
            })
            .collect();
        let delete_link = crate::app::helpers::admin_helpers::filter_helper::table_link_to(
            &state.web.assets,
            "close",
            t(&locale, "doorkeeper.applications.index.delete"),
            &application_path(application.id),
            &[
                ("method", "delete"),
                (
                    "data-confirm",
                    t(&locale, "doorkeeper.applications.confirmations.destroy"),
                ),
            ],
        );
        prepared.push((
            application,
            scopes,
            delete_link,
            application_path(application.id),
        ));
    }
    let entries: Vec<Entry<'_>> = prepared
        .iter()
        .map(|(application, scopes, delete_link, path)| Entry {
            name: &application.name,
            path,
            scopes,
            delete_link,
        })
        .collect();

    let pagination = page::paginate(state, &locale, page_number, total_pages, &|page| {
        let pairs: Vec<(&str, Option<String>)> = if page > 1 {
            vec![("page", Some(page.to_string()))]
        } else {
            Vec::new()
        };
        crate::config::routes::with_query(APPLICATIONS_PATH, &pairs)
    });

    let body = index_view::render(&Index {
        locale: &locale,
        entries: &entries,
        pagination: &pagination,
    });
    let title = index_view::page_title(&locale);
    let actions = index_view::heading_actions(&locale, NEW_APPLICATION_PATH);

    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: &title,
            heading: None,
            heading_actions: Some(&actions),
            body: &body,
            current_path: APPLICATIONS_PATH.to_owned(),
        },
    )
    .await
}

async fn render_new(
    state: &AppState,
    web: &mut Web,
    fields: &Fields,
    errors: &[String],
) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let groups = scope_groups();
    let token = web.csrf_token();
    let form = form_fields(&locale, fields, &groups, errors);
    let body = new_view::render(&New {
        locale: &locale,
        url: APPLICATIONS_PATH,
        authenticity_token: Some(&token),
        fields: &form,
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
            current_path: NEW_APPLICATION_PATH.to_owned(),
        },
    )
    .await
}

async fn render_show(
    state: &AppState,
    web: &mut Web,
    application: &Application,
    fields: &Fields,
    errors: &[String],
) -> AppResult<page::Rendered> {
    let current = web
        .current
        .clone()
        .ok_or_else(|| AppError::Internal("missing user".to_owned()))?;
    let locale = web.locale();
    let groups = scope_groups();

    let user = crate::models::user::PersistedUser::find(state.reading(), current.user.id).await?;
    let token_id = user
        .token_for_app(state.writing(), Some(application.id))
        .await?;
    let token_value: String = match token_id {
        Some(id) => {
            sqlx::query_scalar("SELECT token FROM oauth_access_tokens WHERE id = $1")
                .bind(id)
                .fetch_one(state.reading())
                .await?
        }
        None => String::new(),
    };

    let regenerate_link = crate::app::helpers::admin_helpers::filter_helper::table_link_to(
        &state.web.assets,
        "refresh",
        t(&locale, "applications.regenerate_token"),
        &regenerate_path(application.id),
        &[("method", "post")],
    );

    let csrf = web.csrf_token();
    let form = form_fields(&locale, fields, &groups, errors);
    let body = show_view::render(&Show {
        locale: &locale,
        url: &application_path(application.id),
        application_id: application.id,
        authenticity_token: Some(&csrf),
        uid: &application.uid,
        secret: &application.secret,
        token: &token_value,
        regenerate_link: &regenerate_link,
        fields: &form,
    });
    let title = show_view::page_title(&locale, &application.name);

    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: &title,
            heading: None,
            heading_actions: None,
            body: &body,
            current_path: application_path(application.id),
        },
    )
    .await
}
