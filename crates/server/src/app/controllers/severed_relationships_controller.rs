use axum::extract::{ConnectInfo, Path, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};

use crate::app::controllers::admin::base_controller::{begin_page, finish_page, finish_response};
use crate::app::controllers::application_controller::Web;
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::page;
use crate::app::views::severed_relationships::download as download_view;
use crate::app::views::severed_relationships::event::{self as event_view, Event};
use crate::app::views::severed_relationships::index::{self as index_view, Index};
use crate::error::{AppError, AppResult};
use crate::models::account_relationship_severance_event::AccountRelationshipSeveranceEvent;
use crate::models::severed_relationship::{Direction, SeveredRelationship};
use crate::AppState;

pub const PATH: &str = "/severed_relationships";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(PATH, get(index))
        .route("/severed_relationships/{id}/following", get(following))
        .route("/severed_relationships/{id}/following.csv", get(following))
        .route("/severed_relationships/{id}/followers", get(followers))
        .route("/severed_relationships/{id}/followers.csv", get(followers))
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
    let rendered = render_index(&state, &mut web).await;
    finish_page(&mut web, rendered)
}

pub async fn following(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    env: crate::support::action_dispatch::request::RequestEnv,
) -> Response {
    download(&state, peer, &headers, id, Direction::Active, &env).await
}

pub async fn followers(
    State(state): State<AppState>,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    env: crate::support::action_dispatch::request::RequestEnv,
) -> Response {
    download(&state, peer, &headers, id, Direction::Passive, &env).await
}

async fn download(
    state: &AppState,
    peer: Option<Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: &HeaderMap,
    id: String,
    direction: Direction,
    env: &crate::support::action_dispatch::request::RequestEnv,
) -> Response {
    let mut web = match begin_page(state, peer, headers).await {
        Ok(web) => web,
        Err(response) => return response.into_response(),
    };
    let result = async {
        let Some(current) = web.current.clone() else {
            return Err(AppError::NotFound);
        };
        let id = id.parse::<i64>().map_err(|_| AppError::NotFound)?;
        let event = owned_event(state.reading(), id, current.user.account_id).await?;
        if !crate::app::controllers::concerns::admin::export_controller_concern::accepts_csv(env) {
            return Err(AppError::Status(406));
        }
        let hosts = state.hosts();
        let rows = csv_rows(
            state.reading(),
            event.relationship_severance_event_id,
            current.user.account_id,
            direction,
            &hosts.local_domain,
        )
        .await?;
        let mut table = Vec::with_capacity(rows.len() + 1);
        table.push(match direction {
            Direction::Active => vec![
                Some("Account address".to_owned()),
                Some("Show boosts".to_owned()),
                Some("Notify on new posts".to_owned()),
                Some("Languages".to_owned()),
            ],
            Direction::Passive => vec![Some("Account address".to_owned())],
        });
        table.extend(rows);
        let identifier = event.identifier(state.reading()).await?;
        let name = match direction {
            Direction::Active => "following",
            Direction::Passive => "followers",
        };
        let response =
            crate::app::controllers::concerns::settings::export_controller_concern::send_data(
                crate::vendor::ruby_csv::generate(&table),
                &format!("{name}-{identifier}.csv"),
                "text/csv",
            );
        Ok(web.finish(response))
    }
    .await;
    finish_response(&mut web, result)
}

pub async fn owned_event(
    pool: &sqlx::PgPool,
    id: i64,
    account_id: i64,
) -> AppResult<AccountRelationshipSeveranceEvent> {
    let event = AccountRelationshipSeveranceEvent::find(pool, id).await?;
    if event.account_id == account_id {
        Ok(event)
    } else {
        Err(AppError::NotFound)
    }
}

pub async fn csv_rows(
    pool: &sqlx::PgPool,
    event_id: i64,
    account_id: i64,
    direction: Direction,
    local_domain: &str,
) -> AppResult<Vec<Vec<Option<String>>>> {
    let relationships = sqlx::query_as::<_, SeveredRelationship>(sqlx::AssertSqlSafe(format!(
        "SELECT {} FROM severed_relationships \
         WHERE relationship_severance_event_id=$1 AND local_account_id=$2 AND direction=$3 \
         ORDER BY id DESC",
        crate::models::severed_relationship::COLUMNS
    )))
    .bind(event_id)
    .bind(account_id)
    .bind(direction as i32)
    .fetch_all(pool)
    .await?;
    let account_ids: Vec<i64> = relationships
        .iter()
        .map(|relationship| relationship.remote_account_id)
        .collect();
    let accounts = crate::models::account::find_many(pool, &account_ids).await?;
    let mut rows = Vec::with_capacity(relationships.len());
    for (relationship, account) in relationships.into_iter().zip(accounts) {
        let acct = if account.is_local() {
            format!("{}@{local_domain}", account.username)
        } else {
            account.acct()
        };
        rows.push(match direction {
            Direction::Active => vec![
                Some(acct),
                relationship.show_reblogs.map(|value| value.to_string()),
                relationship.notify.map(|value| value.to_string()),
                relationship.languages.map(|values| values.join(", ")),
            ],
            Direction::Passive => vec![Some(acct)],
        });
    }
    Ok(rows)
}

async fn render_index(state: &AppState, web: &mut Web) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let current = web
        .current
        .clone()
        .ok_or_else(|| AppError::Internal("missing user".to_owned()))?;
    let records =
        AccountRelationshipSeveranceEvent::for_account(state.reading(), current.user.account_id)
            .await?;
    let mut events = Vec::with_capacity(records.len());
    for record in records {
        let source = record.relationship_severance_event(state.reading()).await?;
        let following = download_view::render(
            &locale,
            &state.web.assets,
            i64::from(record.following_count),
            &format!("{}/{}/following.csv", PATH, record.id),
        );
        let followers = download_view::render(
            &locale,
            &state.web.assets,
            i64::from(record.followers_count),
            &format!("{}/{}/followers.csv", PATH, record.id),
        );
        let iso =
            crate::vendor::ruby_datetime::time_iso8601(record.created_at.and_utc().timestamp())
                .unwrap_or_default();
        let formatted =
            crate::vendor::ruby_datetime::localized_datetime(record.created_at, &locale);
        events.push(event_view::render(&Event {
            locale: &locale,
            iso8601: &iso,
            formatted: &formatted,
            event_type: source
                .event_type()
                .map(|kind| kind.name())
                .unwrap_or_default(),
            target_name: &source.target_name,
            purged: source.purged,
            following_download: &following,
            followers_download: &followers,
        }));
    }
    let body = index_view::render(&Index {
        locale: &locale,
        events: &events,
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
            current_path: PATH.to_owned(),
        },
    )
    .await
}
