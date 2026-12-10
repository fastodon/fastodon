use axum::extract::{Path, RawQuery, State};
use axum::response::Response;
use axum::routing::get;
use axum::Router;

use crate::app::controllers::activitypub::base_controller::{self, Options};
use crate::app::controllers::concerns::api::pagination;
use crate::app::controllers::concerns::api::pagination::param_truthy;
use crate::app::controllers::concerns::cache_concern;
use crate::app::presenters::activitypub_presenter::collection_presenter::{self, Collection};
use crate::app::presenters::activitypub_presenter::context_presenter::ContextPresenter;
use crate::app::serializers::ap_serializer::{self as ap, Node};
use crate::error::{AppError, AppResult};
use crate::models::conversation::Conversation;
use crate::models::status::StatusRow;
use crate::support::action_dispatch::request::RequestEnv;
use crate::AppState;

pub const DESCENDANTS_LIMIT: i64 = 60;

pub const EXPIRES_IN: i64 = 3 * 60;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/contexts/{id}", get(show))
        .route("/contexts/{id}/items", get(items))
}

async fn show(
    State(state): State<AppState>,
    Path(id): Path<String>,
    RawQuery(raw): RawQuery,
    env: RequestEnv,
) -> AppResult<Response> {
    render(&state, &id, raw.as_deref(), &env, Action::Show).await
}

async fn items(
    State(state): State<AppState>,
    Path(id): Path<String>,
    RawQuery(raw): RawQuery,
    env: RequestEnv,
) -> AppResult<Response> {
    render(&state, &id, raw.as_deref(), &env, Action::Items).await
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Action {
    Show,
    Items,
}

impl Action {
    fn name(self) -> &'static str {
        match self {
            Action::Show => "show",
            Action::Items => "items",
        }
    }
}

async fn render(
    state: &AppState,
    id: &str,
    raw_query: Option<&str>,
    env: &RequestEnv,
    action: Action,
) -> AppResult<Response> {
    let options = Options {
        account_required: false,
        ..Options::default()
    };
    let resolved = match base_controller::resolve(state, env, None, &options).await? {
        Ok(resolved) => resolved,
        Err(response) => return Ok(response),
    };

    let Some(conversation) = set_conversation(state, id).await? else {
        return Err(AppError::NotFound);
    };

    let pairs = pagination::query_pairs(raw_query);
    let page_requested = param_truthy(&pairs, "page");
    let min_id = pagination::Params::from_query(raw_query)
        .min_id
        .as_deref()
        .map(crate::vendor::ruby_coerce::to_i);

    let statuses = set_items(state, &conversation, min_id).await?;
    let param = conversation.to_param();
    let routes = &state.runtime.renderer.ctx.routes;
    let context_url = param.as_deref().and_then(|param| routes.context_url(param));
    let items_url = param
        .as_deref()
        .and_then(|param| routes.items_context_url(param));

    let next = next_page(items_url.as_deref(), &statuses);
    let items = item_nodes(state, &statuses).await?;

    let json = match action {
        Action::Show => {
            let mut presenter = ContextPresenter::from_conversation(
                state.reading(),
                &state.runtime.renderer.ctx.uris,
                &conversation,
            )
            .await?;
            presenter.first = Some(Collection {
                ordered: false,
                part_of: context_url.clone(),
                next,
                items: Some(items),
                ..Default::default()
            });
            (
                ap::render(&presenter.doc()),
                collection_presenter::cache_key(presenter.id.as_deref()),
            )
        }
        Action::Items => {
            let page = Collection {
                id: items_url.as_ref().map(|url| {
                    crate::config::routes::with_query(
                        url,
                        &[
                            ("page", page_requested.then(|| "true".to_owned())),
                            ("min_id", min_id.map(|id| id.to_string())),
                        ],
                    )
                }),
                ordered: false,
                part_of: context_url.clone(),
                next,
                items: Some(items),
                ..Default::default()
            };

            let rendered = if page_requested {
                page
            } else {
                Collection {
                    id: items_url.clone(),
                    ordered: false,
                    first: Some(Node::Document(ap::collection(&page))),
                    ..Default::default()
                }
            };
            let key = collection_presenter::cache_key(rendered.id.as_deref());
            (ap::render(&ap::collection(&rendered)), key)
        }
    };

    let (json, model_key) = json;
    let key = format!("activitypub/contexts/{}:{model_key}", action.name());
    let mut redis = state.redis.clone();
    let body = cache_concern::render_with_cache(&mut redis, &key, EXPIRES_IN, || async {
        Ok(crate::vendor::active_support_json::encode(&json))
    })
    .await?;

    let mut response = base_controller::render_body(body);
    base_controller::expires_in(&mut response, EXPIRES_IN, resolved.public_fetch_mode());
    base_controller::vary_by_signature(&mut response, resolved.authorized_fetch_mode);
    Ok(response)
}

async fn set_conversation(state: &AppState, id: &str) -> AppResult<Option<Conversation>> {
    let Some((account_id, status_id)) = id.split_once('-') else {
        return Ok(None);
    };
    let (Ok(account_id), Ok(status_id)) = (account_id.parse::<i64>(), status_id.parse::<i64>())
    else {
        return Ok(None);
    };

    Ok(
        sqlx::query_as::<_, Conversation>(sqlx::AssertSqlSafe(format!(
            "SELECT {} FROM conversations \
         WHERE uri IS NULL AND parent_account_id = $1 AND parent_status_id = $2 \
         ORDER BY id LIMIT 1",
            crate::models::conversation::COLUMNS
        )))
        .bind(account_id)
        .bind(status_id)
        .fetch_optional(state.reading())
        .await?,
    )
}

async fn set_items(
    state: &AppState,
    conversation: &Conversation,
    min_id: Option<i64>,
) -> AppResult<Vec<StatusRow>> {
    let page = crate::models::concerns::paginable::paginate_by_min_id_on(
        "statuses.id",
        DESCENDANTS_LIMIT,
        min_id,
        None,
        2,
    );
    let sql = format!(
        "SELECT {} FROM statuses \
         WHERE deleted_at IS NULL AND conversation_id = $1 AND visibility IN (0, 1){}",
        crate::models::status::COLUMNS,
        page.sql
    );
    let mut query =
        sqlx::query_as::<_, StatusRow>(sqlx::AssertSqlSafe(&*sql)).bind(conversation.id);
    for bind in &page.binds {
        query = query.bind(*bind);
    }
    Ok(query.fetch_all(state.reading()).await?)
}

fn next_page(items_url: Option<&str>, statuses: &[StatusRow]) -> Option<String> {
    if (statuses.len() as i64) < DESCENDANTS_LIMIT {
        return None;
    }
    let items_url = items_url?;
    Some(crate::config::routes::with_query(
        items_url,
        &[
            ("page", Some("true".to_owned())),
            (
                "min_id",
                statuses.last().map(|status| status.id.to_string()),
            ),
        ],
    ))
}

async fn item_nodes(state: &AppState, statuses: &[StatusRow]) -> AppResult<Vec<Node>> {
    let mut nodes = Vec::with_capacity(statuses.len());
    for status in statuses {
        let uri = if status.is_local() {
            let author = crate::models::account::find(state.reading(), status.account_id).await?;
            ap::status_uri(
                &state.runtime.renderer.ctx,
                &crate::app::lib::inline_renderer::status_ref(status, &author, None),
            )
        } else {
            status.uri.clone()
        };
        nodes.push(match uri {
            Some(uri) => Node::Text(uri),
            None => Node::Null,
        });
    }
    Ok(nodes)
}
