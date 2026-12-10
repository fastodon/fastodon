use crate::vendor::ruby_string::{is_blank, is_nil_or_blank, is_present};
use serde_json::{json, Map, Value};

use crate::app::helpers::routing_helper::{self, AssetConfig};
use crate::app::lib::activitypub;
use crate::app::lib::activitypub::tag_manager::{
    self as tag_manager, AccountRef, ConversationRef, QuoteRef, StatusRef, Target, Uris,
};
use crate::app::lib::ostatus::tag_manager::{self as ostatus, OStatusTagManager};
pub use crate::app::presenters::activitypub_presenter::collection_presenter::Collection;
use crate::config::routes::Routes;
use crate::vendor::ruby_datetime;

#[derive(Debug, Clone)]
pub struct Ctx {
    pub uris: Uris,
    pub routes: Routes,
    pub ostatus: OStatusTagManager,
    pub assets: AssetConfig,
}

impl Ctx {
    pub fn uri_for(&self, target: &Target) -> Option<String> {
        self.uris.uri_for(target)
    }

    pub fn full_asset_url(&self, source: &str) -> String {
        routing_helper::full_asset_url(source, &self.assets, &self.routes)
            .unwrap_or_else(|_| source.to_owned())
    }
}

pub fn status_uri(ctx: &Ctx, status: &StatusRef) -> Option<String> {
    ctx.uri_for(&Target::Status(status.clone()))
}

fn iso8601(seconds: i64) -> String {
    ruby_datetime::time_iso8601(seconds).unwrap_or_default()
}

pub const PUBLIC_COLLECTION: &str = "https://www.w3.org/ns/activitystreams#Public";

#[derive(Debug, Default, Clone)]
pub struct Doc {
    named: Vec<&'static str>,
    extensions: Vec<&'static str>,
    attributes: Vec<(&'static str, Value)>,
    associations: Vec<(&'static str, Assoc)>,
}

#[derive(Debug, Clone)]
pub enum Assoc {
    One(Box<Doc>),
    Many(Vec<Assoc>),
    Raw(Value),
}

impl Doc {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn context(mut self, name: &'static str) -> Self {
        self.named.push(name);
        self
    }

    pub fn extension(mut self, name: &'static str) -> Self {
        self.extensions.push(name);
        self
    }

    pub fn attr(mut self, key: &'static str, value: impl Into<Value>) -> Self {
        self.attributes.push((key, value.into()));
        self
    }

    pub fn attr_if(self, condition: bool, key: &'static str, value: impl Into<Value>) -> Self {
        if condition {
            self.attr(key, value)
        } else {
            self
        }
    }

    pub fn one(mut self, key: &'static str, doc: Doc) -> Self {
        self.associations.push((key, Assoc::One(Box::new(doc))));
        self
    }

    pub fn one_or_null(self, key: &'static str, doc: Option<Doc>) -> Self {
        match doc {
            Some(doc) => self.one(key, doc),
            None => self.raw(key, Value::Null),
        }
    }

    pub fn many(mut self, key: &'static str, members: Vec<Assoc>) -> Self {
        self.associations.push((key, Assoc::Many(members)));
        self
    }

    pub fn raw(mut self, key: &'static str, value: impl Into<Value>) -> Self {
        self.associations.push((key, Assoc::Raw(value.into())));
        self
    }

    fn body(&self) -> Value {
        let mut map = Map::new();

        for (key, value) in &self.attributes {
            map.insert((*key).to_owned(), value.clone());
        }

        for (key, assoc) in &self.associations {
            map.insert((*key).to_owned(), assoc.body());
        }

        Value::Object(map)
    }

    fn collect_contexts(&self, named: &mut Vec<&'static str>, extensions: &mut Vec<&'static str>) {
        for name in &self.named {
            if !named.contains(name) {
                named.push(name);
            }
        }
        for name in &self.extensions {
            if !extensions.contains(name) {
                extensions.push(name);
            }
        }

        for (_, assoc) in &self.associations {
            assoc.collect_contexts(named, extensions);
        }
    }
}

impl Assoc {
    fn body(&self) -> Value {
        match self {
            Assoc::One(doc) => doc.body(),
            Assoc::Many(members) => Value::Array(members.iter().map(Assoc::body).collect()),
            Assoc::Raw(value) => value.clone(),
        }
    }

    fn collect_contexts(&self, named: &mut Vec<&'static str>, extensions: &mut Vec<&'static str>) {
        match self {
            Assoc::One(doc) => doc.collect_contexts(named, extensions),
            Assoc::Many(members) => {
                for member in members {
                    member.collect_contexts(named, extensions);
                }
            }
            Assoc::Raw(_) => {}
        }
    }
}

pub fn render(doc: &Doc) -> Value {
    render_with_fields(doc, None)
}

pub fn render_with_fields(doc: &Doc, fields: Option<&[&str]>) -> Value {
    let mut named = vec!["activitystreams"];
    let mut extensions = Vec::new();
    doc.collect_contexts(&mut named, &mut extensions);

    let mut body = doc.body();

    if let (Some(fields), Some(map)) = (fields, body.as_object()) {
        let mut sliced = Map::new();
        for field in fields {
            if let Some(value) = map.get(*field) {
                sliced.insert((*field).to_owned(), value.clone());
            }
        }
        body = Value::Object(sliced);
    }

    let transformed = activitypub::camel_lower(&body);

    let mut out = Map::new();
    out.insert(
        "@context".to_owned(),
        activitypub::serialized_context(&named, &extensions),
    );
    if let Some(map) = transformed.as_object() {
        for (key, value) in map {
            out.insert(key.clone(), value.clone());
        }
    }

    Value::Object(out)
}

pub fn render_rest(doc: &Doc) -> Value {
    doc.body()
}

pub fn render_rest_collection(docs: &[Doc]) -> Value {
    Value::Array(docs.iter().map(|doc| doc.body()).collect())
}

pub(crate) fn opt(value: &Option<String>) -> Value {
    match value {
        Some(text) => Value::String(text.clone()),
        None => Value::Null,
    }
}

fn or_empty(value: &Option<String>) -> &str {
    value.as_deref().unwrap_or("")
}

#[derive(Debug, Clone, Default)]
pub struct PublicKey {
    pub account: AccountRef,
    pub uri: Option<String>,
    pub public_key_pem: String,
}

pub fn public_key(ctx: &Ctx, record: &PublicKey) -> Doc {
    let owner = Target::Account(record.account.clone());

    Doc::new()
        .context("security")
        .attr(
            "id",
            record
                .uri
                .clone()
                .unwrap_or_else(|| ctx.uris.key_uri_for(&owner)),
        )
        .attr("owner", opt(&ctx.uri_for(&owner)))
        .attr("public_key_pem", record.public_key_pem.clone())
}

#[derive(Debug, Clone)]
pub struct Hashtag {
    pub display_name: String,
    pub name: String,
    pub featured_tag: Option<FeaturedTagRef>,
}

#[derive(Debug, Clone)]
pub struct FeaturedTagRef {
    pub account_username: String,
    pub tag_name: String,
}

pub fn hashtag(ctx: &Ctx, record: &Hashtag) -> Doc {
    let href = match &record.featured_tag {
        Some(featured) => ctx
            .routes
            .short_account_tag_url(&featured.account_username, &featured.tag_name)
            .unwrap_or_else(|| ctx.routes.tag_url(&featured.tag_name)),
        None => ctx.routes.tag_url(&record.name),
    };

    Doc::new()
        .extension("hashtag")
        .attr("type", "Hashtag")
        .attr("href", href)
        .attr("name", format!("#{}", record.display_name))
}

#[derive(Debug, Clone)]
pub struct Image {
    pub url: String,
    pub content_type: String,
    pub meta: Option<Value>,
    pub description: Option<String>,
}

impl Image {
    fn focal_point(&self) -> Option<Value> {
        let focus = self.meta.as_ref()?.as_object()?.get("focus")?.as_object()?;

        Some(Value::Array(vec![
            focus.get("x").cloned().unwrap_or(Value::Null),
            focus.get("y").cloned().unwrap_or(Value::Null),
        ]))
    }
}

pub fn image(ctx: &Ctx, record: &Image) -> Doc {
    let focal_point = record.focal_point();

    let doc = Doc::new()
        .extension("focal_point")
        .attr("type", "Image")
        .attr("media_type", record.content_type.clone())
        .attr("url", ctx.full_asset_url(&record.url));

    let doc = match focal_point {
        Some(pair) => doc.attr("focal_point", pair),
        None => doc,
    };

    doc.attr_if(
        !is_nil_or_blank(record.description.as_deref()),
        "summary",
        opt(&record.description),
    )
}

#[derive(Debug, Clone)]
pub struct Emoji {
    pub id: i64,
    pub local: bool,
    pub uri: Option<String>,
    pub shortcode: String,
    pub updated_at: i64,
    pub image: Image,
}

pub fn emoji(ctx: &Ctx, record: &Emoji) -> Doc {
    let uri = ctx.uri_for(&Target::Emoji {
        id: record.id,
        local: record.local,
        uri: record.uri.clone(),
    });

    Doc::new()
        .extension("emoji")
        .attr("id", opt(&uri))
        .attr("type", "Emoji")
        .attr("name", format!(":{}:", record.shortcode))
        .attr("updated", iso8601(record.updated_at))
        .one("icon", image(ctx, &record.image))
}

#[derive(Debug, Clone)]
pub struct Relation {
    pub uri: Option<String>,
    pub id: i64,
    pub account: AccountRef,
    pub target_account: AccountRef,
}

impl Relation {
    fn account_uri(&self, ctx: &Ctx) -> Option<String> {
        ctx.uri_for(&Target::Account(self.account.clone()))
    }

    fn target_account_uri(&self, ctx: &Ctx) -> Option<String> {
        ctx.uri_for(&Target::Account(self.target_account.clone()))
    }

    fn fragment_id(&self, ctx: &Ctx, kind: &str) -> String {
        self.uri.clone().unwrap_or_else(|| {
            [or_empty(&self.account_uri(ctx)), kind, &self.id.to_string()].concat()
        })
    }
}

pub fn follow(ctx: &Ctx, record: &Relation) -> Doc {
    follow_with_id(ctx, record, Some(record.id))
}

pub fn follow_with_id(ctx: &Ctx, record: &Relation, id: Option<i64>) -> Doc {
    let uri = record.uri.clone().or_else(|| {
        id.map(|value| {
            [
                or_empty(&record.account_uri(ctx)),
                "#follows/",
                &value.to_string(),
            ]
            .concat()
        })
    });
    Doc::new()
        .attr("id", opt(&uri))
        .attr("type", "Follow")
        .attr("actor", opt(&record.account_uri(ctx)))
        .attr("object", opt(&record.target_account_uri(ctx)))
}

pub fn block(ctx: &Ctx, record: &Relation) -> Doc {
    Doc::new()
        .attr("id", record.fragment_id(ctx, "#blocks/"))
        .attr("type", "Block")
        .attr("actor", opt(&record.account_uri(ctx)))
        .attr("object", opt(&record.target_account_uri(ctx)))
}

pub fn accept_follow(ctx: &Ctx, record: &Relation) -> Doc {
    accept_follow_with_id(ctx, record, Some(record.id))
}

pub fn accept_follow_with_id(ctx: &Ctx, record: &Relation, id: Option<i64>) -> Doc {
    Doc::new()
        .attr(
            "id",
            [
                or_empty(&record.target_account_uri(ctx)),
                "#accepts/follows/",
                &id.map(|value| value.to_string()).unwrap_or_default(),
            ]
            .concat(),
        )
        .attr("type", "Accept")
        .attr("actor", opt(&record.target_account_uri(ctx)))
        .one("object", follow_with_id(ctx, record, id))
}

pub fn reject_follow(ctx: &Ctx, record: &Relation) -> Doc {
    reject_follow_with_id(ctx, record, Some(record.id))
}

pub fn reject_follow_with_id(ctx: &Ctx, record: &Relation, id: Option<i64>) -> Doc {
    Doc::new()
        .attr(
            "id",
            [
                or_empty(&record.target_account_uri(ctx)),
                "#rejects/follows/",
                &id.map(|value| value.to_string()).unwrap_or_default(),
            ]
            .concat(),
        )
        .attr("type", "Reject")
        .attr("actor", opt(&record.target_account_uri(ctx)))
        .one("object", follow_with_id(ctx, record, id))
}

fn undo(actor_uri: &Option<String>, id: i64, kind: &str, inner: Doc) -> Doc {
    Doc::new()
        .attr(
            "id",
            [or_empty(actor_uri), kind, &id.to_string(), "/undo"].concat(),
        )
        .attr("type", "Undo")
        .attr("actor", opt(actor_uri))
        .one("object", inner)
}

pub fn undo_follow(ctx: &Ctx, record: &Relation) -> Doc {
    undo(
        &record.account_uri(ctx),
        record.id,
        "#follows/",
        follow(ctx, record),
    )
}

pub fn undo_follow_without_id(ctx: &Ctx, record: &Relation) -> Doc {
    Doc::new()
        .attr(
            "id",
            [or_empty(&record.account_uri(ctx)), "#follows//undo"].concat(),
        )
        .attr("type", "Undo")
        .attr("actor", opt(&record.account_uri(ctx)))
        .one("object", follow_with_id(ctx, record, None))
}

pub fn undo_block(ctx: &Ctx, record: &Relation) -> Doc {
    undo(
        &record.account_uri(ctx),
        record.id,
        "#blocks/",
        block(ctx, record),
    )
}

#[derive(Debug, Clone)]
pub struct Like {
    pub id: i64,
    pub account: AccountRef,
    pub status: StatusRef,
}

impl Like {
    fn account_uri(&self, ctx: &Ctx) -> Option<String> {
        ctx.uri_for(&Target::Account(self.account.clone()))
    }
}

pub fn like(ctx: &Ctx, record: &Like) -> Doc {
    let account_uri = record.account_uri(ctx);

    Doc::new()
        .attr(
            "id",
            [or_empty(&account_uri), "#likes/", &record.id.to_string()].concat(),
        )
        .attr("type", "Like")
        .attr("actor", opt(&account_uri))
        .attr(
            "object",
            opt(&ctx.uri_for(&Target::Status(record.status.clone()))),
        )
}

pub fn undo_like(ctx: &Ctx, record: &Like) -> Doc {
    undo(
        &record.account_uri(ctx),
        record.id,
        "#likes/",
        like(ctx, record),
    )
}

#[derive(Debug, Clone)]
pub struct Move {
    pub id: i64,
    pub account: AccountRef,
    pub target_account: AccountRef,
}

pub fn move_account(ctx: &Ctx, record: &Move) -> Doc {
    let account_uri = ctx.uri_for(&Target::Account(record.account.clone()));
    let target_account_uri = ctx.uri_for(&Target::Account(record.target_account.clone()));

    Doc::new()
        .attr(
            "id",
            [or_empty(&account_uri), "#moves/", &record.id.to_string()].concat(),
        )
        .attr("type", "Move")
        .attr("target", opt(&target_account_uri))
        .attr("actor", opt(&account_uri))
        .attr("object", opt(&account_uri))
}

fn featured_collection_target(ctx: &Ctx, account: &AccountRef) -> String {
    ctx.uris
        .collection_uri_for(account, "featured")
        .unwrap_or_default()
}

#[derive(Debug, Clone)]
pub struct FeaturedNote {
    pub status: StatusRef,
}

fn featured_note(ctx: &Ctx, record: &FeaturedNote, kind: &'static str) -> Doc {
    Doc::new()
        .attr("type", kind)
        .attr(
            "actor",
            opt(&ctx.uri_for(&Target::Account(record.status.account.clone()))),
        )
        .attr(
            "target",
            featured_collection_target(ctx, &record.status.account),
        )
        .raw(
            "object",
            opt(&ctx.uri_for(&Target::Status(record.status.clone()))),
        )
}

pub fn add_note(ctx: &Ctx, record: &FeaturedNote) -> Doc {
    featured_note(ctx, record, "Add")
}

pub fn remove_note(ctx: &Ctx, record: &FeaturedNote) -> Doc {
    featured_note(ctx, record, "Remove")
}

#[derive(Debug, Clone)]
pub struct FeaturedHashtag {
    pub tag: Hashtag,
    pub account: AccountRef,
}

fn featured_hashtag(ctx: &Ctx, record: &FeaturedHashtag, kind: &'static str) -> Doc {
    Doc::new()
        .attr("type", kind)
        .attr(
            "actor",
            opt(&ctx.uri_for(&Target::Account(record.account.clone()))),
        )
        .attr("target", featured_collection_target(ctx, &record.account))
        .one("object", hashtag(ctx, &record.tag))
}

pub fn add_hashtag(ctx: &Ctx, record: &FeaturedHashtag) -> Doc {
    featured_hashtag(ctx, record, "Add")
}

pub fn remove_hashtag(ctx: &Ctx, record: &FeaturedHashtag) -> Doc {
    featured_hashtag(ctx, record, "Remove")
}

#[derive(Debug, Clone)]
pub struct CollectionRef {
    pub id: i64,
    pub local: bool,
    pub uri: Option<String>,
    pub url: Option<String>,
    pub account: AccountRef,
    pub account_id: i64,
}

impl CollectionRef {
    pub fn target(&self) -> Target {
        Target::FeaturedCollection {
            id: self.id,
            account_id: self.account.id,
            local: self.local,
            uri: self.uri.clone(),
            url: self.url.clone(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct FeaturedItem {
    pub id: i64,
    pub local: bool,
    pub uri: Option<String>,
    pub account: AccountRef,
    pub account_id: i64,
    pub approval_uri: Option<String>,
    pub created_at: i64,
    pub collection: CollectionRef,
}

impl FeaturedItem {
    fn target(&self) -> Target {
        Target::FeaturedItem {
            id: self.id,
            collection_account_id: self.collection.account_id,
            local: self.local,
            uri: self.uri.clone(),
        }
    }
}

pub fn featured_item(ctx: &Ctx, record: &FeaturedItem) -> Doc {
    let authorization = if record.account.local {
        Value::String(
            ctx.routes
                .ap_account_feature_authorization_url(record.account_id, record.id),
        )
    } else {
        opt(&record.approval_uri)
    };

    Doc::new()
        .extension("featured_collections")
        .attr("id", opt(&ctx.uri_for(&record.target())))
        .attr("type", "FeaturedItem")
        .attr(
            "featured_object",
            opt(&ctx.uri_for(&Target::Account(record.account.clone()))),
        )
        .attr("feature_authorization", authorization)
        .attr("published", iso8601(record.created_at))
}

pub fn add_featured_item(ctx: &Ctx, record: &FeaturedItem) -> Doc {
    Doc::new()
        .attr("type", "Add")
        .attr(
            "actor",
            opt(&ctx.uri_for(&Target::Account(record.collection.account.clone()))),
        )
        .attr("target", opt(&ctx.uri_for(&record.collection.target())))
        .one("object", featured_item(ctx, record))
}

pub fn remove_featured_item(ctx: &Ctx, record: &FeaturedItem) -> Doc {
    Doc::new()
        .attr("type", "Remove")
        .attr(
            "actor",
            opt(&ctx.uri_for(&Target::Account(record.collection.account.clone()))),
        )
        .attr("target", opt(&ctx.uri_for(&record.collection.target())))
        .raw("object", opt(&ctx.uri_for(&record.target())))
}

pub fn remove_featured_collection(ctx: &Ctx, record: &CollectionRef) -> Doc {
    Doc::new()
        .attr("type", "Remove")
        .attr(
            "actor",
            opt(&ctx.uri_for(&Target::Account(record.account.clone()))),
        )
        .attr(
            "target",
            ctx.routes
                .ap_account_featured_collections_url(record.account_id),
        )
        .raw("object", opt(&ctx.uri_for(&record.target())))
}

#[derive(Debug, Clone)]
pub struct DeleteActor {
    pub account: AccountRef,
}

pub fn delete_actor(ctx: &Ctx, record: &DeleteActor) -> Doc {
    let account_uri = ctx.uri_for(&Target::Account(record.account.clone()));

    Doc::new()
        .attr("id", [or_empty(&account_uri), "#delete"].concat())
        .attr("type", "Delete")
        .attr("actor", opt(&account_uri))
        .attr(
            "to",
            Value::Array(vec![Value::String(PUBLIC_COLLECTION.into())]),
        )
        .attr("object", opt(&account_uri))
}

#[derive(Debug, Clone)]
pub struct DeleteNote {
    pub status: StatusRef,
    pub created_at_date: String,
}

impl DeleteNote {
    fn atom_uri(&self, ctx: &Ctx) -> Option<String> {
        ctx.ostatus.uri_for(
            &ctx.routes,
            &ostatus::Target::Status {
                local: self.status.local,
                uri: self.status.uri.as_deref(),
                id: self.status.id,
                created_at: &self.created_at_date,
            },
        )
    }
}

pub fn tombstone(ctx: &Ctx, record: &DeleteNote) -> Doc {
    Doc::new()
        .extension("atom_uri")
        .attr(
            "id",
            opt(&ctx.uri_for(&Target::Status(record.status.clone()))),
        )
        .attr("type", "Tombstone")
        .attr("atom_uri", opt(&record.atom_uri(ctx)))
}

pub fn delete_note(ctx: &Ctx, record: &DeleteNote) -> Doc {
    let status_uri = ctx.uri_for(&Target::Status(record.status.clone()));

    Doc::new()
        .attr("id", [or_empty(&status_uri), "#delete"].concat())
        .attr("type", "Delete")
        .attr(
            "actor",
            opt(&ctx.uri_for(&Target::Account(record.status.account.clone()))),
        )
        .attr(
            "to",
            Value::Array(vec![Value::String(PUBLIC_COLLECTION.into())]),
        )
        .one("object", tombstone(ctx, record))
}

#[derive(Debug, Clone)]
pub struct Flag {
    pub uri: Option<String>,
    pub actor_override: Option<AccountRef>,
    pub account: AccountRef,
    pub target_account: AccountRef,
    pub comment: Option<String>,
    pub statuses: Vec<StatusRef>,
    pub collections: Vec<CollectionRef>,
}

pub fn flag(ctx: &Ctx, record: &Flag) -> Doc {
    let actor_account = record.actor_override.as_ref().unwrap_or(&record.account);

    let mut object = vec![opt(
        &ctx.uri_for(&Target::Account(record.target_account.clone()))
    )];
    object.extend(
        record
            .statuses
            .iter()
            .map(|status| opt(&ctx.uri_for(&Target::Status(status.clone())))),
    );
    object.extend(
        record
            .collections
            .iter()
            .map(|collection| opt(&ctx.uri_for(&collection.target()))),
    );

    Doc::new()
        .attr(
            "id",
            opt(&ctx.uri_for(&Target::Flag {
                uri: record.uri.clone(),
            })),
        )
        .attr("type", "Flag")
        .attr(
            "actor",
            opt(&ctx.uri_for(&Target::Account(actor_account.clone()))),
        )
        .attr("content", opt(&record.comment))
        .attr("object", Value::Array(object))
}

#[derive(Debug, Clone)]
pub struct Vote {
    pub uri: Option<String>,
    pub id: i64,
    pub account: AccountRef,
    pub choice: String,
    pub poll_options: Vec<String>,
    pub poll_status: StatusRef,
    pub poll_account: AccountRef,
}

impl Vote {
    fn account_uri(&self, ctx: &Ctx) -> Option<String> {
        ctx.uri_for(&Target::Account(self.account.clone()))
    }

    fn poll_account_uri(&self, ctx: &Ctx) -> Option<String> {
        ctx.uri_for(&Target::Account(self.poll_account.clone()))
    }

    fn choice_index(&self) -> i64 {
        crate::vendor::ruby_coerce::to_i(&self.choice)
    }

    fn option_name(&self) -> Value {
        let index = self.choice_index();
        let length = self.poll_options.len() as i64;
        let resolved = if index < 0 { length + index } else { index };

        if resolved < 0 || resolved >= length {
            Value::Null
        } else {
            Value::String(self.poll_options[resolved as usize].clone())
        }
    }
}

pub fn vote_note(ctx: &Ctx, record: &Vote) -> Doc {
    let account_uri = record.account_uri(ctx);
    let vote_uri = ctx.uri_for(&Target::Unroutable {
        local: record.account.local,
        uri: record.uri.clone(),
    });
    let id = vote_uri
        .unwrap_or_else(|| [or_empty(&account_uri), "#votes/", &record.id.to_string()].concat());

    Doc::new()
        .attr("id", id)
        .attr("type", "Note")
        .attr("name", record.option_name())
        .attr("attributed_to", opt(&account_uri))
        .attr(
            "in_reply_to",
            opt(&ctx.uri_for(&Target::Status(record.poll_status.clone()))),
        )
        .attr("to", opt(&record.poll_account_uri(ctx)))
}

pub fn vote(ctx: &Ctx, record: &Vote) -> Doc {
    let account_uri = record.account_uri(ctx);

    Doc::new()
        .attr(
            "id",
            [
                or_empty(&account_uri),
                "#votes/",
                &record.id.to_string(),
                "/activity",
            ]
            .concat(),
        )
        .attr("type", "Create")
        .attr("actor", opt(&account_uri))
        .attr("to", opt(&record.poll_account_uri(ctx)))
        .one("object", vote_note(ctx, record))
}

#[derive(Debug, Clone)]
pub struct Audience {
    pub facts: tag_manager::LoadedStatusAudience,
    pub accounts: Vec<AccountRef>,
}

impl Default for Audience {
    fn default() -> Self {
        Self {
            facts: tag_manager::LoadedStatusAudience {
                visibility: crate::models::status::Visibility::Public,
                account_id: 0,
                account_silenced: false,
                reblog_account_id: None,
                mentions: Vec::new(),
                silenced_followers: Vec::new(),
                follow_requesters: Vec::new(),
            },
            accounts: Vec::new(),
        }
    }
}

pub fn blank_status_ref() -> StatusRef {
    StatusRef::default()
}

impl Audience {
    fn lookup(&self, id: i64) -> Option<AccountRef> {
        self.accounts
            .iter()
            .find(|account| account.id == id)
            .cloned()
    }

    fn to(&self, ctx: &Ctx) -> Value {
        json!(ctx
            .uris
            .audience_uris(&self.facts.to(), |id| self.lookup(id)))
    }

    fn cc(&self, ctx: &Ctx) -> Value {
        json!(ctx
            .uris
            .audience_uris(&self.facts.cc(), |id| self.lookup(id)))
    }
}

#[derive(Debug, Clone)]
pub struct StatusActivity {
    pub status: StatusRef,
    pub created_at: i64,
    pub audience: Audience,
    pub note: Option<Doc>,
}

impl StatusActivity {
    fn account_uri(&self, ctx: &Ctx) -> Option<String> {
        ctx.uri_for(&Target::Account(self.status.account.clone()))
    }

    fn activity_uri(&self, ctx: &Ctx) -> Option<String> {
        ctx.uris.activity_uri_for(&self.status).ok()
    }
}

pub fn create_note(ctx: &Ctx, record: &StatusActivity) -> Doc {
    Doc::new()
        .attr("id", opt(&record.activity_uri(ctx)))
        .attr("type", "Create")
        .attr("actor", opt(&record.account_uri(ctx)))
        .attr("published", iso8601(record.created_at))
        .attr("to", record.audience.to(ctx))
        .attr("cc", record.audience.cc(ctx))
        .one_or_null("object", record.note.clone())
}

#[derive(Debug, Clone)]
pub struct UpdateNote {
    pub activity: StatusActivity,
    pub edited_at: EditedAt,
}

#[derive(Debug, Clone, Copy)]
pub enum EditedAt {
    Time(i64),
    DateTime(i64),
}

impl EditedAt {
    fn epoch(self) -> i64 {
        match self {
            EditedAt::Time(seconds) | EditedAt::DateTime(seconds) => seconds,
        }
    }

    fn iso8601(self) -> String {
        match self {
            EditedAt::Time(seconds) => iso8601(seconds),
            EditedAt::DateTime(seconds) => {
                ruby_datetime::datetime_iso8601(seconds).unwrap_or_default()
            }
        }
    }
}

pub fn update_note(ctx: &Ctx, record: &UpdateNote) -> Doc {
    let status_uri = ctx.uri_for(&Target::Status(record.activity.status.clone()));

    Doc::new()
        .attr(
            "id",
            [
                or_empty(&status_uri),
                "#updates/",
                &record.edited_at.epoch().to_string(),
            ]
            .concat(),
        )
        .attr("type", "Update")
        .attr("actor", opt(&record.activity.account_uri(ctx)))
        .attr("published", record.edited_at.iso8601())
        .attr("to", record.activity.audience.to(ctx))
        .attr("cc", record.activity.audience.cc(ctx))
        .one_or_null("object", record.activity.note.clone())
}

#[derive(Debug, Clone)]
pub struct Announce {
    pub activity: StatusActivity,
    pub allow_inlining: bool,
    pub boosted_own_status: bool,
    pub proper_is_private: bool,
    pub is_local: bool,
    pub proper: StatusRef,
}

impl Announce {
    fn inlines(&self) -> bool {
        self.allow_inlining && self.boosted_own_status && self.proper_is_private && self.is_local
    }
}

pub fn announce_note(ctx: &Ctx, record: &Announce) -> Doc {
    let doc = Doc::new()
        .attr("id", opt(&record.activity.activity_uri(ctx)))
        .attr("type", "Announce")
        .attr("actor", opt(&record.activity.account_uri(ctx)))
        .attr("published", iso8601(record.activity.created_at))
        .attr("to", record.activity.audience.to(ctx))
        .attr("cc", record.activity.audience.cc(ctx));

    match (record.inlines(), &record.activity.note) {
        (true, Some(note)) => doc.one("object", note.clone()),
        _ => doc.raw(
            "object",
            opt(&ctx.uri_for(&Target::Status(record.proper.clone()))),
        ),
    }
}

pub fn undo_announce(ctx: &Ctx, record: &Announce) -> Doc {
    let inner = announce_note(
        ctx,
        &Announce {
            allow_inlining: false,
            ..record.clone()
        },
    );
    let account_uri = record.activity.account_uri(ctx);

    Doc::new()
        .attr(
            "id",
            [
                or_empty(&account_uri),
                "#announces/",
                &record.activity.status.id.to_string(),
                "/undo",
            ]
            .concat(),
        )
        .attr("type", "Undo")
        .attr("actor", opt(&account_uri))
        .attr(
            "to",
            Value::Array(vec![Value::String(PUBLIC_COLLECTION.into())]),
        )
        .one("object", inner)
}

fn update_wrapper(
    subject_uri: &Option<String>,
    updated_at_epoch: i64,
    actor_uri: &Option<String>,
    to: Value,
    cc: Option<Value>,
    object: Doc,
) -> Doc {
    let doc = Doc::new()
        .attr(
            "id",
            [
                or_empty(subject_uri),
                "#updates/",
                &updated_at_epoch.to_string(),
            ]
            .concat(),
        )
        .attr("type", "Update")
        .attr("actor", opt(actor_uri))
        .attr("to", to);

    let doc = match cc {
        Some(cc) => doc.attr("cc", cc),
        None => doc,
    };

    doc.one("object", object)
}

fn public_only() -> Value {
    Value::Array(vec![Value::String(PUBLIC_COLLECTION.into())])
}

#[derive(Debug, Clone)]
pub struct UpdateActor {
    pub account: AccountRef,
    pub updated_at: i64,
    pub object: Doc,
}

pub fn update_actor(ctx: &Ctx, record: &UpdateActor) -> Doc {
    let uri = ctx.uri_for(&Target::Account(record.account.clone()));

    update_wrapper(
        &uri,
        record.updated_at,
        &uri,
        public_only(),
        None,
        record.object.clone(),
    )
}

#[derive(Debug, Clone)]
pub struct UpdatePoll {
    pub status: StatusRef,
    pub poll_updated_at: i64,
    pub audience: Audience,
    pub object: Doc,
}

pub fn update_poll(ctx: &Ctx, record: &UpdatePoll) -> Doc {
    update_wrapper(
        &ctx.uri_for(&Target::Status(record.status.clone())),
        record.poll_updated_at,
        &ctx.uri_for(&Target::Account(record.status.account.clone())),
        record.audience.to(ctx),
        Some(record.audience.cc(ctx)),
        record.object.clone(),
    )
}

#[derive(Debug, Clone)]
pub struct UpdateFeaturedCollection {
    pub collection: CollectionRef,
    pub updated_at: i64,
    pub object: Doc,
}

pub fn update_featured_collection(ctx: &Ctx, record: &UpdateFeaturedCollection) -> Doc {
    update_wrapper(
        &ctx.uri_for(&record.collection.target()),
        record.updated_at,
        &ctx.uri_for(&Target::Account(record.collection.account.clone())),
        public_only(),
        None,
        record.object.clone(),
    )
}

#[derive(Debug, Clone)]
pub struct QuoteRecord {
    pub id: i64,
    pub activity_uri: Option<String>,
    pub account: AccountRef,
    pub quoted_account: Option<AccountRef>,
    pub quoted_account_id: Option<i64>,
    pub quoted_status: Option<StatusRef>,
    pub status: StatusRef,
    pub allow_post_inlining: bool,
    pub status_note: Option<Doc>,
    pub approval_uri: Option<String>,
    pub approved: bool,
}

impl QuoteRecord {
    fn quote_ref(&self) -> QuoteRef {
        QuoteRef {
            id: self.id,
            quoted_account: self.quoted_account.clone(),
            quoted_account_id: self.quoted_account_id,
            approval_uri: self.approval_uri.clone(),
            accepted: self.approved,
        }
    }

    fn quoted_account_uri(&self, ctx: &Ctx) -> Option<String> {
        let account = self.quoted_account.clone()?;
        ctx.uri_for(&Target::Account(account))
    }

    fn quoted_status_uri(&self, ctx: &Ctx) -> Option<String> {
        let status = self.quoted_status.clone()?;
        ctx.uri_for(&Target::Status(status))
    }

    fn approval_uri_for(&self, ctx: &Ctx, check_approval: bool) -> Option<String> {
        ctx.uris.approval_uri_for(&self.quote_ref(), check_approval)
    }
}

pub fn quote_request(ctx: &Ctx, record: &QuoteRecord) -> Doc {
    let doc = Doc::new()
        .extension("quote_requests")
        .attr("id", opt(&record.activity_uri))
        .attr("type", "QuoteRequest")
        .attr(
            "actor",
            opt(&ctx.uri_for(&Target::Account(record.account.clone()))),
        )
        .attr("object", opt(&record.quoted_status_uri(ctx)));

    match (
        record.allow_post_inlining && record.status.local,
        &record.status_note,
    ) {
        (true, Some(note)) => doc.one("instrument", note.clone()),
        _ => doc.raw(
            "instrument",
            opt(&ctx.uri_for(&Target::Status(record.status.clone()))),
        ),
    }
}

pub fn accept_quote_request(ctx: &Ctx, record: &QuoteRecord) -> Doc {
    let quoted_account_uri = record.quoted_account_uri(ctx);

    Doc::new()
        .attr(
            "id",
            [
                or_empty(&quoted_account_uri),
                "#accepts/quote_requests/",
                &record.id.to_string(),
            ]
            .concat(),
        )
        .attr("type", "Accept")
        .attr("actor", opt(&quoted_account_uri))
        .attr("result", opt(&record.approval_uri_for(ctx, true)))
        .one("object", quote_request(ctx, record))
}

pub fn reject_quote_request(ctx: &Ctx, record: &QuoteRecord) -> Doc {
    let quoted_account_uri = record.quoted_account_uri(ctx);

    Doc::new()
        .attr(
            "id",
            [
                or_empty(&quoted_account_uri),
                "#rejects/quote_requests/",
                &record.id.to_string(),
            ]
            .concat(),
        )
        .attr("type", "Reject")
        .attr("actor", opt(&quoted_account_uri))
        .one("object", quote_request(ctx, record))
}

pub fn quote_authorization(ctx: &Ctx, record: &QuoteRecord, force_approval_id: bool) -> Doc {
    Doc::new()
        .extension("quote_authorizations")
        .attr("id", opt(&record.approval_uri_for(ctx, !force_approval_id)))
        .attr("type", "QuoteAuthorization")
        .attr("attributed_to", opt(&record.quoted_account_uri(ctx)))
        .attr(
            "interacting_object",
            opt(&ctx.uri_for(&Target::Status(record.status.clone()))),
        )
        .attr("interaction_target", opt(&record.quoted_status_uri(ctx)))
}

pub fn delete_quote_authorization(ctx: &Ctx, record: &QuoteRecord) -> Doc {
    Doc::new()
        .attr(
            "id",
            [or_empty(&record.approval_uri_for(ctx, false)), "#delete"].concat(),
        )
        .attr("type", "Delete")
        .attr("actor", opt(&record.quoted_account_uri(ctx)))
        .attr(
            "to",
            Value::Array(vec![Value::String(PUBLIC_COLLECTION.into())]),
        )
        .one("object", quote_authorization(ctx, record, false))
}

#[derive(Debug, Clone)]
pub struct FeatureRecord {
    pub id: i64,
    pub activity_uri: Option<String>,
    pub account: AccountRef,
    pub account_id: i64,
    pub collection: CollectionRef,
}

impl FeatureRecord {
    fn account_uri(&self, ctx: &Ctx) -> Option<String> {
        ctx.uri_for(&Target::Account(self.account.clone()))
    }

    fn collection_account_uri(&self, ctx: &Ctx) -> Option<String> {
        ctx.uri_for(&Target::Account(self.collection.account.clone()))
    }

    fn authorization_url(&self, ctx: &Ctx) -> String {
        ctx.routes
            .ap_account_feature_authorization_url(self.account_id, self.id)
    }
}

pub fn feature_request(ctx: &Ctx, record: &FeatureRecord) -> Doc {
    Doc::new()
        .extension("feature_requests")
        .attr("id", opt(&record.activity_uri))
        .attr("type", "FeatureRequest")
        .attr("instrument", opt(&ctx.uri_for(&record.collection.target())))
        .attr("object", opt(&record.account_uri(ctx)))
}

pub fn accept_feature_request(ctx: &Ctx, record: &FeatureRecord) -> Doc {
    let account_uri = record.account_uri(ctx);

    Doc::new()
        .attr(
            "id",
            [
                or_empty(&account_uri),
                "#accepts/feature_requests/",
                &record.id.to_string(),
            ]
            .concat(),
        )
        .attr("type", "Accept")
        .attr("actor", opt(&account_uri))
        .attr("to", opt(&record.collection_account_uri(ctx)))
        .attr("result", record.authorization_url(ctx))
        .raw("object", opt(&record.activity_uri))
}

pub fn reject_feature_request(ctx: &Ctx, record: &FeatureRecord) -> Doc {
    let account_uri = record.account_uri(ctx);

    Doc::new()
        .attr(
            "id",
            [
                or_empty(&account_uri),
                "#rejects/feature_requests/",
                &record.id.to_string(),
            ]
            .concat(),
        )
        .attr("type", "Reject")
        .attr("actor", opt(&account_uri))
        .attr("to", opt(&record.collection_account_uri(ctx)))
        .raw("object", opt(&record.activity_uri))
}

pub fn feature_authorization(ctx: &Ctx, record: &FeatureRecord) -> Doc {
    Doc::new()
        .extension("feature_authorizations")
        .attr("id", record.authorization_url(ctx))
        .attr("type", "FeatureAuthorization")
        .attr(
            "interacting_object",
            opt(&ctx.uri_for(&record.collection.target())),
        )
        .attr("interaction_target", opt(&record.account_uri(ctx)))
}

pub fn delete_feature_authorization(ctx: &Ctx, record: &FeatureRecord) -> Doc {
    Doc::new()
        .attr("id", format!("{}#delete", record.authorization_url(ctx)))
        .attr("type", "Delete")
        .attr("actor", opt(&record.account_uri(ctx)))
        .attr(
            "to",
            Value::Array(vec![Value::String(PUBLIC_COLLECTION.into())]),
        )
        .one("object", feature_authorization(ctx, record))
}

#[derive(Debug, Clone)]
pub struct FeaturedCollection {
    pub collection: CollectionRef,
    pub name: Option<String>,
    pub description: Option<String>,
    pub language: Option<String>,
    pub sensitive: bool,
    pub discoverable: bool,
    pub created_at: i64,
    pub updated_at: i64,
    pub total_items: i64,
    pub topic: Option<Tag>,
    pub items: Vec<FeaturedItem>,
}

pub fn featured_collection(ctx: &Ctx, record: &FeaturedCollection) -> Doc {
    let language_present = !is_nil_or_blank(record.language.as_deref());
    let target = record.collection.target();

    let doc = Doc::new()
        .extension("discoverable")
        .extension("featured_collections")
        .extension("hashtag")
        .extension("sensitive")
        .attr("id", opt(&ctx.uri_for(&target)))
        .attr("type", "FeaturedCollection")
        .attr("total_items", record.total_items)
        .attr("name", opt(&record.name))
        .attr(
            "attributed_to",
            opt(&ctx.uri_for(&Target::Account(record.collection.account.clone()))),
        )
        .attr("url", opt(&ctx.uris.url_for(&target)))
        .attr("sensitive", record.sensitive)
        .attr("discoverable", record.discoverable)
        .attr("published", iso8601(record.created_at))
        .attr("updated", iso8601(record.updated_at));

    let doc = if language_present {
        doc.attr(
            "summary_map",
            json!({ record.language.clone().unwrap_or_default(): opt(&record.description) }),
        )
    } else {
        doc.attr("summary", opt(&record.description))
    };

    doc.one_or_null("topic", record.topic.as_ref().map(|t| tag(ctx, t)))
        .many(
            "ordered_items",
            record
                .items
                .iter()
                .map(|item| Assoc::One(Box::new(featured_item(ctx, item))))
                .collect(),
        )
}

pub fn add_featured_collection(ctx: &Ctx, record: &FeaturedCollection) -> Doc {
    Doc::new()
        .attr("type", "Add")
        .attr(
            "actor",
            opt(&ctx.uri_for(&Target::Account(record.collection.account.clone()))),
        )
        .attr(
            "target",
            ctx.routes
                .ap_account_featured_collections_url(record.collection.account_id),
        )
        .one("object", featured_collection(ctx, record))
}

pub fn outbox_serializer_for(class_name: &str, is_reblog: bool) -> Option<&'static str> {
    if class_name == "Status" {
        return Some(if is_reblog {
            "ActivityPub::AnnounceNoteSerializer"
        } else {
            "ActivityPub::CreateNoteSerializer"
        });
    }

    serializer_for(class_name)
}

#[derive(Debug, Clone)]
pub enum Node {
    Text(String),
    Document(Doc),
    Null,
}

impl Node {
    fn present(&self) -> bool {
        match self {
            Node::Text(text) => is_present(text),
            Node::Document(_) => true,
            Node::Null => false,
        }
    }
}

pub fn serializer_for(class_name: &str) -> Option<&'static str> {
    match class_name {
        "Status" => Some("ActivityPub::NoteSerializer"),
        "FeaturedTag" => Some("ActivityPub::HashtagSerializer"),
        "ActivityPub::CollectionPresenter" => Some("ActivityPub::CollectionSerializer"),
        "Collection" => Some("ActivityPub::FeaturedCollectionSerializer"),
        "String" => Some("ActivityPub::CollectionSerializer::StringSerializer"),
        _ => None,
    }
}

fn node_value(node: &Node) -> Assoc {
    match node {
        Node::Text(text) => Assoc::Raw(Value::String(text.clone())),
        Node::Document(doc) => Assoc::One(Box::new(doc.clone())),
        Node::Null => Assoc::Raw(Value::Null),
    }
}

pub fn collection(record: &Collection) -> Doc {
    let mut doc = Doc::new()
        .attr_if(
            !is_nil_or_blank(record.id.as_deref()),
            "id",
            opt(&record.id),
        )
        .attr("type", record.type_name())
        .attr_if(
            record.size.is_some(),
            "total_items",
            record.size.map_or(Value::Null, Value::from),
        )
        .attr_if(
            !is_nil_or_blank(record.next.as_deref()),
            "next",
            opt(&record.next),
        )
        .attr_if(
            !is_nil_or_blank(record.prev.as_deref()),
            "prev",
            opt(&record.prev),
        )
        .attr_if(
            !is_nil_or_blank(record.part_of.as_deref()),
            "part_of",
            opt(&record.part_of),
        );

    for (key, node) in [("first", &record.first), ("last", &record.last)] {
        if let Some(node) = node {
            if node.present() {
                doc.associations.push((key, node_value(node)));
            }
        }
    }

    if record.items.is_some() || record.is_page() {
        let key = if record.ordered {
            "ordered_items"
        } else {
            "items"
        };

        match &record.items {
            Some(items) => doc
                .associations
                .push((key, Assoc::Many(items.iter().map(node_value).collect()))),
            None => doc.associations.push((key, Assoc::Raw(Value::Null))),
        }
    }

    doc
}

#[derive(Debug, Clone)]
pub struct MediaAttachment {
    pub local: bool,
    pub asset_url: String,
    pub remote_url: Option<String>,
    pub description: Option<String>,
    pub file_content_type: String,
    pub blurhash: Option<String>,
    pub meta: Option<Value>,
    pub thumbnail: Option<Image>,
}

fn dig_original<'a>(meta: &'a Option<Value>, key: &str) -> Option<&'a Value> {
    meta.as_ref()?
        .as_object()?
        .get("original")?
        .as_object()?
        .get(key)
}

fn duration_iso8601(value: &Value) -> String {
    match value {
        Value::Number(number) => {
            if let Some(integer) = number.as_i64() {
                format!("PT{integer}S")
            } else if let Some(float) = number.as_f64() {
                format!("PT{float}S")
            } else {
                format!("PT{number}S")
            }
        }
        other => format!("PT{other}S"),
    }
}

pub fn media_attachment(ctx: &Ctx, record: &MediaAttachment) -> Doc {
    let url = if record.local {
        Value::String(ctx.full_asset_url(&record.asset_url))
    } else {
        opt(&record.remote_url)
    };

    let mut doc = Doc::new()
        .extension("blurhash")
        .extension("focal_point")
        .attr("type", "Document")
        .attr("media_type", record.file_content_type.clone())
        .attr("url", url)
        .attr("name", opt(&record.description))
        .attr("blurhash", opt(&record.blurhash));

    if let Some(focus) = record
        .meta
        .as_ref()
        .and_then(Value::as_object)
        .and_then(|map| map.get("focus"))
        .and_then(Value::as_object)
    {
        doc = doc.attr(
            "focal_point",
            Value::Array(vec![
                focus.get("x").cloned().unwrap_or(Value::Null),
                focus.get("y").cloned().unwrap_or(Value::Null),
            ]),
        );
    }

    for (key, name) in [("width", "width"), ("height", "height")] {
        let value = dig_original(&record.meta, key).cloned();
        if value
            .as_ref()
            .is_some_and(crate::app::helpers::json_ld_helper::present)
        {
            doc = doc.attr(name, value.unwrap_or(Value::Null));
        }
    }

    let duration = dig_original(&record.meta, "duration").cloned();
    if duration
        .as_ref()
        .is_some_and(crate::app::helpers::json_ld_helper::present)
    {
        doc = doc.attr(
            "duration",
            duration_iso8601(&duration.unwrap_or(Value::Null)),
        );
    }

    match &record.thumbnail {
        Some(thumbnail) => doc.one("icon", image(ctx, thumbnail)),
        None => doc,
    }
}

pub fn preview_link(url: &str) -> Doc {
    Doc::new().attr("type", "Link").attr("href", url)
}

#[derive(Debug, Clone)]
pub struct Mention {
    pub account: AccountRef,
    pub acct: String,
}

pub fn mention(ctx: &Ctx, record: &Mention) -> Doc {
    Doc::new()
        .attr("type", "Mention")
        .attr(
            "href",
            opt(&ctx.uri_for(&Target::Account(record.account.clone()))),
        )
        .attr("name", format!("@{}", record.acct))
}

#[derive(Debug, Clone)]
pub struct Tag {
    pub name: String,
}

pub fn tag(ctx: &Ctx, record: &Tag) -> Doc {
    Doc::new()
        .extension("hashtag")
        .attr("type", "Hashtag")
        .attr("href", ctx.routes.tag_url(&record.name))
        .attr("name", format!("#{}", record.name))
}

#[derive(Debug, Clone)]
pub struct PollOption {
    pub title: Option<String>,
    pub votes_count: Option<i64>,
}

pub fn poll_option(record: &PollOption) -> Doc {
    Doc::new()
        .attr("type", "Note")
        .attr("name", opt(&record.title))
        .one(
            "replies",
            Doc::new().attr("type", "Collection").attr(
                "total_items",
                record.votes_count.map_or(Value::Null, Value::from),
            ),
        )
}

#[derive(Debug, Clone)]
pub struct Conversation {
    pub id: i64,
    pub created_at_date: String,
    pub reference: ConversationRef,
}

impl Conversation {
    fn has_uri(&self) -> bool {
        self.reference
            .uri
            .as_deref()
            .is_some_and(|uri| !is_blank(uri))
    }
}

#[derive(Debug, Clone)]
pub struct Note {
    pub status: StatusRef,
    pub created_at: i64,
    pub created_at_date: String,
    pub poll: Option<Poll>,
    pub spoiler_text: Option<String>,
    pub is_reply: bool,
    pub thread: Option<Thread>,
    pub audience: Audience,
    pub account_sensitized: bool,
    pub sensitive: bool,
    pub conversation: Option<Conversation>,
    pub content: String,
    pub language: Option<String>,
    pub edited: bool,
    pub edited_at: Option<i64>,
    pub media_attachments: Vec<MediaAttachment>,
    pub preview_links: Vec<String>,
    pub tags: Vec<Doc>,
    pub self_replies: Vec<SelfReply>,
    pub favourites_count: i64,
    pub reblogs_count: i64,
    pub quote: Option<Quote>,
    pub interaction_policy: InteractionPolicy,
}

impl Default for Note {
    fn default() -> Self {
        Self {
            status: blank_status_ref(),
            created_at: 0,
            created_at_date: String::new(),
            poll: None,
            spoiler_text: None,
            is_reply: false,
            thread: None,
            audience: Audience::default(),
            account_sensitized: false,
            sensitive: false,
            conversation: None,
            content: String::new(),
            language: None,
            edited: false,
            edited_at: None,
            media_attachments: Vec::new(),
            preview_links: Vec::new(),
            tags: Vec::new(),
            self_replies: Vec::new(),
            favourites_count: 0,
            reblogs_count: 0,
            quote: None,
            interaction_policy: InteractionPolicy::default(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct SelfReply {
    pub id: i64,
    pub uri: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Thread {
    pub status: StatusRef,
    pub created_at_date: String,
}

#[derive(Debug, Clone, Default)]
pub struct Poll {
    pub multiple: bool,
    pub expires_at: Option<i64>,
    pub expired: bool,
    pub voters_count: Option<i64>,
    pub options: Vec<PollOption>,
}

#[derive(Debug, Clone)]
pub struct Quote {
    pub quoted_status: Option<StatusRef>,
    pub reference: QuoteRef,
}

#[derive(Debug, Clone, Default)]
pub struct InteractionPolicy {
    pub public: bool,
    pub followers: bool,
    pub following: bool,
}

impl Note {
    fn in_reply_to(&self, ctx: &Ctx) -> Value {
        let Some(thread) = self.thread.as_ref().filter(|_| self.is_reply) else {
            return Value::Null;
        };
        let ap_uri = ctx.uri_for(&Target::Status(thread.status.clone()));

        match thread.status.uri.as_deref() {
            None => opt(&ap_uri),
            Some(uri) if uri.starts_with("http") => opt(&ap_uri),
            Some(_) => opt(&thread.status.url),
        }
    }

    fn account_uri(&self, ctx: &Ctx) -> Option<String> {
        ctx.uri_for(&Target::Account(self.status.account.clone()))
    }

    fn conversation_ap_uri(&self, ctx: &Ctx) -> Option<String> {
        let conversation = self.conversation.as_ref()?;
        ctx.uri_for(&Target::Conversation(conversation.reference.clone()))
    }

    fn conversation_value(&self, ctx: &Ctx) -> Value {
        let Some(conversation) = &self.conversation else {
            return Value::Null;
        };

        if conversation.has_uri() {
            return opt(&conversation.reference.uri);
        }

        match self.conversation_ap_uri(ctx) {
            Some(uri) => Value::String(uri),
            None => Value::String(ctx.ostatus.unique_tag(
                &conversation.created_at_date,
                conversation.id,
                "Conversation",
            )),
        }
    }

    fn context_value(&self, ctx: &Ctx) -> Value {
        if self.conversation.is_none() {
            return Value::Null;
        }
        let ap_uri = self.conversation_ap_uri(ctx);

        if crate::app::helpers::json_ld_helper::unsupported_uri_scheme(ap_uri.as_deref()) {
            Value::Null
        } else {
            opt(&ap_uri)
        }
    }

    fn atom_uri(&self, ctx: &Ctx) -> Option<String> {
        if !self.status.local {
            return None;
        }
        ctx.ostatus.uri_for(
            &ctx.routes,
            &ostatus::Target::Status {
                local: self.status.local,
                uri: self.status.uri.as_deref(),
                id: self.status.id,
                created_at: &self.created_at_date,
            },
        )
    }

    fn interaction_policy_value(&self, ctx: &Ctx) -> Value {
        let policy = &self.interaction_policy;
        let account = &self.status.account;
        let mut approved: Vec<Value> = Vec::new();

        if policy.public {
            approved.push(Value::String(PUBLIC_COLLECTION.to_owned()));
        }
        if policy.followers {
            approved.push(opt(&ctx.uris.followers_uri_for(account).ok().flatten()));
        }
        if policy.following {
            approved.push(opt(&ctx.uris.following_uri_for(account).ok()));
        }
        if approved.is_empty() {
            approved.push(opt(&self.account_uri(ctx)));
        }

        json!({ "canQuote": { "automaticApproval": Value::Array(approved) } })
    }
}

pub fn note(ctx: &Ctx, record: &Note) -> Doc {
    let status_target = Target::Status(record.status.clone());
    let quoted_status_uri = record
        .quote
        .as_ref()
        .and_then(|quote| quote.quoted_status.clone())
        .and_then(|status| ctx.uri_for(&Target::Status(status)));

    let mut doc = Doc::new()
        .extension("atom_uri")
        .extension("conversation")
        .extension("sensitive")
        .extension("voters_count")
        .extension("quotes")
        .extension("interaction_policies")
        .attr("id", opt(&ctx.uri_for(&status_target)))
        .attr(
            "type",
            if record.poll.is_some() {
                "Question"
            } else {
                "Note"
            },
        )
        .attr(
            "summary",
            if !is_nil_or_blank(record.spoiler_text.as_deref()) {
                opt(&record.spoiler_text)
            } else {
                Value::Null
            },
        )
        .attr("in_reply_to", record.in_reply_to(ctx))
        .attr("published", iso8601(record.created_at))
        .attr("url", opt(&ctx.uris.url_for(&status_target)))
        .attr("attributed_to", opt(&record.account_uri(ctx)))
        .attr("to", record.audience.to(ctx))
        .attr("cc", record.audience.cc(ctx))
        .attr("sensitive", record.account_sensitized || record.sensitive)
        .attr("atom_uri", opt(&record.atom_uri(ctx)))
        .attr(
            "in_reply_to_atom_uri",
            match self_thread(record) {
                Some(thread) => opt(&ctx.ostatus.uri_for(
                    &ctx.routes,
                    &ostatus::Target::Status {
                        local: thread.status.local,
                        uri: thread.status.uri.as_deref(),
                        id: thread.status.id,
                        created_at: &thread.created_at_date,
                    },
                )),
                None => Value::Null,
            },
        )
        .attr("conversation", record.conversation_value(ctx))
        .attr("context", record.context_value(ctx))
        .attr("content", record.content.clone());

    if !is_nil_or_blank(record.language.as_deref()) {
        doc = doc.attr(
            "content_map",
            json!({ record.language.clone().unwrap_or_default(): record.content.clone() }),
        );
    }
    if record.edited {
        doc = doc.attr(
            "updated",
            record
                .edited_at
                .map_or(Value::Null, |at| json!(iso8601(at))),
        );
    }

    if let Some(poll) = &record.poll {
        let expires_at = poll.expires_at.map_or(Value::Null, |at| json!(iso8601(at)));
        if poll.expires_at.is_some() {
            doc = doc.attr("end_time", expires_at.clone());
        }
        if poll.expired {
            doc = doc.attr("closed", expires_at);
        }
        if let Some(count) = poll.voters_count {
            doc = doc.attr("voters_count", count);
        }
    }

    if let Some(quote) = &record.quote {
        let value = match &quoted_status_uri {
            Some(uri) => Value::String(uri.clone()),
            None => json!({ "type": "Tombstone" }),
        };

        doc = doc.attr("quote", value.clone());

        if quote.quoted_status.is_some() {
            doc = doc
                .attr("_misskey_quote", value.clone())
                .attr("quote_uri", value);
        }

        let approval_uri = ctx.uris.approval_uri_for(&quote.reference, true);
        if !is_nil_or_blank(approval_uri.as_deref()) {
            doc = doc.attr("quote_authorization", opt(&approval_uri));
        }
    }

    doc = doc.attr("interaction_policy", record.interaction_policy_value(ctx));

    let attachments = record
        .media_attachments
        .iter()
        .map(|attachment| Assoc::One(Box::new(media_attachment(ctx, attachment))))
        .chain(
            record
                .preview_links
                .iter()
                .map(|url| Assoc::One(Box::new(preview_link(url)))),
        )
        .collect();

    doc = doc.many("attachment", attachments).many(
        "tag",
        record
            .tags
            .iter()
            .map(|tag| Assoc::One(Box::new(tag.clone())))
            .collect(),
    );

    if record.status.account.local {
        let replies_uri = |page| ctx.uris.replies_uri_for(&record.status, page).ok();
        let last_id = record.self_replies.last().map(|reply| reply.id);

        doc = doc
            .one(
                "replies",
                collection(&Collection {
                    id: replies_uri(tag_manager::RepliesPage::None),
                    first: Some(Node::Document(collection(&Collection {
                        part_of: replies_uri(tag_manager::RepliesPage::None),
                        items: Some(
                            record
                                .self_replies
                                .iter()
                                .map(|reply| match &reply.uri {
                                    Some(uri) => Node::Text(uri.clone()),
                                    None => Node::Null,
                                })
                                .collect(),
                        ),
                        next: replies_uri(match last_id {
                            Some(id) => tag_manager::RepliesPage::MinId(id),
                            None => tag_manager::RepliesPage::OnlyOtherAccounts,
                        }),
                        ..Default::default()
                    }))),
                    ..Default::default()
                }),
            )
            .one(
                "likes",
                collection(&Collection {
                    id: ctx.uris.likes_uri_for(&record.status).ok(),
                    size: Some(record.favourites_count),
                    ..Default::default()
                }),
            )
            .one(
                "shares",
                collection(&Collection {
                    id: ctx.uris.shares_uri_for(&record.status).ok(),
                    size: Some(record.reblogs_count),
                    ..Default::default()
                }),
            );
    }

    if let Some(poll) = &record.poll {
        let key = if poll.multiple { "any_of" } else { "one_of" };
        doc = doc.many(
            key,
            poll.options
                .iter()
                .map(|option| Assoc::One(Box::new(poll_option(option))))
                .collect(),
        );
    }

    doc
}

fn self_thread(record: &Note) -> Option<&Thread> {
    record.thread.as_ref().filter(|_| record.is_reply)
}

#[derive(Debug, Clone)]
pub struct ProfileField {
    pub name: Option<String>,
    pub value: String,
}

pub fn profile_field(record: &ProfileField) -> Doc {
    Doc::new()
        .attr("type", "PropertyValue")
        .attr("name", opt(&record.name))
        .attr("value", record.value.clone())
}

#[derive(Debug, Clone, Default)]
pub struct Actor {
    pub account: AccountRef,
    pub webfinger: String,
    pub is_bot: bool,
    pub is_group: bool,
    pub unavailable: bool,
    pub display_name: Option<String>,
    pub locked: bool,
    pub discoverable: Option<bool>,
    pub indexable: Option<bool>,
    pub is_discoverable: bool,
    pub is_locked: bool,
    pub memorial: bool,
    pub show_featured: bool,
    pub show_media: bool,
    pub show_media_replies: bool,
    pub created_at: i64,
    pub summary: String,
    pub tags: Vec<Doc>,
    pub fields: Vec<ProfileField>,
    pub attribution_domains: Vec<String>,
    pub moved: bool,
    pub moved_to_account: Option<AccountRef>,
    pub also_known_as: Vec<String>,
    pub suspended: bool,
    pub avatar: Option<Image>,
    pub header: Option<Image>,
    pub public_key_uri: Option<String>,
    pub public_key_pem: String,
}

impl Actor {
    fn type_name(&self) -> &'static str {
        if self.account.instance_actor {
            "Application"
        } else if self.is_bot {
            "Service"
        } else if self.is_group {
            "Group"
        } else {
            "Person"
        }
    }

    fn target(&self) -> Target {
        Target::Account(self.account.clone())
    }

    fn followers_uri(&self, ctx: &Ctx) -> Option<String> {
        ctx.uris.followers_uri_for(&self.account).ok().flatten()
    }

    fn interaction_policy(&self, ctx: &Ctx) -> Value {
        let uri = if !self.is_discoverable {
            opt(&ctx.uri_for(&self.target()))
        } else if self.is_locked {
            opt(&self.followers_uri(ctx))
        } else {
            Value::String(PUBLIC_COLLECTION.to_owned())
        };

        json!({ "canFeature": { "automaticApproval": [uri] } })
    }
}

fn midnight_iso8601(seconds: i64) -> String {
    iso8601(seconds - seconds.rem_euclid(86_400))
}

pub fn actor(ctx: &Ctx, record: &Actor) -> Doc {
    let redacted = record.unavailable;
    let account = &record.account;

    let name = if redacted || is_nil_or_blank(record.display_name.as_deref()) {
        account.username.clone()
    } else {
        record.display_name.clone().unwrap_or_default()
    };

    let following_uri = ctx.uris.following_uri_for(account).ok();
    let inbox_uri = ctx.uris.inbox_uri_for(account).ok();
    let outbox_uri = ctx.uris.outbox_uri_for(account).ok();
    let featured_uri = ctx.uris.collection_uri_for(account, "featured").ok();
    let featured_tags_uri = ctx.uris.collection_uri_for(account, "tags").ok();

    let url = if account.instance_actor {
        Some(ctx.routes.about_more_url_instance_actor())
    } else {
        ctx.routes.short_account_url(&account.username)
    };

    let mut doc = Doc::new()
        .context("security")
        .context("webfinger")
        .extension("manually_approves_followers")
        .extension("featured")
        .extension("also_known_as")
        .extension("moved_to")
        .extension("property_value")
        .extension("discoverable")
        .extension("suspended")
        .extension("memorial")
        .extension("indexable")
        .extension("attribution_domains")
        .extension("profile_settings")
        .extension("interaction_policies")
        .extension("actor_featured_collections")
        .attr("id", opt(&ctx.uri_for(&record.target())))
        .attr("webfinger", record.webfinger.clone())
        .attr("type", record.type_name())
        .attr("following", opt(&following_uri))
        .attr("followers", opt(&record.followers_uri(ctx)))
        .attr("inbox", opt(&inbox_uri))
        .attr("outbox", opt(&outbox_uri))
        .attr("featured", opt(&featured_uri))
        .attr("featured_tags", opt(&featured_tags_uri))
        .attr("preferred_username", account.username.clone())
        .attr("name", name)
        .attr(
            "summary",
            if redacted {
                String::new()
            } else {
                record.summary.clone()
            },
        )
        .attr("url", opt(&url))
        .attr("manually_approves_followers", !redacted && record.locked)
        .attr(
            "discoverable",
            !redacted && record.discoverable.unwrap_or(false),
        )
        .attr("indexable", !redacted && record.indexable.unwrap_or(false))
        .attr("published", midnight_iso8601(record.created_at))
        .attr("memorial", record.memorial)
        .attr("show_featured", record.show_featured)
        .attr("show_media", record.show_media)
        .attr("show_replies_in_media", record.show_media_replies)
        .attr("interaction_policy", record.interaction_policy(ctx))
        .attr(
            "featured_collections",
            if account.instance_actor {
                Value::Null
            } else {
                Value::String(ctx.routes.ap_account_featured_collections_url(account.id))
            },
        );

    if record.moved && !redacted {
        doc = doc.attr(
            "moved_to",
            opt(&record
                .moved_to_account
                .clone()
                .and_then(|moved| ctx.uri_for(&Target::Account(moved)))),
        );
    }
    if !redacted && !record.also_known_as.is_empty() {
        doc = doc.attr("also_known_as", json!(record.also_known_as));
    }
    if record.suspended {
        doc = doc.attr("suspended", true);
    }
    if !record.attribution_domains.is_empty() {
        doc = doc.attr("attribution_domains", json!(record.attribution_domains));
    }

    let empty = Vec::new();
    let tags = if redacted { &empty } else { &record.tags };
    let fields: Vec<&ProfileField> = if redacted {
        Vec::new()
    } else {
        record.fields.iter().collect()
    };

    doc = doc
        .one(
            "public_key",
            public_key(
                ctx,
                &PublicKey {
                    account: account.clone(),
                    uri: record.public_key_uri.clone(),
                    public_key_pem: record.public_key_pem.clone(),
                },
            ),
        )
        .many(
            "tag",
            tags.iter()
                .map(|tag| Assoc::One(Box::new(tag.clone())))
                .collect(),
        )
        .many(
            "attachment",
            fields
                .iter()
                .map(|field| Assoc::One(Box::new(profile_field(field))))
                .collect(),
        )
        .one(
            "endpoints",
            Doc::new().attr("shared_inbox", ctx.routes.inbox_url()),
        );

    if !redacted {
        if let Some(avatar) = &record.avatar {
            doc = doc.one("icon", image(ctx, avatar));
        }
        if let Some(header) = &record.header {
            doc = doc.one("image", image(ctx, header));
        }
    }

    doc
}

#[derive(Debug, Clone)]
pub struct Context {
    pub id: Option<String>,
    pub attributed_to: Option<String>,
    pub first: Option<Collection>,
}

pub fn context(record: &Context) -> Doc {
    Doc::new()
        .attr("id", opt(&record.id))
        .attr("type", "Collection")
        .attr("attributed_to", opt(&record.attributed_to))
        .one_or_null("first", record.first.as_ref().map(collection))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attributes_precede_associations_whatever_the_declaration_order() {
        let doc = Doc::new()
            .one("early_assoc", Doc::new().attr("inner", 1))
            .attr("late_attr", "x");

        let rendered = render(&doc);
        let keys: Vec<&str> = rendered
            .as_object()
            .expect("object")
            .keys()
            .map(String::as_str)
            .collect();

        assert_eq!(keys, ["@context", "lateAttr", "earlyAssoc"]);
    }

    #[test]
    fn a_nil_association_emits_null_and_no_context() {
        let present = Doc::new().one("icon", Doc::new().extension("focal_point"));
        let absent = Doc::new().one_or_null("icon", None);

        assert!(render(&present)["@context"].is_array());
        assert_eq!(
            render(&absent)["@context"],
            "https://www.w3.org/ns/activitystreams"
        );
        assert_eq!(render(&absent)["icon"], Value::Null);
    }

    #[test]
    fn a_false_condition_omits_where_a_nil_value_nulls() {
        let doc = Doc::new().attr("a", Value::Null).attr_if(false, "b", "x");
        let rendered = render(&doc);

        assert_eq!(rendered["a"], Value::Null);
        assert!(!rendered.as_object().expect("object").contains_key("b"));
    }

    #[test]
    fn a_malformed_choice_indexes_zero_like_ruby() {
        let record = |choice: &str| Vote {
            uri: None,
            id: 1,
            account: AccountRef::default(),
            choice: choice.to_owned(),
            poll_options: vec!["red".into(), "green".into()],
            poll_status: blank_status_ref(),
            poll_account: AccountRef::default(),
        };

        assert_eq!(record("").option_name(), "red");
        assert_eq!(record("junk").option_name(), "red");
        assert_eq!(record(" 1x").option_name(), "green");
        assert_eq!(record("9").option_name(), Value::Null);
        assert_eq!(record("-1").option_name(), "green");
        assert_eq!(record("-3").option_name(), Value::Null);
    }
}
