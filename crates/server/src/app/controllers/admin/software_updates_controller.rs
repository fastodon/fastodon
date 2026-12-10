use axum::extract::{ConnectInfo, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};

use crate::app::controllers::admin::base_controller::authorize;
use crate::app::controllers::admin::base_controller::{begin_page, finish_page};
use crate::app::controllers::application_controller::Web;
use crate::app::views::admin::software_updates::index::{self as index_view, Index};
use crate::app::views::admin::software_updates::software_update::{
    self as item_view, SoftwareUpdate as SoftwareUpdateItem,
};
use crate::app::views::admin_page::{self, AdminPage};
use crate::app::views::page;
use crate::app::views::views_i18n::t;
use crate::error::{AppError, AppResult};
use crate::models::software_update::{SoftwareUpdate, UpdateType};
use crate::AppState;

pub const SOFTWARE_UPDATES_PATH: &str = "/admin/software_updates";

pub fn routes() -> Router<AppState> {
    Router::new().route("/admin/software_updates", get(index))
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
        if !SoftwareUpdate::check_enabled(&state.runtime.config.software_update_url) {
            return Err(AppError::NotFound);
        }

        authorize(&web, crate::policies::software_update::index)?;
        render_index(&state, &mut web).await
    }
    .await;
    finish_page(&mut web, result)
}

async fn render_index(state: &AppState, web: &mut Web) -> AppResult<page::Rendered> {
    let locale = web.locale();
    let runtime_version = crate::support::version::gem_version_from_env(&state.env);
    let branch = crate::models::software_deprecation::SoftwareDeprecation::current_branch(
        runtime_version.to_string_normalized(),
    );
    let deprecation =
        crate::models::software_deprecation::SoftwareDeprecation::current(state.reading(), &branch)
            .await?;

    let updates: Vec<SoftwareUpdate> = SoftwareUpdate::by_version(state.reading())
        .await?
        .into_iter()
        .filter(|update| update.pending(&runtime_version))
        .collect();

    let items: Vec<String> = updates
        .iter()
        .map(|update| {
            let link = crate::app::helpers::admin_helpers::filter_helper::table_link_to(
                &state.web.assets,
                "link",
                t(&locale, "admin.software_updates.release_notes"),
                &update.release_notes,
                &[],
            );
            item_view::render(&SoftwareUpdateItem {
                locale: &locale,
                id: update.id,
                version: &update.version,
                kind: UpdateType::from_i32(update.kind)
                    .map(UpdateType::name)
                    .unwrap_or_default(),
                urgent: update.urgent,
                end_of_support: update.end_of_support,
                today: chrono::Utc::now().date_naive(),
                release_notes_link: &link,
            })
        })
        .collect();

    let body = index_view::render(&Index {
        locale: &locale,
        items: &items,
        deprecation: deprecation
            .as_ref()
            .map(|deprecation| (deprecation.end_of_support, chrono::Utc::now().date_naive())),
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
            current_path: SOFTWARE_UPDATES_PATH.to_owned(),
        },
    )
    .await
}
