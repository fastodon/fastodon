use crate::vendor::ruby_string::is_blank;
use std::collections::HashMap;

use axum::extract::{ConnectInfo, Path, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Router};

use crate::app::controllers::admin::base_controller::authorize;
use crate::app::controllers::admin::base_controller::current_user;
use crate::app::controllers::admin::base_controller::{
    begin_page, finish_error, finish_page, finish_redirect, finish_response, FORBIDDEN,
};
use crate::app::controllers::application_controller::Web;
use crate::app::views::admin::invites::index::{self as index_view, Index};
use crate::app::views::admin::invites::invite::{self as item_view, Invite as InviteItem, Status};
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::invites::form::{self as form_view, FormFields};
use crate::app::views::invites::DOM_CLASS;
use crate::app::views::page;
use crate::app::views::shared::error_messages;
use crate::app::views::views_i18n::t;
use crate::error::{AppError, AppResult};
use crate::models::invite::Invite;
use crate::vendor::action_controller::Parameters;
use crate::vendor::simple_form::{self, Form, Record};
use crate::AppState;

pub const INVITES_PATH: &str = "/admin/invites";

pub const DEACTIVATE_ALL_PATH: &str = "/admin/invites/deactivate_all";

pub const PER_PAGE: i64 = 40;

#[derive(sqlx::FromRow)]
struct InviteRow {
    id: i64,
    user_id: i64,
    code: String,
    max_uses: Option<i32>,
    uses: i32,
    expires_at: Option<chrono::NaiveDateTime>,
    account_id: i64,
}

pub fn invite_path(id: i64) -> String {
    format!("/admin/invites/{id}")
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/admin/invites", get(index).post(create))
        .route("/admin/invites/deactivate_all", post(deactivate_all))
        .route("/admin/invites/{id}", axum::routing::delete(destroy))
}

struct Fields {
    max_uses: Option<i64>,
    expires_in: Option<i64>,
    autofollow: bool,
}

impl Fields {
    fn blank() -> Self {
        Self {
            max_uses: None,
            expires_in: None,
            autofollow: false,
        }
    }

    fn from_params(params: &Parameters) -> Result<Self, AppError> {
        params.require("invite")?;
        let field = |name: &str| {
            params
                .dig(&["invite", name])
                .and_then(crate::vendor::action_controller::to_param_string)
                .filter(|value| !is_blank(value))
        };
        Ok(Self {
            max_uses: field("max_uses").map(|value| crate::vendor::ruby_coerce::to_i(&value)),
            expires_in: field("expires_in").map(|value| crate::vendor::ruby_coerce::to_i(&value)),
            autofollow: crate::vendor::active_model::truthy(field("autofollow").as_deref()),
        })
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
        authorize(&web, crate::policies::invite::index)?;
        let query = crate::vendor::action_controller::Parameters::query_strings(raw.as_deref())?;
        render_index(&state, &mut web, &query, &Fields::blank(), &[]).await
    }
    .await;
    finish_page(&mut web, result)
}

pub async fn create(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    axum::extract::RawQuery(raw): axum::extract::RawQuery,
    request: axum::extract::Request,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        authorize(&web, crate::policies::invite::create)?;
        let query = crate::vendor::action_controller::Parameters::query_strings(raw.as_deref())?;
        let params = Parameters::from_request(request).await?;
        let current = current_user(&web)?.clone();
        let fields = Fields::from_params(&params)?;
        Ok(
            match Invite::create(
                state.writing(),
                current.user.id,
                fields.autofollow,
                None,
                fields.max_uses.map(|value| value as i32),
                fields.expires_in,
            )
            .await
            {
                Ok(_) => finish_redirect(&mut web, INVITES_PATH),
                Err(AppError::Validation(message)) => {
                    let errors = vec![message];
                    let rendered = render_index(&state, &mut web, &query, &fields, &errors).await;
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
        let record =
            match sqlx::query_as::<_, (i64, i64)>("SELECT id, user_id FROM invites WHERE id = $1")
                .bind(id)
                .fetch_optional(state.writing())
                .await?
            {
                Some(record) => record,
                None => return Err(AppError::NotFound),
            };

        let allowed = web.current.as_ref().is_some_and(|current| {
            crate::policies::invite::destroy(
                &current.actor(),
                &crate::policies::Record {
                    user_id: Some(record.1),
                    ..crate::policies::Record::default()
                },
            )
        });
        if !allowed {
            return Err(AppError::Forbidden(FORBIDDEN.to_owned()));
        }

        if let Err(error) = sqlx::query(
            "UPDATE invites SET expires_at = (now() AT TIME ZONE 'UTC'), \
             updated_at = (now() AT TIME ZONE 'UTC') WHERE id = $1",
        )
        .bind(id)
        .execute(state.writing())
        .await
        {
            return Err(AppError::Db(error));
        }
        Ok(finish_redirect(&mut web, INVITES_PATH))
    }
    .await;
    finish_response(&mut web, result)
}

pub async fn deactivate_all(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        authorize(&web, crate::policies::invite::deactivate_all)?;
        if let Err(error) = sqlx::query(
            "UPDATE invites SET expires_at = (now() AT TIME ZONE 'UTC'), \
             updated_at = (now() AT TIME ZONE 'UTC') \
             WHERE expires_at IS NULL OR expires_at >= (now() AT TIME ZONE 'UTC')",
        )
        .execute(state.writing())
        .await
        {
            return Err(AppError::Db(error));
        }
        Ok(finish_redirect(&mut web, INVITES_PATH))
    }
    .await;
    finish_response(&mut web, result)
}

async fn render_index(
    state: &AppState,
    web: &mut Web,
    query: &HashMap<String, String>,
    fields: &Fields,
    errors: &[String],
) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let current = current_user(web)?.clone();
    let actor = current.actor();
    let can_create = crate::policies::invite::create(&actor);
    let can_deactivate_all = crate::policies::invite::deactivate_all(&actor);

    let params: Vec<(String, String)> = crate::models::record_filters::invite::KEYS
        .iter()
        .filter_map(|key| {
            query
                .get(*key)
                .map(|value| ((*key).to_owned(), value.clone()))
        })
        .collect();
    let ids = crate::models::record_filters::invite::execute(
        state.reading(),
        &params,
        chrono::Utc::now(),
    )
    .await
    .map_err(|error| match error {
        crate::models::record_filters::FilterExecutionError::Database(error) => AppError::Db(error),
        other => AppError::InvalidParameter(other.to_string()),
    })?;

    let page_number = crate::vendor::kaminari::page_number(query.get("page"));
    let total_pages = crate::vendor::kaminari::total_pages(ids.len() as i64, PER_PAGE);
    let offset = crate::vendor::kaminari::offset(page_number, PER_PAGE) as usize;

    let now = chrono::Utc::now().naive_utc();
    let hosts = state.hosts();
    let routes = crate::config::Routes::from_hosts(&hosts);

    let mut items = Vec::new();
    for id in ids.iter().skip(offset).take(PER_PAGE as usize) {
        let row: Option<InviteRow> = sqlx::query_as(
            "SELECT invites.id, invites.user_id, invites.code, invites.max_uses, invites.uses, \
                 invites.expires_at, users.account_id \
                 FROM invites JOIN users ON users.id = invites.user_id WHERE invites.id = $1",
        )
        .bind(id)
        .fetch_optional(state.reading())
        .await?;
        let Some(row) = row else { continue };
        let account = crate::models::account::find(state.reading(), row.account_id).await?;

        let expired = row.expires_at.is_some_and(|at| at < now);
        let exhausted = row.max_uses.is_some_and(|max| row.uses >= max);
        let status = if !expired && !exhausted {
            Status::Valid
        } else if expired {
            Status::Expired
        } else {
            Status::Invalid
        };

        let can_destroy = crate::policies::invite::destroy(
            &actor,
            &crate::policies::Record {
                user_id: Some(row.user_id),
                ..crate::policies::Record::default()
            },
        );
        let delete_link = if can_destroy && status == Status::Valid {
            crate::app::helpers::admin_helpers::filter_helper::table_link_to(
                &state.web.assets,
                "close",
                t(&locale, "invites.delete"),
                &invite_path(row.id),
                &[("method", "delete")],
            )
        } else {
            String::new()
        };

        let expires = row.expires_at.map(|at| {
            (
                crate::vendor::ruby_datetime::time_iso8601(at.and_utc().timestamp())
                    .unwrap_or_default(),
                crate::vendor::ruby_datetime::localized_datetime(at, &locale),
            )
        });

        let copy_input = crate::app::helpers::application_helper::copyable_input(&[(
            "value",
            &routes.public_invite_url(&row.code),
        )]);

        items.push(item_view::render(&InviteItem {
            locale: &locale,
            id: row.id,
            copy_input: &copy_input,
            username: &account.username,
            avatar_url: &account.avatar_original_url(&state.runtime.renderer.paperclip),
            uses: i64::from(row.uses),
            max_uses: row.max_uses.map(i64::from),
            assets: &state.web.assets,
            status,
            expires_at: expires
                .as_ref()
                .map(|(iso, formatted)| (iso.as_str(), formatted.as_str())),
            delete_link: &delete_link,
        }));
    }

    let current_params: crate::app::helpers::admin_helpers::filter_helper::Params = query
        .iter()
        .map(|(key, value)| {
            (
                key.clone(),
                Some(
                    crate::app::helpers::admin_helpers::filter_helper::ParamValue::One(
                        value.clone(),
                    ),
                ),
            )
        })
        .collect();
    let link = |label_key: &str, available: Option<&str>, expired: Option<&str>| {
        let more: crate::app::helpers::admin_helpers::filter_helper::Params = [
            (
                "available".to_owned(),
                available.map(|value| {
                    crate::app::helpers::admin_helpers::filter_helper::ParamValue::One(
                        value.to_owned(),
                    )
                }),
            ),
            (
                "expired".to_owned(),
                expired.map(|value| {
                    crate::app::helpers::admin_helpers::filter_helper::ParamValue::One(
                        value.to_owned(),
                    )
                }),
            ),
        ]
        .into_iter()
        .collect();
        crate::app::helpers::admin_helpers::filter_helper::filter_link_to(
            t(&locale, label_key),
            INVITES_PATH,
            &current_params,
            &more,
            None,
        )
    };
    let filter_links = vec![
        link("admin.invites.filter.all", None, None),
        link("admin.invites.filter.available", Some("1"), None),
        link("admin.invites.filter.expired", None, Some("1")),
    ];

    let token = web.csrf_token();
    let messages = error_messages::render(&locale, errors.len(), errors);
    let form_body = format!(
        "{}\n",
        form_view::render(&FormFields {
            locale: &locale,
            max_uses: fields.max_uses,
            expires_in: fields.expires_in,
            autofollow: fields.autofollow,
            error_messages: &messages,
        })
    );
    let form = if can_create {
        simple_form::form_for(
            &Form {
                record: Record::Model {
                    dom_class: DOM_CLASS,
                    persisted_id: None,
                },
                as_name: None,
                url: INVITES_PATH,
                html: Vec::new(),
                authenticity_token: Some(&token),
            },
            &form_body,
        )
    } else {
        String::new()
    };

    let pagination = page::paginate(state, &locale, page_number, total_pages, &|page| {
        let mut pairs: Vec<(&str, Option<String>)> = params
            .iter()
            .map(|(key, value)| (key.as_str(), Some(value.clone())))
            .collect();
        if page > 1 {
            pairs.push(("page", Some(page.to_string())));
        }
        crate::config::routes::with_query(INVITES_PATH, &pairs)
    });

    let deactivate_all_link = if can_deactivate_all {
        crate::vendor::action_view::link_to(
            Some(&crate::vendor::action_view::Content::text(t(
                &locale,
                "admin.invites.deactivate_all",
            ))),
            DEACTIVATE_ALL_PATH,
            &[
                (
                    "data-confirm".to_owned(),
                    crate::vendor::action_view::AttrValue::str(t(
                        &locale,
                        "admin.accounts.are_you_sure",
                    )),
                ),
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

    let body = index_view::render(&Index {
        locale: &locale,
        filter_links: &filter_links,
        prompt: can_create,
        form: &form,
        items: &items,
        pagination: &pagination,
        deactivate_all_link: &deactivate_all_link,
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
            current_path: INVITES_PATH.to_owned(),
        },
    )
    .await
}
