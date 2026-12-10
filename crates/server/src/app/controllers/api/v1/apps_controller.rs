use axum::extract::{Request, State};
use axum::routing::post;
use axum::{Json, Router};
use serde_json::Value;

use crate::app::serializers::rest_serializer as rest;
use crate::error::AppResult;
use crate::vendor::action_controller::Parameters;
use crate::vendor::doorkeeper;
use crate::vendor::doorkeeper::application::{Application, NewApplication};
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/v1/apps", post(create))
}

pub async fn create(State(state): State<AppState>, request: Request) -> AppResult<Json<Value>> {
    let params = Parameters::from_request(request).await?;

    let redirect_uri = doorkeeper::redirect_uri_value(
        params.string("redirect_uris").as_deref(),
        &params.array("redirect_uris"),
    );
    let scopes = params
        .string("scopes")
        .unwrap_or_else(doorkeeper::default_scopes_string);

    let new = NewApplication {
        name: params.string("client_name").unwrap_or_default(),
        redirect_uri,
        scopes,
        website: params.string("website"),
        confidential: true,
        ..NewApplication::default()
    };

    let application = Application::create(state.writing(), &new).await?;
    Ok(Json(serialize_credentials(&application)))
}

pub fn facts(application: &Application) -> rest::OauthApplication {
    rest::OauthApplication {
        id: application.id,
        name: Some(application.name.clone()),
        website: application.website.clone(),
        scopes: application.scope_list(),
        redirect_uris: application.redirect_uris(),
        redirect_uri: application.confirmation_redirect_uri(),
    }
}

pub fn serialize(application: &Application) -> Value {
    crate::app::serializers::ap_serializer::render_rest(&rest::oauth_application(&facts(
        application,
    )))
}

pub fn serialize_credentials(application: &Application) -> Value {
    crate::app::serializers::ap_serializer::render_rest(&rest::credential_application(
        &facts(application),
        &application.uid,
        &application.secret,
    ))
}
