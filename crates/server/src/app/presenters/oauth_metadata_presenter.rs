use serde_json::{json, Value};

use crate::config::routes::Routes;

#[derive(Debug, Clone)]
pub struct OAuthMetadata {
    pub issuer: String,
    pub authorization_endpoint: String,
    pub token_endpoint: String,
    pub revocation_endpoint: String,
    pub userinfo_endpoint: String,
    pub app_registration_endpoint: String,
}

impl OAuthMetadata {
    pub fn from_routes(routes: &Routes) -> Self {
        Self {
            issuer: routes.root_url(),
            authorization_endpoint: routes.oauth_authorization_url(),
            token_endpoint: routes.oauth_token_url(),
            revocation_endpoint: routes.oauth_revoke_url(),
            userinfo_endpoint: routes.oauth_userinfo_url(),
            app_registration_endpoint: routes.api_v1_apps_url(),
        }
    }

    pub fn as_json(&self) -> Value {
        json!({
            "issuer": self.issuer,
            "authorization_endpoint": self.authorization_endpoint,
            "token_endpoint": self.token_endpoint,
            "revocation_endpoint": self.revocation_endpoint,
            "userinfo_endpoint": self.userinfo_endpoint,
            "scopes_supported": crate::vendor::doorkeeper::server_scopes(),
            "response_types_supported": ["code"],
            "response_modes_supported": ["query", "fragment", "form_post"],
            "grant_types_supported": crate::vendor::doorkeeper::GRANT_FLOWS,
            "token_endpoint_auth_methods_supported": ["client_secret_basic", "client_secret_post"],
            "code_challenge_methods_supported": ["S256"],
            "service_documentation": "https://docs.joinmastodon.org/",
            "app_registration_endpoint": self.app_registration_endpoint,
            "prompt_values_supported": ["login", "create"],
        })
    }
}
