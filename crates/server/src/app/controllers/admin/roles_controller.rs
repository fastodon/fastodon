use axum::extract::{ConnectInfo, Path, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};

use crate::app::controllers::admin::base_controller::current_user;
use crate::app::controllers::admin::base_controller::{actor, authorize};
use crate::app::controllers::admin::base_controller::{
    begin_page, finish_error, finish_html, finish_page, finish_redirect, finish_response, FORBIDDEN,
};
use crate::app::controllers::application_controller::Web;
use crate::app::controllers::concerns::accountable_concern::log_action;
use crate::app::views::admin::roles::form::{self as form_view, Fields, CATEGORIES};
use crate::app::views::admin::roles::role::{self as item_view, Role as RoleItem};
use crate::app::views::admin::roles::{edit as edit_view, index as index_view, new as new_view};
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::page;
use crate::app::views::shared::error_messages;
use crate::app::views::views_i18n::t;
use crate::error::{AppError, AppResult};
use crate::models::admin_action_log::LogTarget;
use crate::models::user_role::{NewUserRole, UserRole, UserRoleChanges, UserRoleRow};
use crate::vendor::action_controller::Parameters;
use crate::AppState;

pub const ROLES_PATH: &str = "/admin/roles";

pub const NEW_ROLE_PATH: &str = "/admin/roles/new";

pub fn role_path(id: i64) -> String {
    format!("/admin/roles/{id}")
}

pub fn edit_role_path(id: i64) -> String {
    format!("/admin/roles/{id}/edit")
}

pub fn accounts_by_role_path(id: i64) -> String {
    crate::config::routes::with_query("/admin/accounts", &[("role_ids", Some(id.to_string()))])
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/admin/roles", get(index).post(create))
        .route("/admin/roles/new", get(new))
        .route("/admin/roles/{id}/edit", get(edit))
        .route(
            "/admin/roles/{id}",
            axum::routing::patch(update).put(update).delete(destroy),
        )
}

fn current_role(web: &Web) -> AppResult<UserRole> {
    Ok(current_user(web)?.role.clone())
}

fn current_account_id(web: &Web) -> AppResult<i64> {
    Ok(current_user(web)?.user.account_id)
}

fn authorize_record(
    web: &Web,
    record: &UserRole,
    allowed: impl Fn(&crate::policies::Actor<'_>, &UserRole) -> bool,
) -> AppResult<()> {
    if allowed(&actor(web)?, record) {
        Ok(())
    } else {
        Err(AppError::Forbidden(FORBIDDEN.to_owned()))
    }
}

fn all_privileges() -> Vec<&'static str> {
    CATEGORIES
        .iter()
        .flat_map(|(_, permissions)| permissions.iter().copied())
        .collect()
}

fn disabled_permissions(role: &UserRole, everyone_permissions: i64) -> Vec<String> {
    let computed = role.computed_permissions(everyone_permissions);
    all_privileges()
        .into_iter()
        .filter(|privilege| {
            crate::models::user_role::Privilege::from_name(privilege)
                .is_none_or(|value| value.bit() & computed == 0)
        })
        .map(str::to_owned)
        .collect()
}

/// The form object: `UserRole.new` (column defaults) or the stored role, with
/// `resource_params` assigned over it. Only submitted keys change, as in
/// `UserRole.new(resource_params)` and `@role.update(resource_params)`.
#[derive(Debug, Clone)]
struct Submitted {
    name: String,
    color: String,
    highlighted: bool,
    position: String,
    require_2fa: bool,
    collection_limit: String,
    permissions_as_keys: Vec<String>,
    assigned: Vec<&'static str>,
}

impl Submitted {
    /// `UserRole.new`: the `user_roles` column defaults.
    fn blank() -> Self {
        Self {
            name: String::new(),
            color: String::new(),
            highlighted: false,
            position: "0".to_owned(),
            require_2fa: false,
            collection_limit: "10".to_owned(),
            permissions_as_keys: Vec::new(),
            assigned: Vec::new(),
        }
    }

    /// `params.expect(user_role: [...])` assigned over `self`.
    fn assign(mut self, params: &Parameters) -> AppResult<Self> {
        params.require("user_role")?;
        let field = |name: &str| {
            params
                .dig(&["user_role", name])
                .and_then(crate::vendor::action_controller::to_param_string)
        };
        if let Some(value) = field("name") {
            self.name = value;
            self.assigned.push("name");
        }
        if let Some(value) = field("color") {
            self.color = value;
            self.assigned.push("color");
        }
        if let Some(value) = field("highlighted") {
            self.highlighted = crate::vendor::active_model::truthy(Some(&value));
            self.assigned.push("highlighted");
        }
        if let Some(value) = field("position") {
            self.position = value;
            self.assigned.push("position");
        }
        if let Some(value) = field("require_2fa") {
            self.require_2fa = crate::vendor::active_model::truthy(Some(&value));
            self.assigned.push("require_2fa");
        }
        if let Some(value) = field("collection_limit") {
            self.collection_limit = value;
            self.assigned.push("collection_limit");
        }
        if let Some(serde_json::Value::Array(items)) =
            params.dig(&["user_role", "permissions_as_keys"])
        {
            self.permissions_as_keys = items
                .iter()
                .filter_map(crate::vendor::action_controller::to_param_string)
                .collect();
            self.assigned.push("permissions_as_keys");
        }
        Ok(self)
    }

    fn was_assigned(&self, key: &str) -> bool {
        self.assigned.contains(&key)
    }

    fn from_record(record: &UserRoleRow) -> Self {
        Self {
            name: record.name.clone(),
            color: record.color.clone(),
            highlighted: record.highlighted,
            position: record.position.to_string(),
            require_2fa: record.require_2fa,
            collection_limit: record.collection_limit.to_string(),
            permissions_as_keys: record
                .as_role()
                .permissions_as_keys()
                .into_iter()
                .map(str::to_owned)
                .collect(),
            assigned: Vec::new(),
        }
    }

    fn permissions(&self) -> i64 {
        let mut role = UserRole::default();
        role.set_permissions_as_keys(&self.permissions_as_keys);
        role.permissions
    }

    fn position_value(&self) -> i32 {
        crate::vendor::ruby_coerce::to_i(&self.position) as i32
    }

    fn collection_limit_value(&self) -> i32 {
        crate::vendor::ruby_coerce::to_i(&self.collection_limit) as i32
    }

    fn as_new(&self) -> NewUserRole {
        NewUserRole {
            name: self.name.clone(),
            permissions: self.permissions(),
            position: self.position_value(),
            highlighted: self.highlighted,
            color: self.color.clone(),
            collection_limit: self.collection_limit_value(),
            require_2fa: self.require_2fa,
        }
    }

    fn as_changes(&self) -> UserRoleChanges {
        UserRoleChanges {
            name: self.was_assigned("name").then(|| self.name.clone()),
            permissions: self
                .was_assigned("permissions_as_keys")
                .then(|| self.permissions()),
            position: self.was_assigned("position").then(|| self.position_value()),
            highlighted: self.was_assigned("highlighted").then_some(self.highlighted),
            color: self.was_assigned("color").then(|| self.color.clone()),
            collection_limit: self
                .was_assigned("collection_limit")
                .then(|| self.collection_limit_value()),
            require_2fa: self.was_assigned("require_2fa").then_some(self.require_2fa),
        }
    }
}

async fn load(
    state: &AppState,
    web: &mut Web,
    id: i64,
) -> Result<UserRoleRow, crate::app::controllers::application_controller::Halted> {
    match UserRoleRow::find(state.reading(), id).await {
        Ok(record) => Ok(record),
        Err(error) => Err(finish_error(web, error).into()),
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
        authorize(&web, crate::policies::user_role::index)?;
        render_index(&state, &mut web).await
    }
    .await;
    finish_page(&mut web, result)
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
        authorize(&web, crate::policies::user_role::create)?;
        render_new(&state, &mut web, &Submitted::blank(), &[]).await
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
        authorize_record(&web, &record.as_role(), crate::policies::user_role::update)?;
        let submitted = Submitted::from_record(&record);
        let rendered = render_edit(&state, &mut web, &record, &submitted, &[]).await?;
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
        authorize(&web, crate::policies::user_role::create)?;
        let params = Parameters::from_request(request).await?;
        let account_id = current_account_id(&web)?;
        let acting = current_role(&web)?;
        let submitted = Submitted::blank().assign(&params)?;

        let errors =
            UserRoleRow::create_errors(state.reading(), &submitted.as_new(), Some(&acting)).await?;
        if !errors.is_empty() {
            let rendered = render_new(&state, &mut web, &submitted, &errors).await;
            return Ok(finish_page(&mut web, rendered));
        }
        Ok(
            match UserRoleRow::create(state.writing(), submitted.as_new(), Some(&acting)).await {
                Ok(record) => {
                    let target = LogTarget {
                        target_type: Some("UserRole".to_owned()),
                        target_id: Some(record.id),
                        human_identifier: Some(record.name.clone()),
                        route_param: None,
                        permalink: None,
                    };
                    log_action(state.writing(), account_id, "create", target).await?;
                    finish_redirect(&mut web, ROLES_PATH)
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
        let record = match load(&state, &mut web, id).await {
            Ok(record) => record,
            Err(response) => return Ok(response.into_response()),
        };
        authorize_record(&web, &record.as_role(), crate::policies::user_role::update)?;
        let account_id = current_account_id(&web)?;
        let acting = current_role(&web)?;
        let submitted = Submitted::from_record(&record).assign(&params)?;

        let errors = record
            .update_errors(state.reading(), &submitted.as_changes(), Some(&acting))
            .await?;
        if !errors.is_empty() {
            let rendered = render_edit(&state, &mut web, &record, &submitted, &errors).await;
            return Ok(finish_page(&mut web, rendered));
        }
        Ok(
            match record
                .update(state.writing(), submitted.as_changes(), Some(&acting))
                .await
            {
                Ok(updated) => {
                    let target = LogTarget {
                        target_type: Some("UserRole".to_owned()),
                        target_id: Some(updated.id),
                        human_identifier: Some(updated.name.clone()),
                        route_param: None,
                        permalink: None,
                    };
                    log_action(state.writing(), account_id, "update", target).await?;
                    finish_redirect(&mut web, ROLES_PATH)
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
        let record = match load(&state, &mut web, id).await {
            Ok(record) => record,
            Err(response) => return Ok(response.into_response()),
        };
        authorize_record(&web, &record.as_role(), crate::policies::user_role::destroy)?;
        let account_id = current_account_id(&web)?;
        record.destroy(state.writing()).await?;
        let target = LogTarget {
            target_type: Some("UserRole".to_owned()),
            target_id: Some(record.id),
            human_identifier: Some(record.name.clone()),
            route_param: None,
            permalink: None,
        };
        log_action(state.writing(), account_id, "destroy", target).await?;
        Ok(finish_redirect(&mut web, ROLES_PATH))
    }
    .await;
    finish_response(&mut web, result)
}

async fn render_index(state: &AppState, web: &mut Web) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let can_create = crate::policies::user_role::create(&actor(web)?);

    let records = UserRoleRow::ordered(state.reading()).await?;

    let mut everyone_items = Vec::new();
    let mut items = Vec::new();
    for record in &records {
        let role = record.as_role();
        let can_update = crate::policies::user_role::update(&actor(web)?, &role);
        let user_count = record.user_count(state.reading()).await?;
        let privilege_labels: Vec<String> = role
            .permissions_as_keys()
            .into_iter()
            .map(|privilege| t(&locale, &format!("admin.roles.privileges.{privilege}")).to_owned())
            .collect();
        let edit_link = if can_update {
            crate::app::helpers::admin_helpers::filter_helper::table_link_to(
                &state.web.assets,
                "edit",
                t(&locale, "admin.accounts.edit"),
                &edit_role_path(record.id),
                &[],
            )
        } else {
            String::new()
        };

        let rendered = item_view::render(&RoleItem {
            locale: &locale,
            everyone: role.is_everyone(),
            name: &record.name,
            assets: &state.web.assets,
            require_2fa: record.require_2fa,
            user_count,
            accounts_path: &accounts_by_role_path(record.id),
            privilege_labels: &privilege_labels,
            edit_path: &edit_role_path(record.id),
            can_update,
            edit_link: &edit_link,
        });

        if role.is_everyone() {
            everyone_items.push(rendered);
        } else {
            items.push(rendered);
        }
    }

    let body = index_view::render(&index_view::Index {
        locale: &locale,
        everyone_items: &everyone_items,
        items: &items,
    });
    let title = index_view::page_title(&locale);
    let actions = index_view::heading_actions(&locale, can_create, NEW_ROLE_PATH);

    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: &title,
            heading: None,
            heading_actions: Some(&actions),
            body: &body,
            current_path: ROLES_PATH.to_owned(),
        },
    )
    .await
}

fn build_fields<'a>(
    locale: &'a str,
    submitted: &'a Submitted,
    role: Option<&UserRole>,
    acting: &UserRole,
    disabled: &'a [String],
    messages: &'a str,
) -> Fields<'a> {
    Fields {
        locale,
        everyone: role.is_some_and(UserRole::is_everyone),
        editing_own_role: role.is_some_and(|role| acting.id.is_some() && acting.id == role.id),
        current_is_administrator: acting.administrator(),
        max_position: acting.position - 1,
        name: Some(submitted.name.as_str()),
        position: Some(submitted.position.as_str()),
        color: Some(submitted.color.as_str()),
        collection_limit: Some(submitted.collection_limit.as_str()),
        highlighted: submitted.highlighted,
        require_2fa: submitted.require_2fa,
        permissions: &submitted.permissions_as_keys,
        disabled_permissions: disabled,
        error_messages: messages,
        errors: &no_errors,
    }
}

fn no_errors(_: &str) -> Vec<String> {
    Vec::new()
}

async fn render_new(
    state: &AppState,
    web: &mut Web,
    submitted: &Submitted,
    errors: &[String],
) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let acting = current_role(web)?;
    let everyone = UserRoleRow::everyone(state.reading()).await?;
    let disabled = disabled_permissions(&acting, everyone.permissions);
    let messages = error_messages::render(&locale, errors.len(), errors);
    let token = web.csrf_token();
    let body = new_view::render(&new_view::New {
        url: ROLES_PATH,
        authenticity_token: Some(&token),
        fields: &build_fields(&locale, submitted, None, &acting, &disabled, &messages),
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
            current_path: ROLES_PATH.to_owned(),
        },
    )
    .await
}

async fn render_edit(
    state: &AppState,
    web: &mut Web,
    record: &UserRoleRow,
    submitted: &Submitted,
    errors: &[String],
) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let acting = current_role(web)?;
    let role = record.as_role();
    let everyone_row = UserRoleRow::everyone(state.reading()).await?;
    let disabled = disabled_permissions(&acting, everyone_row.permissions);
    let messages = error_messages::render(&locale, errors.len(), errors);
    let token = web.csrf_token();
    let body = edit_view::render(&edit_view::Edit {
        id: record.id,
        url: &role_path(record.id),
        authenticity_token: Some(&token),
        fields: &build_fields(
            &locale,
            submitted,
            Some(&role),
            &acting,
            &disabled,
            &messages,
        ),
    });
    let title = edit_view::page_title(&locale, role.is_everyone(), &record.name);
    let can_destroy = crate::policies::user_role::destroy(&actor(web)?, &role);
    let actions = edit_view::heading_actions(&locale, can_destroy, &role_path(record.id));

    admin_page::render(
        state,
        web,
        &locale,
        &AdminPage {
            page_title: &title,
            heading: None,
            heading_actions: Some(&actions),
            body: &body,
            current_path: ROLES_PATH.to_owned(),
        },
    )
    .await
}

pub fn privilege_label(locale: &str, privilege: &str) -> String {
    form_view::privilege_label(locale, privilege)
}
