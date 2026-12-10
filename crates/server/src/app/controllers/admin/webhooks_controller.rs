use crate::vendor::ruby_string::is_blank;
use std::collections::HashMap;

use axum::extract::{ConnectInfo, Path, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Router};

use crate::app::controllers::admin::base_controller::{actor, authorize};
use crate::app::controllers::admin::base_controller::{
    begin_page, finish_error, finish_html, finish_page, finish_redirect, finish_response, FORBIDDEN,
};
use crate::app::controllers::application_controller::Web;
use crate::app::views::admin::webhooks::form::{Fields, EVENTS};
use crate::app::views::admin::webhooks::webhook::{self as item_view, Webhook as WebhookItem};
use crate::app::views::admin::webhooks::{edit as edit_view, index as index_view};
use crate::app::views::admin::webhooks::{new as new_view, show as show_view};
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::page;
use crate::app::views::shared::error_messages;
use crate::app::views::views_i18n::t;
use crate::error::{AppError, AppResult};
use crate::models::user_role::Privilege;
use crate::models::webhook::Webhook;
use crate::vendor::action_controller::Parameters;
use crate::AppState;

pub const WEBHOOKS_PATH: &str = "/admin/webhooks";

pub const NEW_WEBHOOK_PATH: &str = "/admin/webhooks/new";

pub const PER_PAGE: i64 = 40;

pub fn webhook_path(id: i64) -> String {
    format!("/admin/webhooks/{id}")
}

pub fn edit_webhook_path(id: i64) -> String {
    format!("/admin/webhooks/{id}/edit")
}

pub fn enable_webhook_path(id: i64) -> String {
    format!("/admin/webhooks/{id}/enable")
}

pub fn disable_webhook_path(id: i64) -> String {
    format!("/admin/webhooks/{id}/disable")
}

pub fn rotate_webhook_secret_path(id: i64) -> String {
    format!("/admin/webhooks/{id}/secret/rotate")
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/admin/webhooks", get(index).post(create))
        .route("/admin/webhooks/new", get(new))
        .route("/admin/webhooks/{id}/edit", get(edit))
        .route(
            "/admin/webhooks/{id}",
            get(show).patch(update).put(update).delete(destroy),
        )
        .route("/admin/webhooks/{id}/enable", post(enable))
        .route("/admin/webhooks/{id}/disable", post(disable))
        .route("/admin/webhooks/{id}/secret/rotate", post(rotate))
}

fn record_of(record: &Webhook) -> crate::policies::Record<'static> {
    crate::policies::Record {
        required_permissions: record
            .required_permissions()
            .into_iter()
            .flatten()
            .collect(),
        ..crate::policies::Record::default()
    }
}

fn authorize_record(
    web: &Web,
    record: &Webhook,
    allowed: impl Fn(&crate::policies::Actor<'_>, &crate::policies::Record<'_>) -> bool,
) -> AppResult<()> {
    if allowed(&actor(web)?, &record_of(record)) {
        Ok(())
    } else {
        Err(AppError::Forbidden(FORBIDDEN.to_owned()))
    }
}

fn role_permits(web: &Web) -> impl Fn(Privilege) -> bool + use<> {
    let granted = web
        .current
        .as_ref()
        .map(|current| (current.role.clone(), current.everyone_permissions));
    move |privilege| {
        granted
            .as_ref()
            .is_some_and(|(role, everyone)| role.can(&[privilege], *everyone))
    }
}

fn disabled_events(web: &Web) -> Vec<String> {
    let permits = role_permits(web);
    EVENTS
        .iter()
        .filter(|event| {
            crate::models::webhook::permission_for_event(event)
                .is_none_or(|privilege| !permits(privilege))
        })
        .map(|event| (*event).to_owned())
        .collect()
}

struct Submitted {
    url: String,
    template: Option<String>,
    events: Vec<String>,
}

impl Submitted {
    fn from_params(params: &Parameters) -> AppResult<Self> {
        params.require("webhook")?;
        let field = |name: &str| {
            params
                .dig(&["webhook", name])
                .and_then(crate::vendor::action_controller::to_param_string)
        };
        let events = match params.dig(&["webhook", "events"]) {
            Some(serde_json::Value::Array(items)) => items
                .iter()
                .filter_map(crate::vendor::action_controller::to_param_string)
                .collect(),
            _ => Vec::new(),
        };
        Ok(Self {
            url: field("url").unwrap_or_default(),
            template: field("template"),
            events,
        })
    }

    fn event_refs(&self) -> Vec<&str> {
        self.events.iter().map(String::as_str).collect()
    }

    fn template_ref(&self) -> Option<&str> {
        self.template.as_deref().filter(|value| !is_blank(value))
    }
}

async fn load(
    state: &AppState,
    web: &mut Web,
    id: i64,
) -> Result<Webhook, crate::app::controllers::application_controller::Halted> {
    match Webhook::find(state.reading(), id).await {
        Ok(Some(record)) => Ok(record),
        Ok(None) => Err(finish_error(web, AppError::NotFound).into()),
        Err(error) => Err(finish_error(web, error).into()),
    }
}

pub async fn index(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    axum::extract::RawQuery(raw): axum::extract::RawQuery,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        authorize(&web, crate::policies::webhook::index)?;
        let query = crate::vendor::action_controller::Parameters::query_strings(raw.as_deref())?;
        render_index(&state, &mut web, &query).await
    }
    .await;
    finish_page(&mut web, result)
}

pub async fn show(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let id = id.parse::<i64>().map_err(|_| AppError::NotFound)?;
        let record = match load(&state, &mut web, id).await {
            Ok(record) => record,
            Err(response) => return Ok(response.into_response()),
        };
        authorize(&web, crate::policies::webhook::show)?;
        let rendered = render_show(&state, &mut web, &record).await?;
        Ok(finish_html(&mut web, rendered))
    }
    .await;
    finish_response(&mut web, result)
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
        authorize(&web, crate::policies::webhook::create)?;
        render_new(&state, &mut web, None, &[]).await
    }
    .await;
    finish_page(&mut web, result)
}

pub async fn edit(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let id = id.parse::<i64>().map_err(|_| AppError::NotFound)?;
        let record = match load(&state, &mut web, id).await {
            Ok(record) => record,
            Err(response) => return Ok(response.into_response()),
        };
        authorize_record(&web, &record, crate::policies::webhook::update)?;
        let submitted = Submitted {
            url: record.url.clone(),
            template: record.template.clone(),
            events: record.events.clone(),
        };
        let rendered = render_edit(&state, &mut web, record.id, &submitted, &[]).await?;
        Ok(finish_html(&mut web, rendered))
    }
    .await;
    finish_response(&mut web, result)
}

pub async fn create(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    request: axum::extract::Request,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        authorize(&web, crate::policies::webhook::create)?;
        let params = Parameters::from_request(request).await?;
        let submitted = Submitted::from_params(&params)?;

        let permits = role_permits(&web);
        let errors = Webhook::errors_for_create(
            &submitted.url,
            &submitted.event_refs(),
            submitted.template_ref(),
            Some(&permits),
        );
        if !errors.is_empty() {
            let rendered = render_new(&state, &mut web, Some(&submitted), &errors).await;
            return Ok(finish_page(&mut web, rendered));
        }
        Ok(
            match Webhook::create(
                state.writing(),
                &submitted.url,
                &submitted.event_refs(),
                submitted.template_ref(),
                None,
                Some(&permits),
            )
            .await
            {
                Ok(record) => finish_redirect(&mut web, &webhook_path(record.id)),
                Err(error) => finish_error(&mut web, error),
            },
        )
    }
    .await;
    finish_response(&mut web, result)
}

pub async fn update(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    request: axum::extract::Request,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let id = id.parse::<i64>().map_err(|_| AppError::NotFound)?;
        let params = Parameters::from_request(request).await?;
        let mut record = match load(&state, &mut web, id).await {
            Ok(record) => record,
            Err(response) => return Ok(response.into_response()),
        };
        authorize_record(&web, &record, crate::policies::webhook::update)?;
        let submitted = Submitted::from_params(&params)?;

        let permits = role_permits(&web);
        let errors = record.errors_for_update(
            &submitted.url,
            &submitted.event_refs(),
            submitted.template_ref(),
            Some(&permits),
        );
        if !errors.is_empty() {
            let rendered = render_edit(&state, &mut web, record.id, &submitted, &errors).await;
            return Ok(finish_page(&mut web, rendered));
        }
        Ok(
            match record
                .update(
                    state.writing(),
                    &submitted.url,
                    &submitted.event_refs(),
                    submitted.template_ref(),
                    Some(&permits),
                )
                .await
            {
                Ok(()) => finish_redirect(&mut web, &webhook_path(record.id)),
                Err(error) => finish_error(&mut web, error),
            },
        )
    }
    .await;
    finish_response(&mut web, result)
}

pub async fn enable(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    toggle(state, peer, headers, id, true).await
}

pub async fn disable(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    toggle(state, peer, headers, id, false).await
}

async fn toggle(
    state: AppState,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    id: String,
    enabled: bool,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let id = id.parse::<i64>().map_err(|_| AppError::NotFound)?;
        let mut record = match load(&state, &mut web, id).await {
            Ok(record) => record,
            Err(response) => return Ok(response.into_response()),
        };
        let allowed = if enabled {
            crate::policies::webhook::enable
        } else {
            crate::policies::webhook::disable
        };
        authorize(&web, allowed)?;
        record.set_enabled(state.writing(), enabled).await?;
        Ok(finish_redirect(&mut web, &webhook_path(record.id)))
    }
    .await;
    finish_response(&mut web, result)
}

pub async fn rotate(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let id = id.parse::<i64>().map_err(|_| AppError::NotFound)?;
        let mut record = match load(&state, &mut web, id).await {
            Ok(record) => record,
            Err(response) => return Ok(response.into_response()),
        };
        authorize(&web, crate::policies::webhook::rotate_secret)?;
        record.rotate_secret(state.writing()).await?;
        Ok(finish_redirect(&mut web, &webhook_path(record.id)))
    }
    .await;
    finish_response(&mut web, result)
}

pub async fn destroy(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let id = id.parse::<i64>().map_err(|_| AppError::NotFound)?;
        let record = match load(&state, &mut web, id).await {
            Ok(record) => record,
            Err(response) => return Ok(response.into_response()),
        };
        authorize_record(&web, &record, crate::policies::webhook::destroy)?;
        record.destroy(state.writing()).await?;
        Ok(finish_redirect(&mut web, WEBHOOKS_PATH))
    }
    .await;
    finish_response(&mut web, result)
}

async fn render_index(
    state: &AppState,
    web: &mut Web,
    query: &HashMap<String, String>,
) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let can_create = crate::policies::webhook::create(&actor(web)?);

    let records = Webhook::all(state.reading()).await?;
    let page_number = crate::vendor::kaminari::page_number(query.get("page"));
    let total = records.len() as i64;
    let total_pages = crate::vendor::kaminari::total_pages(total, PER_PAGE);
    let offset = crate::vendor::kaminari::offset(page_number, PER_PAGE) as usize;

    let confirm = t(&locale, "admin.accounts.are_you_sure");

    let mut items = Vec::new();
    for record in records.iter().skip(offset).take(PER_PAGE as usize) {
        let actor = actor(web)?;
        let policy_record = record_of(record);
        let edit_link = if crate::policies::webhook::update(&actor, &policy_record) {
            crate::app::helpers::admin_helpers::filter_helper::table_link_to(
                &state.web.assets,
                "edit",
                t(&locale, "admin.webhooks.edit"),
                &edit_webhook_path(record.id),
                &[],
            )
        } else {
            String::new()
        };
        let delete_link = if crate::policies::webhook::destroy(&actor, &policy_record) {
            crate::app::helpers::admin_helpers::filter_helper::table_link_to(
                &state.web.assets,
                "delete",
                t(&locale, "admin.webhooks.delete"),
                &webhook_path(record.id),
                &[("method", "delete"), ("data-confirm", confirm)],
            )
        } else {
            String::new()
        };

        items.push(item_view::render(&WebhookItem {
            locale: &locale,
            url: &record.url,
            path: &webhook_path(record.id),
            assets: &state.web.assets,
            enabled: record.enabled,
            events: &record.events,
            edit_link: &edit_link,
            delete_link: &delete_link,
        }));
    }

    let pagination = page::paginate(state, &locale, page_number, total_pages, &|page| {
        let pairs: Vec<(&str, Option<String>)> = if page > 1 {
            vec![("page", Some(page.to_string()))]
        } else {
            Vec::new()
        };
        crate::config::routes::with_query(WEBHOOKS_PATH, &pairs)
    });

    let body = index_view::render(&index_view::Index {
        locale: &locale,
        items: &items,
        pagination: &pagination,
    });
    let title = index_view::page_title(&locale);
    let actions = index_view::heading_actions(&locale, can_create, NEW_WEBHOOK_PATH);

    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: &title,
            heading: None,
            heading_actions: Some(&actions),
            body: &body,
            current_path: WEBHOOKS_PATH.to_owned(),
        },
    )
    .await
}

async fn render_show(
    state: &AppState,
    web: &mut Web,
    record: &Webhook,
) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let actor = actor(web)?;
    let policy_record = record_of(record);
    let can_update = crate::policies::webhook::update(&actor, &policy_record);
    let can_toggle = if record.enabled {
        crate::policies::webhook::disable(&actor)
    } else {
        crate::policies::webhook::enable(&actor)
    };
    let can_rotate = crate::policies::webhook::rotate_secret(&actor);

    let toggle_link = if can_toggle {
        let (label, path) = if record.enabled {
            (
                t(&locale, "admin.webhooks.disable"),
                disable_webhook_path(record.id),
            )
        } else {
            (
                t(&locale, "admin.webhooks.enable"),
                enable_webhook_path(record.id),
            )
        };
        crate::app::helpers::admin_helpers::filter_helper::table_link_to(
            &state.web.assets,
            "power_off",
            label,
            &path,
            &[("method", "post")],
        )
    } else {
        String::new()
    };
    let rotate_link = if can_rotate {
        crate::app::helpers::admin_helpers::filter_helper::table_link_to(
            &state.web.assets,
            "refresh",
            t(&locale, "admin.webhooks.rotate_secret"),
            &rotate_webhook_secret_path(record.id),
            &[("method", "post")],
        )
    } else {
        String::new()
    };

    let body = show_view::render(&show_view::Show {
        locale: &locale,
        url: &record.url,
        enabled: record.enabled,
        events: &record.events,
        secret: &record.secret,
        toggle_link: &toggle_link,
        rotate_link: &rotate_link,
    });
    let title = show_view::page_title(&locale);
    let edit_link = if can_update {
        show_view::edit_action(&locale, &edit_webhook_path(record.id))
    } else {
        String::new()
    };
    let heading = show_view::heading(&locale, &state.web.assets, &record.url, &edit_link);

    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: &title,
            heading: Some(&heading),
            heading_actions: None,
            body: &body,
            current_path: WEBHOOKS_PATH.to_owned(),
        },
    )
    .await
}

fn fields<'a>(
    locale: &'a str,
    submitted: Option<&'a Submitted>,
    disabled: &'a [String],
    messages: &'a str,
    errors: &'a dyn Fn(&str) -> Vec<String>,
    empty: &'a [String],
) -> Fields<'a> {
    Fields {
        locale,
        url: submitted.map(|submitted| submitted.url.as_str()),
        template: submitted.and_then(|submitted| submitted.template.as_deref()),
        events: submitted.map_or(empty, |submitted| submitted.events.as_slice()),
        disabled_events: disabled,
        error_messages: messages,
        errors,
    }
}

async fn render_new(
    state: &AppState,
    web: &mut Web,
    submitted: Option<&Submitted>,
    errors: &[String],
) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let disabled = disabled_events(web);
    let messages = error_messages::render(&locale, errors.len(), errors);
    let none = |_: &str| Vec::new();
    let empty: [String; 0] = [];
    let body = new_view::render(&new_view::New {
        url: WEBHOOKS_PATH,
        authenticity_token: Some(&web.csrf_token()),
        fields: &fields(&locale, submitted, &disabled, &messages, &none, &empty),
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
            current_path: WEBHOOKS_PATH.to_owned(),
        },
    )
    .await
}

async fn render_edit(
    state: &AppState,
    web: &mut Web,
    id: i64,
    submitted: &Submitted,
    errors: &[String],
) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let disabled = disabled_events(web);
    let messages = error_messages::render(&locale, errors.len(), errors);
    let none = |_: &str| Vec::new();
    let empty: [String; 0] = [];
    let body = edit_view::render(&edit_view::Edit {
        id,
        url: &webhook_path(id),
        authenticity_token: Some(&web.csrf_token()),
        fields: &fields(
            &locale,
            Some(submitted),
            &disabled,
            &messages,
            &none,
            &empty,
        ),
    });
    let title = edit_view::page_title(&locale);

    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: &title,
            heading: None,
            heading_actions: None,
            body: &body,
            current_path: WEBHOOKS_PATH.to_owned(),
        },
    )
    .await
}
