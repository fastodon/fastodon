use crate::vendor::ruby_string::is_present;
use serde_json::{Map, Value};

use crate::app::lib::activitypub::tag_manager::Target;
use crate::app::lib::inline_renderer::Renderer;
use crate::models::account::AccountRow;

#[derive(Debug, Clone)]
pub struct Webfinger {
    pub subject: String,
    pub aliases: Vec<Value>,
    pub profile_page: String,
    pub self_href: Option<String>,
    pub authorize_interaction_url: String,
    pub share_url: String,
    pub avatar: Option<(String, String)>,
}

impl Webfinger {
    pub fn from_account(
        renderer: &Renderer,
        account: &AccountRow,
        disallow_unauthenticated_api_access: bool,
        limited_federation_mode: bool,
    ) -> Self {
        let target = Target::Account(crate::app::lib::inline_renderer::account_ref(account));
        let self_href = renderer.ctx.uris.uri_for(&target);
        let profile_page = if account.is_instance_actor() {
            renderer.ctx.routes.about_more_url_instance_actor()
        } else {
            renderer.ctx.uris.url_for(&target).unwrap_or_default()
        };
        let aliases = if account.is_instance_actor() {
            vec![Value::String(renderer.ctx.routes.instance_actor_url())]
        } else {
            vec![
                Value::String(profile_page.clone()),
                self_href.clone().map(Value::String).unwrap_or(Value::Null),
            ]
        };
        let media_present = account.avatar_file_name.as_deref().is_some_and(is_present)
            && account
                .avatar_content_type
                .as_deref()
                .is_some_and(is_present);
        let avatar =
            if media_present && !disallow_unauthenticated_api_access && !limited_federation_mode {
                Some((
                    account.avatar_content_type.clone().unwrap_or_default(),
                    renderer
                        .ctx
                        .full_asset_url(&account.avatar_original_url(&renderer.paperclip)),
                ))
            } else {
                None
            };

        Self {
            subject: account
                .decision(false)
                .to_webfinger_s(&renderer.tag_manager.local_domain),
            aliases,
            profile_page,
            self_href,
            authorize_interaction_url: renderer.ctx.routes.authorize_interaction_url(),
            share_url: renderer.ctx.routes.share_url(),
            avatar,
        }
    }

    pub fn as_json(&self) -> Value {
        let mut output = Map::new();
        output.insert("subject".to_owned(), Value::String(self.subject.clone()));
        output.insert("aliases".to_owned(), Value::Array(self.aliases.clone()));
        output.insert("links".to_owned(), Value::Array(self.links()));
        Value::Object(output)
    }

    fn links(&self) -> Vec<Value> {
        let mut links = vec![
            serde_json::json!({
                "rel": "http://webfinger.net/rel/profile-page",
                "type": "text/html",
                "href": self.profile_page
            }),
            serde_json::json!({
                "rel": "self",
                "type": "application/activity+json",
                "href": self.self_href
            }),
            serde_json::json!({
                "rel": "http://ostatus.org/schema/1.0/subscribe",
                "template": format!("{}?uri={{uri}}", self.authorize_interaction_url)
            }),
            serde_json::json!({
                "rel": "https://w3id.org/fep/3b86/Create",
                "template": format!("{}?text={{content}}", self.share_url)
            }),
            serde_json::json!({
                "rel": "https://w3id.org/fep/3b86/Object",
                "template": format!("{}?uri={{object}}", self.authorize_interaction_url)
            }),
        ];
        if let Some((content_type, href)) = &self.avatar {
            links.push(serde_json::json!({
                "rel": "http://webfinger.net/rel/avatar",
                "type": content_type,
                "href": href
            }));
        }
        links
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_facing_serializers_follow_the_ruby_shape() {
        let userinfo = crate::app::serializers::oauth_userinfo_serializer::OAuthUserinfo {
            issuer: "https://example.com/".to_owned(),
            subject: Some("https://example.com/users/alice".to_owned()),
            name: "Alice".to_owned(),
            preferred_username: "alice".to_owned(),
            profile: Some("https://example.com/@alice".to_owned()),
            picture: "https://cdn.example/alice.png".to_owned(),
        };
        assert_eq!(
            userinfo.as_json(),
            serde_json::json!({
                "iss": "https://example.com/",
                "sub": "https://example.com/users/alice",
                "name": "Alice",
                "preferred_username": "alice",
                "profile": "https://example.com/@alice",
                "picture": "https://cdn.example/alice.png"
            })
        );

        let webfinger = Webfinger {
            subject: "acct:alice@example.com".to_owned(),
            aliases: vec![
                Value::String("https://example.com/@alice".to_owned()),
                Value::String("https://example.com/users/alice".to_owned()),
            ],
            profile_page: "https://example.com/@alice".to_owned(),
            self_href: Some("https://example.com/users/alice".to_owned()),
            authorize_interaction_url: "https://example.com/authorize_interaction".to_owned(),
            share_url: "https://example.com/share".to_owned(),
            avatar: Some((
                "image/png".to_owned(),
                "https://cdn.example/alice.png".to_owned(),
            )),
        };
        let value = webfinger.as_json();
        assert_eq!(value["subject"], "acct:alice@example.com");
        assert_eq!(value["aliases"].as_array().unwrap().len(), 2);
        assert_eq!(
            value["links"][2]["template"],
            "https://example.com/authorize_interaction?uri={uri}"
        );
        assert_eq!(
            value["links"][3]["template"],
            "https://example.com/share?text={content}"
        );
        assert_eq!(value["links"][5]["type"], "image/png");
    }
}
