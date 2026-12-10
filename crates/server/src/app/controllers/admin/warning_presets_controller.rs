use axum::extract::{ConnectInfo, Path, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};

use crate::app::controllers::admin::base_controller::authorize;
use crate::app::controllers::admin::base_controller::current_user;
use crate::app::controllers::admin::base_controller::{
    begin_page, finish_error, finish_page, finish_redirect, finish_response,
};
use crate::app::controllers::application_controller::Web;
use crate::app::lib::validation_error_formatter::ToEntry;
use crate::app::views::admin::warning_presets::edit::{self as edit_view, Edit};
use crate::app::views::admin::warning_presets::form::{self as form_view, FormFields};
use crate::app::views::admin::warning_presets::index::{self as index_view, Index};
use crate::app::views::admin::warning_presets::warning_preset::{self as item_view, WarningPreset};
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::page;
use crate::app::views::shared::error_messages;
use crate::app::views::views_i18n::t;
use crate::error::{AppError, AppResult};
use crate::models::account_warning_preset::{
    AccountWarningPreset, Attributes, Error, Saved, DEFAULT_ACTION_CATEGORY,
};
use crate::vendor::action_controller::Parameters;
use crate::AppState;

pub const WARNING_PRESETS_PATH: &str = "/admin/warning_presets";

pub fn warning_preset_path(id: i64) -> String {
    format!("/admin/warning_presets/{id}")
}

pub fn edit_warning_preset_path(id: i64) -> String {
    format!("/admin/warning_presets/{id}/edit")
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/admin/warning_presets", get(index).post(create))
        .route("/admin/warning_presets/{id}/edit", get(edit))
        .route(
            "/admin/warning_presets/{id}",
            axum::routing::patch(update).put(update).delete(destroy),
        )
}

struct Fields {
    title: String,
    text: String,
    action_category: String,
}

impl Fields {
    /// `AccountWarningPreset.new`.
    fn blank() -> Self {
        Self {
            title: String::new(),
            text: String::new(),
            action_category: DEFAULT_ACTION_CATEGORY.to_owned(),
        }
    }

    /// `resource_params` assigned over `action_category`, which a form without the field
    /// leaves as it was.
    fn from_params(params: &Parameters, action_category: &str) -> Result<Self, AppError> {
        params.require("account_warning_preset")?;
        let field = |name: &str| {
            params
                .dig(&["account_warning_preset", name])
                .and_then(crate::vendor::action_controller::to_param_string)
        };
        Ok(Self {
            title: field("title").unwrap_or_default(),
            text: field("text").unwrap_or_default(),
            action_category: field("action_category").unwrap_or_else(|| action_category.to_owned()),
        })
    }

    fn attributes(&self) -> Attributes<'_> {
        Attributes {
            title: &self.title,
            text: &self.text,
            action_category: &self.action_category,
        }
    }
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
        authorize(&web, crate::policies::account_warning_preset::index)?;
        render_index(&state, &mut web, &Fields::blank(), &[]).await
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
        let record = AccountWarningPreset::find(state.reading(), id).await?;
        authorize(&web, crate::policies::account_warning_preset::update)?;
        let fields = Fields {
            title: record.title,
            text: record.text,
            action_category: record.action_category,
        };
        render_edit(&state, &mut web, id, &fields, &[]).await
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
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        authorize(&web, crate::policies::account_warning_preset::create)?;
        let params = Parameters::from_request(request).await?;
        let fields = Fields::from_params(&params, DEFAULT_ACTION_CATEGORY)?;
        Ok(
            match AccountWarningPreset::create(state.writing(), &fields.attributes()).await {
                Ok(Saved::Ok(_)) => finish_redirect(&mut web, WARNING_PRESETS_PATH),
                Ok(Saved::Invalid(errors)) => {
                    let rendered = render_index(&state, &mut web, &fields, &errors).await;
                    finish_page(&mut web, rendered)
                }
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
        let record = AccountWarningPreset::find(state.reading(), id).await?;
        authorize(&web, crate::policies::account_warning_preset::update)?;
        let fields = Fields::from_params(&params, &record.action_category)?;
        Ok(
            match AccountWarningPreset::update(state.writing(), id, &fields.attributes()).await {
                Ok(Saved::Ok(_)) => finish_redirect(&mut web, WARNING_PRESETS_PATH),
                Ok(Saved::Invalid(errors)) => {
                    let rendered = render_edit(&state, &mut web, id, &fields, &errors).await;
                    finish_page(&mut web, rendered)
                }
                Err(error) => finish_error(&mut web, error),
            },
        )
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
        AccountWarningPreset::find(state.reading(), id).await?;
        authorize(&web, crate::policies::account_warning_preset::destroy)?;
        AccountWarningPreset::destroy(state.writing(), id).await?;
        Ok(finish_redirect(&mut web, WARNING_PRESETS_PATH))
    }
    .await;
    finish_response(&mut web, result)
}

fn field_errors(errors: &[Error], attribute: &str) -> Vec<String> {
    errors
        .iter()
        .filter(|error| error.attribute() == attribute)
        .map(|error| error.attribute_message().to_owned())
        .collect()
}

fn fields_html(locale: &str, fields: &Fields, errors: &[Error]) -> String {
    form_view::render(&FormFields {
        locale,
        title: Some(&fields.title),
        text: Some(&fields.text),
        action_category: &fields.action_category,
        title_errors: &field_errors(errors, "title"),
        text_errors: &field_errors(errors, "text"),
        action_category_errors: &field_errors(errors, "action_category"),
    })
}

async fn render_index(
    state: &AppState,
    web: &mut Web,
    fields: &Fields,
    errors: &[Error],
) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let current = current_user(web)?.clone();
    let actor = current.actor();
    let can_create = crate::policies::account_warning_preset::create(&actor);
    let can_destroy = crate::policies::account_warning_preset::destroy(&actor);

    let presets = AccountWarningPreset::alphabetic(state.reading()).await?;

    let items: Vec<String> = presets
        .iter()
        .map(|preset| {
            let delete_link = if can_destroy {
                crate::app::helpers::admin_helpers::filter_helper::table_link_to(
                    &state.web.assets,
                    "delete",
                    t(&locale, "admin.warning_presets.delete"),
                    &warning_preset_path(preset.id),
                    &[
                        ("method", "delete"),
                        ("data-confirm", t(&locale, "admin.accounts.are_you_sure")),
                    ],
                )
            } else {
                String::new()
            };
            item_view::render(&WarningPreset {
                locale: &locale,
                title: &preset.title,
                text: &preset.text,
                action_category: &preset.action_category,
                edit_path: &edit_warning_preset_path(preset.id),
                delete_link: &delete_link,
            })
        })
        .collect();

    let token = web.csrf_token();
    let messages = error_messages::render(&locale, errors.len(), &[]);
    let body = index_view::render(&Index {
        locale: &locale,
        url: WARNING_PRESETS_PATH,
        authenticity_token: Some(&token),
        can_create,
        error_messages: &messages,
        fields: &fields_html(&locale, fields, errors),
        items: &items,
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
            current_path: WARNING_PRESETS_PATH.to_owned(),
        },
    )
    .await
}

async fn render_edit(
    state: &AppState,
    web: &mut Web,
    id: i64,
    fields: &Fields,
    errors: &[Error],
) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let token = web.csrf_token();
    let messages = error_messages::render(&locale, errors.len(), &[]);
    let body = edit_view::render(&Edit {
        locale: &locale,
        url: &warning_preset_path(id),
        authenticity_token: Some(&token),
        persisted_id: id,
        error_messages: &messages,
        fields: &fields_html(&locale, fields, errors),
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
            current_path: WARNING_PRESETS_PATH.to_owned(),
        },
    )
    .await
}
