use axum::extract::{ConnectInfo, Path, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Extension, Router};
use serde_json::Value;

use crate::app::controllers::admin::base_controller::actor;
use crate::app::controllers::admin::base_controller::current_user;
use crate::app::controllers::admin::base_controller::{
    begin_page, finish_error, finish_page, finish_redirect, finish_response, FORBIDDEN,
};
use crate::app::controllers::admin::instances_controller::{instance_path, render_show};
use crate::app::views::admin::report_notes::report_note;
use crate::error::AppError;
use crate::models::instance_moderation_note::InstanceModerationNote;
use crate::vendor::action_controller::Parameters;
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/admin/instances/{instance_id}/moderation_notes",
            post(create),
        )
        .route(
            "/admin/instances/{instance_id}/moderation_notes/{id}",
            axum::routing::delete(destroy),
        )
}

fn normalized_domain(value: &str) -> String {
    crate::vendor::addressable_host::normalize_domain(Some(value))
        .ok()
        .flatten()
        .unwrap_or_default()
}

pub async fn create(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(instance_id): Path<String>,
    request: axum::extract::Request,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let account_id = current_user(&web)?.user.account_id;
        let params = Parameters::from_request(request).await?;
        if !crate::policies::instance_moderation_note::create(&actor(&web)?) {
            return Err(AppError::Forbidden(FORBIDDEN.to_owned()));
        }

        params.require("instance_moderation_note")?;
        let content = params
            .dig(&["instance_moderation_note", "content"])
            .and_then(crate::vendor::action_controller::to_param_string)
            .unwrap_or_default();
        let domain = normalized_domain(&instance_id);
        let locale = web.locale();

        let mut redis = state.redis.clone();
        Ok(
            match InstanceModerationNote::create(
                state.writing(),
                &mut redis,
                account_id,
                &domain,
                &content,
            )
            .await
            {
                Ok(record) => {
                    web.flash.set(
                        "notice",
                        Value::String(
                            crate::app::views::views_i18n::t(
                                &locale,
                                "admin.instances.moderation_notes.created_msg",
                            )
                            .to_owned(),
                        ),
                    );
                    finish_redirect(
                        &mut web,
                        &format!(
                            "{}#{}",
                            instance_path(&domain),
                            report_note::dom_id(
                                report_note::Kind::InstanceModerationNote,
                                record.id
                            )
                        ),
                    )
                }
                Err(AppError::Validation(message)) => {
                    let errors = vec![message];
                    let rendered =
                        render_show(&state, &mut web, &domain, Some(&content), &errors).await;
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
    Path((_instance_id, id)): Path<(String, String)>,
) -> Response {
    let mut web = match begin_page(&state, peer, &headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let id = id.parse::<i64>().map_err(|_| AppError::NotFound)?;
        let record = InstanceModerationNote::find(state.reading(), id).await?;

        let role_row =
            crate::models::user_role::UserRoleRow::for_account(state.reading(), record.account_id)
                .await?;
        let role = role_row.as_ref().map(|row| row.as_role());

        let allowed = crate::policies::instance_moderation_note::destroy(
            &actor(&web)?,
            &crate::policies::Record {
                account_id: Some(record.account_id),
                account_role: role.as_ref(),
                ..crate::policies::Record::default()
            },
        );
        if !allowed {
            return Err(AppError::Forbidden(FORBIDDEN.to_owned()));
        }

        record.destroy(state.writing()).await?;

        let locale = web.locale();
        web.flash.set(
            "notice",
            Value::String(
                crate::app::views::views_i18n::t(
                    &locale,
                    "admin.instances.moderation_notes.destroyed_msg",
                )
                .to_owned(),
            ),
        );
        Ok(finish_redirect(
            &mut web,
            &format!("{}#instance-notes", instance_path(&record.domain)),
        ))
    }
    .await;
    finish_response(&mut web, result)
}
