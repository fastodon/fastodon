use crate::models::list::RepliesPolicy;
use crate::{app::serializers::ap_serializer, app::serializers::rest_serializer};
use axum::extract::{Path, State};
use axum::routing::get;
use axum::{Json, Router};
use serde::{Deserialize, Deserializer};
use serde_json::{json, Value};

use crate::auth::CurrentUser;
use crate::error::{AppError, AppResult};
use crate::models::list::List;
use crate::AppState;

#[derive(Deserialize)]
pub struct ListParams {
    #[serde(default)]
    title: Param<String>,
    #[serde(default)]
    replies_policy: Param<String>,
    #[serde(default)]
    exclusive: Param<bool>,
}

#[derive(Debug, Default)]
enum Param<T> {
    #[default]
    Missing,
    Null,
    Value(T),
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Param<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(match Option::<T>::deserialize(deserializer)? {
            Some(value) => Self::Value(value),
            None => Self::Null,
        })
    }
}

fn replies_policy_error() -> AppError {
    crate::app::lib::validation_error_formatter::validation(&[
        crate::app::lib::validation_error_formatter::Entry::new(
            crate::models::list::MODEL_NAME,
            "replies_policy",
            "inclusion",
        ),
    ])
}

impl ListParams {
    fn replies_policy(&self) -> AppResult<RepliesPolicy> {
        match &self.replies_policy {
            Param::Missing => Ok(RepliesPolicy::DEFAULT),
            Param::Null => Err(replies_policy_error()),
            Param::Value(name) => RepliesPolicy::from_name(name).ok_or_else(replies_policy_error),
        }
    }

    fn replies_policy_for_update(&self) -> AppResult<Option<RepliesPolicy>> {
        match &self.replies_policy {
            Param::Missing => Ok(None),
            Param::Null => Err(replies_policy_error()),
            Param::Value(name) => RepliesPolicy::from_name(name)
                .map(Some)
                .ok_or_else(replies_policy_error),
        }
    }

    fn title_for_create(&self) -> &str {
        match &self.title {
            Param::Value(title) => title,
            Param::Missing | Param::Null => "",
        }
    }

    fn title_for_update(&self) -> Option<&str> {
        match &self.title {
            Param::Missing => None,
            Param::Null => Some(""),
            Param::Value(title) => Some(title),
        }
    }

    fn exclusive_for_create(&self) -> bool {
        match self.exclusive {
            Param::Value(value) => value,
            Param::Missing | Param::Null => false,
        }
    }

    fn exclusive_for_update(&self) -> Option<bool> {
        match self.exclusive {
            Param::Value(value) => Some(value),
            Param::Missing | Param::Null => None,
        }
    }
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/lists", get(index).post(create))
        .route(
            "/api/v1/lists/{id}",
            get(show).patch(update).put(update).delete(destroy),
        )
}

fn serialize(list: &List) -> Value {
    let dto = rest_serializer::List {
        id: Some(list.id),
        title: Some(list.title.clone()),
        replies_policy: list.replies_policy().map(|policy| policy.name().to_owned()),
        exclusive: Some(list.exclusive),
    };
    ap_serializer::render_rest(&rest_serializer::list(&dto))
}

pub async fn index(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<Value>> {
    user.require_scope(&["read", "read:lists"])?;
    let lists = List::for_account(state.writing(), user.account_id).await?;
    let docs: Vec<Value> = lists.iter().map(serialize).collect();
    Ok(Json(Value::Array(docs)))
}

pub async fn show(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    user.require_scope(&["read", "read:lists"])?;
    let id = crate::auth::parse_id(&id)?;
    let list = List::find_for_account(state.writing(), user.account_id, id).await?;
    Ok(Json(serialize(&list)))
}

pub async fn create(
    State(state): State<AppState>,
    user: CurrentUser,
    request: axum::extract::Request,
) -> AppResult<Json<Value>> {
    user.require_scope(&["write", "write:lists"])?;
    let params = list_params(request).await?;
    let list = List::create(
        state.writing(),
        user.account_id,
        params.title_for_create(),
        params.replies_policy()?,
        params.exclusive_for_create(),
    )
    .await?;
    Ok(Json(serialize(&list)))
}

pub async fn update(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
    request: axum::extract::Request,
) -> AppResult<Json<Value>> {
    user.require_scope(&["write", "write:lists"])?;
    let id = crate::auth::parse_id(&id)?;
    let list = List::find_for_account(state.writing(), user.account_id, id).await?;
    let params = list_params(request).await?;
    let updated = list
        .update(
            state.writing(),
            params.title_for_update(),
            params.replies_policy_for_update()?,
            params.exclusive_for_update(),
        )
        .await?;
    Ok(Json(serialize(&updated)))
}

pub async fn destroy(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    user.require_scope(&["write", "write:lists"])?;
    let id = crate::auth::parse_id(&id)?;
    let list = List::find_for_account(state.writing(), user.account_id, id).await?;
    let mut redis = state.redis.clone();
    list.destroy(state.writing(), &mut redis).await?;
    Ok(Json(json!({})))
}

async fn list_params(request: axum::extract::Request) -> AppResult<ListParams> {
    let mut params = crate::vendor::action_controller::Parameters::from_request(request).await?;
    if let Some(value) = params.value.get_mut("exclusive") {
        if let Value::String(text) = value {
            *value = Value::Bool(crate::vendor::active_model::truthy(Some(text.as_str())));
        }
    }
    params.deserialize()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_and_explicit_null_are_not_conflated() {
        let missing: ListParams = serde_json::from_value(json!({})).unwrap();
        assert_eq!(missing.title_for_update(), None);
        assert_eq!(missing.replies_policy_for_update().unwrap(), None);

        let nulls: ListParams = serde_json::from_value(json!({
            "title": null,
            "replies_policy": null
        }))
        .unwrap();
        assert_eq!(nulls.title_for_update(), Some(""));
        assert!(nulls.replies_policy_for_update().is_err());
    }

    #[test]
    fn partial_update_retains_every_absent_attribute() {
        let params: ListParams = serde_json::from_value(json!({ "exclusive": true })).unwrap();
        assert_eq!(params.title_for_update(), None);
        assert_eq!(params.replies_policy_for_update().unwrap(), None);
        assert_eq!(params.exclusive_for_update(), Some(true));
    }
}
