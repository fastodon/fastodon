use serde_json::{Map, Value};

use crate::app::lib::activitypub::tag_manager::Target;
use crate::app::lib::inline_renderer::Renderer;
use crate::models::account::AccountRow;

#[derive(Debug, Clone)]
pub struct OAuthUserinfo {
    pub issuer: String,
    pub subject: Option<String>,
    pub name: String,
    pub preferred_username: String,
    pub profile: Option<String>,
    pub picture: String,
}

impl OAuthUserinfo {
    pub fn from_account(renderer: &Renderer, account: &AccountRow) -> Self {
        let target = Target::Account(crate::app::lib::inline_renderer::account_ref(account));
        Self {
            issuer: renderer.ctx.routes.root_url(),
            subject: renderer.ctx.uris.uri_for(&target),
            name: account.display_name.clone(),
            preferred_username: account.username.clone(),
            profile: renderer.ctx.uris.url_for(&target),
            picture: renderer
                .ctx
                .full_asset_url(&account.avatar_original_url(&renderer.paperclip)),
        }
    }

    pub fn as_json(&self) -> Value {
        let mut output = Map::new();
        output.insert("iss".to_owned(), Value::String(self.issuer.clone()));
        output.insert(
            "sub".to_owned(),
            self.subject
                .clone()
                .map(Value::String)
                .unwrap_or(Value::Null),
        );
        output.insert("name".to_owned(), Value::String(self.name.clone()));
        output.insert(
            "preferred_username".to_owned(),
            Value::String(self.preferred_username.clone()),
        );
        output.insert(
            "profile".to_owned(),
            self.profile
                .clone()
                .map(Value::String)
                .unwrap_or(Value::Null),
        );
        output.insert("picture".to_owned(), Value::String(self.picture.clone()));
        Value::Object(output)
    }
}
