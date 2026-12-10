use crate::vendor::ruby_string::is_blank;
use axum::extract::{ConnectInfo, OriginalUri, Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};

use crate::app::controllers::admin::base_controller::authorize;
use crate::app::controllers::admin::base_controller::{
    apply_response_headers, begin_page, finish_page, finish_redirect, finish_response,
};
use crate::app::controllers::application_controller::Web;
use crate::app::views::admin::fasp::providers::edit::{self as edit_view, Capability as EditItem};
use crate::app::views::admin::fasp::providers::{index as index_view, provider as item_view};
use crate::app::views::admin::fasp::shared;
use crate::app::views::admin::fasp::OBJECT_NAME;
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::page;
use crate::app::views::views_i18n::t;
use crate::error::{AppError, AppResult};
use crate::models::fasp::capability::{self, Capability, Remote, Values};
use crate::models::fasp::provider::{self, Provider};
use crate::vendor::action_controller::{parameter_missing, Parameters};
use crate::AppState;
use serde_json::{Map, Value};

pub const PROVIDERS_PATH: &str = "/admin/fasp/providers";

pub fn provider_path(id: i64) -> String {
    format!("/admin/fasp/providers/{id}")
}

pub fn edit_provider_path(id: i64) -> String {
    format!("/admin/fasp/providers/{id}/edit")
}

pub fn new_registration_path(id: i64) -> String {
    format!("/admin/fasp/providers/{id}/registration/new")
}

pub fn debug_calls_path(id: i64) -> String {
    format!("/admin/fasp/providers/{id}/debug_calls")
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/admin/fasp/providers", get(index))
        .route(
            "/admin/fasp/providers/{id}",
            get(show).patch(update).put(update).delete(destroy),
        )
        .route("/admin/fasp/providers/{id}/edit", get(edit))
}

pub(super) fn links(state: &AppState, locale: &str, current_path: &str) -> String {
    shared::render(&shared::Links {
        locale,
        current_path,
        assets: &state.web.assets,
    })
}

pub async fn index(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        authorize(&web, crate::policies::fasp_provider::index)?;
        render_index(&state, &mut web).await
    }
    .await;
    finish_page(&mut web, result)
}

pub async fn show(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    OriginalUri(uri): OriginalUri,
    Path(id): Path<String>,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let id = id.parse::<i64>().map_err(|_| AppError::NotFound)?;
        Provider::find(state.reading(), id).await?;
        authorize(&web, crate::policies::fasp_provider::show)?;
        // There is no `show` template: `default_render` raises `MissingExactTemplate` (an
        // `UnknownFormat`, answered 406) for an interactive browser request, and otherwise
        // renders `head :no_content`.
        let negotiation = crate::support::action_dispatch::mime::Negotiation::from_headers(
            &headers,
            uri.path(),
            None,
        );
        let html = crate::support::action_dispatch::mime::formats(&negotiation)
            .first()
            .is_some_and(|format| format.symbol.as_deref() == Some("html"));
        if html && !negotiation.xhr {
            return Err(AppError::NotAcceptable);
        }
        let mut response = StatusCode::NO_CONTENT.into_response();
        apply_response_headers(response.headers_mut());
        Ok(response)
    }
    .await;
    finish_response(&mut web, result)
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
        let provider = Provider::find(state.reading(), id).await?;
        authorize(&web, crate::policies::fasp_provider::update)?;
        let capabilities = Capability::for_provider(state.reading(), provider.id).await?;
        let listed: Vec<Listed> = capabilities
            .iter()
            .map(|capability| Listed {
                id: Some(capability.id),
                values: capability.values(),
            })
            .collect();
        render_edit(&state, &mut web, &listed).await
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
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let params = Parameters::from_request(request).await?;
        let id = id.parse::<i64>().map_err(|_| AppError::NotFound)?;
        let provider = Provider::find(state.reading(), id).await?;
        authorize(&web, crate::policies::fasp_provider::update)?;

        let attributes = provider_params(&params)?;
        let existing = Capability::for_provider(state.reading(), provider.id).await?;
        let assigned = assign_capabilities(&existing, attributes)?;

        // `@provider.update(provider_params)`: the provider's own validations decide; the
        // capabilities' only one (`belongs_to`) holds for records built through it.
        let invalid = !provider::validate(
            Some(&provider.name),
            Some(&provider.base_url),
            Some(&provider.provider_public_key_pem),
            Some(&provider.remote_identifier),
        )
        .is_empty();
        if invalid {
            // `render :edit` lists the loaded capabilities as assigned, then the new ones.
            let mut listed: Vec<Listed> = existing
                .iter()
                .map(|capability| Listed {
                    id: Some(capability.id),
                    values: assigned
                        .iter()
                        .find(|(record, _)| record.is_some_and(|record| record.id == capability.id))
                        .map_or_else(|| capability.values(), |(_, values)| values.clone()),
                })
                .collect();
            listed.extend(assigned.iter().filter(|(record, _)| record.is_none()).map(
                |(_, values)| Listed {
                    id: None,
                    values: values.clone(),
                },
            ));
            let rendered = render_edit(&state, &mut web, &listed).await;
            return Ok(finish_page(&mut web, rendered));
        }

        let mut redis = state.redis.clone();
        let mut remote = Remote {
            pool: state.writing(),
            redis: &mut redis,
            environment: &state.runtime.environment,
            now: chrono::Utc::now(),
        };
        let mut tx = state.writing().begin().await?;
        for (record, values) in &assigned {
            match record {
                Some(record) => {
                    record.save(&mut tx, &mut remote, &provider, values).await?;
                }
                None => {
                    capability::insert(&mut tx, provider.id, values, remote.now).await?;
                }
            }
        }
        tx.commit().await?;
        Ok(finish_redirect(&mut web, PROVIDERS_PATH))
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
        let provider = Provider::find(state.reading(), id).await?;
        authorize(&web, crate::policies::fasp_provider::destroy)?;
        provider.destroy(state.writing()).await?;
        Ok(finish_redirect(&mut web, PROVIDERS_PATH))
    }
    .await;
    finish_response(&mut web, result)
}

/// `params.expect(fasp_provider: [fasp_capabilities_attributes: {}])`: only a Hash is
/// permitted there, and without it `fasp_provider` is blank.
fn provider_params(params: &Parameters) -> AppResult<&Map<String, Value>> {
    match params
        .get(OBJECT_NAME)
        .and_then(|provider| provider.get("fasp_capabilities_attributes"))
    {
        Some(Value::Object(attributes)) => Ok(attributes),
        _ => Err(parameter_missing(OBJECT_NAME)),
    }
}

/// `accepts_nested_attributes_for :fasp_capabilities`: each entry updates the provider's
/// capability with its `id`, or builds a new one without; an unknown `id` is not found.
/// Returns the records touched, in order, with their attributes as assigned.
fn assign_capabilities<'a>(
    existing: &'a [Capability],
    attributes: &Map<String, Value>,
) -> AppResult<Vec<(Option<&'a Capability>, Values)>> {
    // A Hash with an "id" key is one record's attributes; otherwise its values are records.
    let whole = Value::Object(attributes.clone());
    let collection: Vec<&Value> = if attributes.contains_key("id") {
        vec![&whole]
    } else {
        attributes.values().collect()
    };

    let mut assigned: Vec<(Option<&'a Capability>, Values)> = Vec::new();
    for entry in collection {
        let Value::Object(entry) = entry else {
            return Err(AppError::Internal(
                "undefined method 'with_indifferent_access'".to_owned(),
            ));
        };
        let id = entry.get("id");
        if id.is_none_or(crate::app::helpers::json_ld_helper::blank) {
            let mut values = Values::new_record();
            assign_attributes(&mut values, entry)?;
            assigned.push((None, values));
            continue;
        }
        let wanted = id.and_then(crate::vendor::action_controller::to_param_string);
        let Some(record) = existing
            .iter()
            .find(|record| wanted.as_deref() == Some(record.id.to_string().as_str()))
        else {
            // `raise_nested_attributes_record_not_found!`
            return Err(AppError::NotFound);
        };
        // A record named twice is assigned twice, as the association's target holds it once.
        let index = assigned
            .iter()
            .position(|(touched, _)| touched.is_some_and(|touched| touched.id == record.id));
        let mut values = index.map_or_else(|| record.values(), |index| assigned[index].1.clone());
        assign_attributes(&mut values, entry)?;
        match index {
            Some(index) => assigned[index].1 = values,
            None => assigned.push((Some(record), values)),
        }
    }
    Ok(assigned)
}

/// `assign_attributes(attributes.except('id', '_destroy'))` on a capability.
fn assign_attributes(values: &mut Values, entry: &Map<String, Value>) -> AppResult<()> {
    for (key, value) in entry {
        match key.as_str() {
            "id" | "_destroy" => {}
            "enabled" => values.enabled = crate::vendor::active_model::cast_json(value),
            "name" => values.name = crate::vendor::active_model::cast_string_json(value),
            "version" => values.version = crate::vendor::active_model::cast_string_json(value),
            // Deviation: the foreign key and the timestamps are assignable upstream too; here
            // they are refused as unknown attributes are.
            other => {
                return Err(AppError::Internal(format!(
                    "unknown attribute '{other}' for Fasp::Capability."
                )))
            }
        }
    }
    Ok(())
}

async fn render_index(state: &AppState, web: &mut Web) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let providers = Provider::ordered(state.reading()).await?;
    let confirm = t(&locale, "admin.accounts.are_you_sure");

    let link = |icon: &str, key: &str, path: &str, extra: &[(&str, &str)]| {
        crate::app::helpers::admin_helpers::filter_helper::table_link_to(
            &state.web.assets,
            icon,
            t(&locale, &format!("admin.fasp.providers.{key}")),
            path,
            extra,
        )
    };

    let mut items = Vec::new();
    for provider in &providers {
        let mut links = Vec::new();
        if provider.confirmed {
            links.push(link("edit", "edit", &edit_provider_path(provider.id), &[]));
        } else {
            links.push(link(
                "check",
                "finish_registration",
                &new_registration_path(provider.id),
                &[],
            ));
        }
        if let Some(sign_in_url) = provider
            .sign_in_url
            .as_deref()
            .filter(|value| !is_blank(value))
        {
            links.push(link(
                "open_in_new",
                "sign_in",
                sign_in_url,
                &[("target", "_blank")],
            ));
        }
        if provider
            .is_capability_enabled(state.reading(), "callback")
            .await?
        {
            links.push(link(
                "repeat",
                "callback",
                &debug_calls_path(provider.id),
                &[("data-method", "post")],
            ));
        }
        links.push(link(
            "close",
            "delete",
            &provider_path(provider.id),
            &[("method", "delete"), ("data-confirm", confirm)],
        ));

        let status = if provider.confirmed {
            t(&locale, "admin.fasp.providers.active")
        } else {
            t(&locale, "admin.fasp.providers.registration_requested")
        };

        items.push(item_view::render(&item_view::Provider {
            name: &provider.name,
            base_url: &provider.base_url,
            status,
            links: &links,
        }));
    }

    let body = index_view::render(&index_view::Index {
        locale: &locale,
        items: &items,
    });
    let title = index_view::page_title(&locale);
    let heading = shared::heading(
        t(&locale, index_view::TITLE_KEY),
        &links(state, &locale, PROVIDERS_PATH),
    );

    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: &title,
            heading: Some(&heading),
            heading_actions: None,
            body: &body,
            current_path: PROVIDERS_PATH.to_owned(),
        },
    )
    .await
}

/// A capability as `edit` lists it: its id once persisted, and its attributes.
struct Listed {
    id: Option<i64>,
    values: Values,
}

async fn render_edit(
    state: &AppState,
    web: &mut Web,
    capabilities: &[Listed],
) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let items = capabilities
        .iter()
        .map(|capability| {
            // `admin_fasp_capability_activation_path(capability)` needs a persisted record.
            let id = capability.id.ok_or_else(|| {
                AppError::Internal(
                    "missing required key: [:capability_id] for \
                     admin_fasp_capability_activation_path"
                        .to_owned(),
                )
            })?;
            Ok(EditItem {
                id,
                name: capability.values.name.as_deref().unwrap_or_default(),
                enabled: capability.values.enabled == Some(true),
            })
        })
        .collect::<AppResult<Vec<_>>>()?;

    let body = edit_view::render(&edit_view::Edit {
        locale: &locale,
        assets: &state.web.assets,
        capabilities: &items,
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
            current_path: PROVIDERS_PATH.to_owned(),
        },
    )
    .await
}
