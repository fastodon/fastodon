use axum::extract::{ConnectInfo, Path, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};

use crate::app::controllers::admin::base_controller::{
    begin_page, finish_error, finish_page, finish_redirect, finish_response, FORBIDDEN,
};
use crate::app::controllers::application_controller::{halt, Web};
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::invites::form::{self as form_view, FormFields};
use crate::app::views::invites::index::{self as index_view, Index};
use crate::app::views::invites::invite::{self as item_view, Invite as InviteItem};
use crate::app::views::invites::DOM_CLASS;
use crate::app::views::page;
use crate::app::views::shared::error_messages;
use crate::app::views::views_i18n::t;
use crate::error::{AppError, AppResult};
use crate::models::invite::Invite;
use crate::vendor::action_controller::{parameter_missing, Parameters};
use crate::vendor::simple_form::{self, Form, Record};
use crate::AppState;

pub const INVITES_PATH: &str = "/invites";

pub fn invite_path(id: i64) -> String {
    format!("/invites/{id}")
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(INVITES_PATH, get(index).post(create))
        .route("/invites/{id}", axum::routing::delete(destroy))
}

struct Fields {
    max_uses: Option<i64>,
    expires_in: Option<i64>,
    autofollow: bool,
    comment: Option<String>,
}

impl Fields {
    fn blank() -> Self {
        Self {
            max_uses: None,
            expires_in: None,
            autofollow: false,
            comment: None,
        }
    }

    fn from_params(params: &Parameters) -> Result<Self, AppError> {
        if !params.require("invite")?.is_object() {
            return Err(parameter_missing("invite"));
        }
        let field = |name: &str| {
            params
                .dig(&["invite", name])
                .and_then(crate::vendor::action_controller::to_param_string)
        };
        let present = |name: &str| field(name).filter(|value| !value.is_empty());
        Ok(Self {
            max_uses: present("max_uses").map(|value| crate::vendor::ruby_coerce::to_i(&value)),
            expires_in: present("expires_in").map(|value| crate::vendor::ruby_coerce::to_i(&value)),
            autofollow: crate::vendor::active_model::truthy(field("autofollow").as_deref()),
            comment: field("comment"),
        })
    }
}

fn authorize_create(web: &Web) -> AppResult<()> {
    let current = web
        .current
        .as_ref()
        .ok_or_else(|| AppError::Internal("missing user".to_owned()))?;
    if crate::policies::invite::create(&current.actor()) {
        Ok(())
    } else {
        Err(AppError::Forbidden(FORBIDDEN.to_owned()))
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
        authorize_create(&web)?;
        render_index(&state, &mut web, &Fields::blank(), &[]).await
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
    let params = match Parameters::from_request(request).await {
        Ok(params) => params,
        Err(error) => return halt(&state, error, None),
    };
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        authorize_create(&web)?;
        let fields = Fields::from_params(&params)?;
        let Some(current) = web.current.clone() else {
            return Err(AppError::Internal("missing user".to_owned()));
        };
        Ok(
            match Invite::create(
                state.writing(),
                current.user.id,
                fields.autofollow,
                fields.comment.as_deref(),
                fields.max_uses.map(|value| value as i32),
                fields.expires_in,
            )
            .await
            {
                Ok(_) => finish_redirect(&mut web, INVITES_PATH),
                Err(AppError::Validation(message)) => {
                    let errors = vec![message];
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
        let Some(current) = web.current.clone() else {
            return Err(AppError::Internal("missing user".to_owned()));
        };
        let id = id.parse::<i64>().map_err(|_| AppError::NotFound)?;
        Ok(
            match Invite::expire_for_user(state.writing(), id, current.user.id).await? {
                true => finish_redirect(&mut web, INVITES_PATH),
                false => finish_error(&mut web, AppError::NotFound),
            },
        )
    }
    .await;
    finish_response(&mut web, result)
}

async fn render_index(
    state: &AppState,
    web: &mut Web,
    fields: &Fields,
    errors: &[String],
) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let current = web
        .current
        .clone()
        .ok_or_else(|| AppError::Internal("missing user".to_owned()))?;
    let invites = Invite::for_user(state.reading(), current.user.id).await?;
    let now = chrono::Utc::now().naive_utc();
    let hosts = state.hosts();
    let routes = crate::config::Routes::from_hosts(&hosts);

    let mut items = Vec::with_capacity(invites.len());
    for invite in invites {
        let expired = invite.expired(now);
        let exhausted = invite.max_uses.is_some_and(|max| invite.uses >= max);
        let valid_for_use = !expired && !exhausted;
        let copy_input = crate::app::helpers::application_helper::copyable_input(&[(
            "value",
            &routes.public_invite_url(&invite.code),
        )]);
        let expires = invite.expires_at.map(|at| {
            (
                crate::vendor::ruby_datetime::time_iso8601(at.and_utc().timestamp())
                    .unwrap_or_default(),
                crate::vendor::ruby_datetime::localized_datetime(at, &locale),
            )
        });
        let delete_link = if valid_for_use {
            crate::app::helpers::admin_helpers::filter_helper::table_link_to(
                &state.web.assets,
                "close",
                t(&locale, "invites.delete"),
                &invite_path(invite.id),
                &[("method", "delete")],
            )
        } else {
            String::new()
        };
        items.push(item_view::render(&InviteItem {
            locale: &locale,
            id: invite.id,
            copy_input: &copy_input,
            uses: i64::from(invite.uses),
            max_uses: invite.max_uses.map(i64::from),
            assets: &state.web.assets,
            valid_for_use,
            expires_at: expires
                .as_ref()
                .map(|(iso, formatted)| (iso.as_str(), formatted.as_str())),
            delete_link: &delete_link,
        }));
    }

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
    let token = web.csrf_token();
    let form = simple_form::form_for(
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
    );
    let body = index_view::render(&Index {
        locale: &locale,
        form: &form,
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
            current_path: INVITES_PATH.to_owned(),
        },
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn public_invite_params_match_expect_and_model_casting() {
        let malformed = Parameters::from_query(Some("invite=invalid")).unwrap();
        assert!(matches!(
            Fields::from_params(&malformed),
            Err(AppError::InvalidParameter(_))
        ));

        let params = Parameters::from_query(Some(
            "invite[max_uses]=25&invite[expires_in]=3600&invite[autofollow]=1&invite[comment]=hello",
        ))
        .unwrap();
        let fields = Fields::from_params(&params).unwrap();
        assert_eq!(fields.max_uses, Some(25));
        assert_eq!(fields.expires_in, Some(3600));
        assert!(fields.autofollow);
        assert_eq!(fields.comment.as_deref(), Some("hello"));
    }
}
